// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Argentum's own voice. The Pokka model, which the owner downloads once, speaks
//! with the bundled Warden voice, and [`titan`] gives it its sound. Everything runs
//! inside this process, on the graphics card if there is a real one, and nothing is
//! saved or sent.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use pokka_core::{GenParams, PokkaFrontend, PokkaModel, StreamSilenceTrimmer, WgpuEngine};

use crate::{Manner, SpeechError, Stop};

mod play;
mod titan;

use titan::{Titan, RATE};

/// The model is let go after this long without a word, with the memory it holds.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// What the model can keep in mind: the voice, the words and the sound.
const CONTEXT: usize = 1024;
const VOICE_WIDTH: usize = 32;

static FOLDER: RwLock<Option<PathBuf>> = RwLock::new(None);
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

pub(crate) fn set_folder(folder: PathBuf) {
    *FOLDER.write().unwrap_or_else(PoisonError::into_inner) = Some(folder);
}

fn folder() -> Option<PathBuf> {
    FOLDER
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .filter(|folder| folder.join("model.safetensors").is_file())
}

pub(crate) fn installed() -> bool {
    folder().is_some()
}

/// Lets go of the model, so its files can be removed.
pub(crate) fn unload() {
    *engine() = None;
}

fn engine() -> MutexGuard<'static, Option<Engine>> {
    ENGINE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The model says one sentence at a time well. Now and then it goes on after the end,
/// with a long silence and a stray word, or falls silent too early. So each take is
/// ended at a long silence, and made again from another seed if it is too short.
const SEEDS: [u64; 4] = [3, 21, 7, 470];

/// Listens along with a take, for where it ends and how much was said.
#[derive(Default)]
struct Check {
    rest: Vec<f32>,
    /// In steps of 10 ms: since the first sound, and since the last.
    said: usize,
    quiet: usize,
    over: bool,
}

impl Check {
    const STEP: usize = RATE / 100;
    /// Nobody pauses for this long inside a sentence.
    const END: usize = 105;

    /// False once the take is over.
    fn hear(&mut self, sound: &[f32]) -> bool {
        self.rest.extend_from_slice(sound);
        let whole = self.rest.len() / Self::STEP * Self::STEP;
        for step in self
            .rest
            .drain(..whole)
            .collect::<Vec<_>>()
            .chunks(Self::STEP)
        {
            if self.over {
                break;
            }
            self.quiet += 1;
            if step.iter().map(|x| x * x).sum::<f32>() / Self::STEP as f32 > 0.005 * 0.005 {
                self.said += if self.said == 0 { 1 } else { self.quiet };
                self.quiet = 0;
            }
            self.over = self.quiet >= Self::END;
        }
        !self.over
    }

    /// Whether so many tokens can have been said. Speech takes 50 ms or more for
    /// each, and one that fell silent has to show more than the least.
    fn whole(&self, tokens: usize) -> bool {
        self.said >= tokens * if self.over { 7 } else { 4 }
    }
}

struct Engine {
    model: PokkaModel,
    words: PokkaFrontend,
    gpu: Option<WgpuEngine>,
    voice: Vec<f32>,
    used: Instant,
}

impl Engine {
    fn load(folder: &Path) -> Result<Self, SpeechError> {
        let (model, words) = std::thread::scope(|scope| {
            let words = scope.spawn(|| {
                let words = PokkaFrontend::from_bundle_dir(folder).ok()?;
                // Reads the word lists now instead of in the first sentence.
                words.encode("en", "Ready", None);
                Some(words)
            });
            let model = PokkaModel::from_dir(folder, false).ok();
            (model, words.join().ok().flatten())
        });
        let model = model.ok_or(SpeechError::Voice)?;
        let words = words.ok_or(SpeechError::Voice)?;
        // A card that is full or has a broken driver can fail in many ways, and the
        // processor is fast enough to speak without it.
        let gpu = catch_unwind(AssertUnwindSafe(|| WgpuEngine::hardware(&model, CONTEXT)))
            .ok()
            .and_then(Result::ok);
        let voice = include_bytes!("../../assets/warden-voice.f32")
            .as_chunks()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect();
        Ok(Self {
            model,
            words,
            gpu,
            voice,
            used: Instant::now(),
        })
    }

    /// The best take of one sentence. `stop` is asked while it is made.
    fn sentence(
        &mut self,
        tokens: &[u32],
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, SpeechError> {
        let mut best = Vec::new();
        let mut seeds = SEEDS.into_iter().peekable();
        while let Some(&seed) = seeds.peek() {
            let mut trim = StreamSilenceTrimmer::new(RATE / 200);
            let mut check = Check::default();
            let mut sound = Vec::new();
            let on_card = self.gpu.is_some();
            let taken = self.take(tokens, seed, &mut |part| {
                let more = check.hear(part);
                if more {
                    sound.extend(trim.push(part).unwrap_or_default());
                }
                more && !stop()
            });
            if stop() {
                return Ok(Vec::new());
            }
            if taken.is_err() && on_card {
                // The card failed. Nothing of this take was heard, so the processor
                // makes it again, and all that follow.
                self.gpu = None;
                continue;
            }
            taken?;
            seeds.next();
            sound.extend(trim.finish().unwrap_or_default());
            if check.whole(tokens.len()) {
                return Ok(sound);
            }
            // None may be good. The one that got furthest says the most.
            if sound.len() > best.len() {
                best = sound;
            }
        }
        Ok(best)
    }

    /// Makes the sound of one sentence and hands it over in parts. False from `part`
    /// ends it early.
    fn take(
        &self,
        tokens: &[u32],
        seed: u64,
        part: &mut dyn FnMut(&[f32]) -> bool,
    ) -> Result<(), SpeechError> {
        let frames = self.voice.len() / VOICE_WIDTH;
        let params = GenParams {
            seed,
            // Speech takes about two steps for each token, so a sentence that never
            // ends is cut.
            max_steps: (40 + 6 * tokens.len()).min(CONTEXT - 1 - frames - tokens.len()),
            ..GenParams::default()
        };
        let made = catch_unwind(AssertUnwindSafe(|| match &self.gpu {
            Some(gpu) => gpu
                .stream_until(
                    &self.model,
                    tokens,
                    &self.voice,
                    frames,
                    &params,
                    None,
                    part,
                )
                .is_ok(),
            None => {
                self.model
                    .stream_until(tokens, &self.voice, frames, &params, None, part);
                true
            }
        }));
        match made {
            Ok(true) => Ok(()),
            _ => Err(SpeechError::Voice),
        }
    }

    /// Speaks `text` into `out`, which returns false to end it, as `stop` does.
    fn say(
        &mut self,
        text: &str,
        manner: &Manner,
        stop: &mut dyn FnMut() -> bool,
        out: &mut dyn FnMut(&[f32]) -> bool,
    ) -> Result<(), SpeechError> {
        let mut titan = Titan::new(
            1.6_f64.powf(f64::from(manner.speed.clamp(-10, 10)) / 10.0),
            2.0_f64.powf(f64::from(manner.pitch.clamp(-10, 10)) / 24.0),
        );
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let language = pokka_core::language::detect(line).unwrap_or("en");
            let most = pokka_core::chunking::default_max_tokens(language);
            let sentences = pokka_core::chunking::split(line, most, true, 1, |part| {
                Ok::<_, SpeechError>(self.words.encode(language, part, None).len())
            })?;
            for (sentence, _) in sentences {
                let mut tokens = self.words.encode(language, &sentence, None);
                tokens.truncate(CONTEXT / 2);
                if tokens.len() < 2 {
                    continue;
                }
                let sound = self.sentence(&tokens, stop)?;
                for part in sound.chunks(RATE / 4) {
                    if !out(&titan.push(part)) {
                        return Ok(());
                    }
                }
                if !out(&titan.end_sentence(PAUSE)) {
                    return Ok(());
                }
            }
            // A new line is a longer stop.
            if !out(&titan.end_sentence(PAUSE)) {
                return Ok(());
            }
        }
        out(&titan.finish());
        Ok(())
    }
}

/// Between sentences, 0.22 seconds.
const PAUSE: usize = 5_280;

/// The model, loaded if it is not yet.
fn loaded<'a>(
    slot: &'a mut MutexGuard<'static, Option<Engine>>,
) -> Result<&'a mut Engine, SpeechError> {
    if slot.is_none() {
        let folder = folder().ok_or(SpeechError::Voice)?;
        let made = catch_unwind(AssertUnwindSafe(|| Engine::load(&folder)))
            .map_err(|_| SpeechError::Voice)??;
        **slot = Some(made);
        std::thread::spawn(|| loop {
            std::thread::sleep(IDLE / 10);
            let mut slot = engine();
            if slot
                .as_ref()
                .is_none_or(|engine| engine.used.elapsed() > IDLE)
            {
                *slot = None;
                return;
            }
        });
    }
    let engine = slot.as_mut().ok_or(SpeechError::Voice)?;
    engine.used = Instant::now();
    Ok(engine)
}

/// Loads the voice ahead of time, so the first word comes sooner.
pub(crate) fn prepare() {
    let _ = loaded(&mut engine());
}

/// Speaks on the default speakers. The second value is whether anything was heard.
pub(crate) fn speak(text: &str, manner: &Manner, stop: &Stop) -> (Result<(), SpeechError>, bool) {
    let mut heard = false;
    let result = (|| {
        // Waits for a reply that was just stopped.
        let mut slot = engine();
        if stop.is_stopped() {
            return Ok(());
        }
        let engine = loaded(&mut slot)?;
        let mut speakers = play::Speakers::open()?;
        let mut played = Ok(());
        let said = engine.say(text, manner, &mut || stop.is_stopped(), &mut |sound| {
            played = speakers.play(sound, stop);
            heard |= !sound.is_empty();
            played.is_ok() && !stop.is_stopped()
        });
        engine.used = Instant::now();
        drop(slot);
        played.and(said)?;
        speakers.finish(stop)
    })();
    (result, heard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_that_is_not_downloaded_is_not_offered() {
        let folder = tempfile::tempdir().unwrap();
        set_folder(folder.path().into());
        assert!(!installed());
        assert!(matches!(loaded(&mut engine()), Err(SpeechError::Voice)));
        // A damaged download is refused, not trusted.
        for name in ["config.json", "tokenizer-v5.json", "model.safetensors"] {
            std::fs::write(folder.path().join(name), [0xff; 64]).unwrap();
        }
        assert!(installed());
        assert!(matches!(loaded(&mut engine()), Err(SpeechError::Voice)));
        unload();
    }

    #[test]
    fn a_take_ends_at_a_long_silence_and_a_short_one_is_made_again() {
        let hear = |tokens: usize, parts: &[(f32, usize)]| {
            let mut check = Check::default();
            let sound = parts
                .iter()
                .flat_map(|(loud, steps)| vec![*loud; steps * Check::STEP])
                .collect::<Vec<f32>>();
            // The model hands over parts of any size.
            let on = sound.chunks(1111).all(|part| check.hear(part));
            (on, check.whole(tokens))
        };
        let (on, off) = (0.1, 0.0);
        assert_eq!(hear(12, &[(off, 20), (on, 90), (off, 30)]), (true, true));
        assert_eq!(hear(12, &[(on, 50), (off, 60), (on, 40)]), (true, true));
        // It went on after the end: what came before is all of it.
        assert_eq!(hear(12, &[(on, 90), (off, 200), (on, 20)]), (false, true));
        // It fell silent after a word.
        assert_eq!(hear(30, &[(on, 60), (off, 200)]), (false, false));
        assert_eq!(hear(12, &[(on, 30)]), (true, false));
        assert_eq!(hear(2, &[(off, 300)]), (false, false));
    }

    /// Needs the download: set `ARGENTUM_VOICE_FOLDER`, and `ARGENTUM_VOICE_OUT` to
    /// keep the recordings. Nothing is played.
    #[test]
    #[ignore = "needs the 495 MB voice download"]
    fn the_downloaded_voice_speaks_english_and_russian() {
        let mut engine =
            Engine::load(Path::new(&std::env::var("ARGENTUM_VOICE_FOLDER").unwrap())).unwrap();
        println!(
            "card: {:?}",
            engine.gpu.as_ref().map(|gpu| &gpu.adapter_name)
        );
        let texts = [
            ("en", "Good evening. I am Argentum. There were two bugs in your parser. They are gone now, naturally. Every test passed, except one on Linux. Shall I deal with it, or would you rather suffer a little longer?"),
            ("ru", "Добрый вечер. Аргентум на связи. В твоём коде было две ошибки. Теперь их нет, разумеется. Все тесты пройдены, кроме одного, на Линуксе. Разобраться с ним, или ты хочешь ещё немного помучиться?"),
        ];
        for card in [true, false] {
            if !card {
                engine.gpu = None;
            }
            for (name, text) in texts {
                let begun = Instant::now();
                let mut first = None;
                let mut sound = Vec::new();
                engine
                    .say(text, &Manner::default(), &mut || false, &mut |part| {
                        if !part.is_empty() {
                            first.get_or_insert_with(|| begun.elapsed());
                        }
                        sound.extend_from_slice(part);
                        true
                    })
                    .unwrap();
                let seconds = sound.len() as f64 / RATE as f64;
                println!(
                    "{name} card={card} {seconds:.1}s first={:?} {:.1}x",
                    first.unwrap(),
                    seconds / begun.elapsed().as_secs_f64()
                );
                assert!((8.0..30.0).contains(&seconds), "{seconds}");
                assert!(sound.iter().all(|x| x.is_finite() && x.abs() < 0.96));
                if let Ok(out) = std::env::var("ARGENTUM_VOICE_OUT") {
                    let bytes = sound
                        .iter()
                        .flat_map(|x| x.to_le_bytes())
                        .collect::<Vec<_>>();
                    std::fs::write(Path::new(&out).join(format!("{name}-{card}.f32")), bytes)
                        .unwrap();
                }
            }
        }
    }
}
