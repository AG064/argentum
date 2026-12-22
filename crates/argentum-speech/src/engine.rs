// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Windows desktop speech engine, run inside this process.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Media::Speech::{
    IEnumSpObjectTokens, ISpAudio, ISpObjectToken, ISpObjectTokenCategory, ISpRecoContext,
    ISpRecoGrammar, ISpRecoResult, ISpRecognizer, ISpStream, ISpVoice, SpInprocRecognizer,
    SpMMAudioIn, SpStream, SpVoice, SPEI_END_SR_STREAM, SPEI_RECOGNITION, SPEI_RESERVED1,
    SPEI_RESERVED2, SPEVENT, SPEVENTENUM, SPFM_OPEN_READONLY, SPF_ASYNC, SPF_IS_NOT_XML,
    SPF_IS_XML, SPF_PURGEBEFORESPEAK, SPLO_STATIC, SPRST_ACTIVE, SPRST_INACTIVE, SPRS_ACTIVE,
    SPRS_DONE, SPRS_INACTIVE, SPVOICESTATUS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};

use crate::{Live, Manner, SpeechError, Stop};

/// How often a waiting call looks at `Stop`.
const TICK: Duration = Duration::from_millis(50);
/// How long the engine may work on the words said just before the stop.
const FINISH: Duration = Duration::from_secs(5);
/// `SP_LOW_CONFIDENCE`: the engine itself doubts that it heard this.
const DOUBTFUL: i8 = -1;
/// Every phrase of the engine, as `ISpPhrase::GetText` takes it.
const ALL_WORDS: u32 = u32::MAX;

/// COM for this thread, for as long as the speech objects made on it live.
struct Com;

impl Com {
    fn start() -> Result<Self, SpeechError> {
        // SAFETY: balanced by `CoUninitialize` in `Drop` on this same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .map_err(|_| SpeechError::Engine)?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start` initialized COM on this thread.
        unsafe { CoUninitialize() }
    }
}

fn engine(_: windows::core::Error) -> SpeechError {
    SpeechError::Engine
}

const fn interest(event: SPEVENTENUM) -> u64 {
    1 << event.0
}

/// A dictation session. The fields drop in order, the recognizer last.
struct Dictation {
    grammar: ISpRecoGrammar,
    context: ISpRecoContext,
    recognizer: ISpRecognizer,
}

impl Dictation {
    fn new(source: &windows::core::IUnknown, no_source: SpeechError) -> Result<Self, SpeechError> {
        // SAFETY: COM is started on this thread by the callers, and every pointer
        // passed is a live interface owned here.
        unsafe {
            let recognizer: ISpRecognizer =
                CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_INPROC_SERVER)
                    .map_err(|_| SpeechError::NoRecognizer)?;
            let context = recognizer
                .CreateRecoContext()
                .map_err(|_| SpeechError::NoRecognizer)?;
            recognizer.SetInput(source, true).map_err(|_| no_source)?;
            context.SetNotifyWin32Event().map_err(engine)?;
            let events = interest(SPEI_RECOGNITION)
                | interest(SPEI_END_SR_STREAM)
                | interest(SPEI_RESERVED1)
                | interest(SPEI_RESERVED2);
            context.SetInterest(events, events).map_err(engine)?;
            let grammar = context
                .CreateGrammar(1)
                .map_err(|_| SpeechError::NoRecognizer)?;
            grammar
                .LoadDictation(None, SPLO_STATIC)
                .map_err(|_| SpeechError::NoRecognizer)?;
            // Dictation starts the audio, so a microphone that is missing or
            // blocked shows here.
            grammar
                .SetDictationState(SPRS_ACTIVE)
                .map_err(|_| no_source)?;
            recognizer
                .SetRecoState(SPRST_ACTIVE)
                .map_err(|_| no_source)?;
            Ok(Self {
                grammar,
                context,
                recognizer,
            })
        }
    }

    /// Waits one tick and hands over the phrases that are ready, each with whether
    /// the engine is sure of it. True once the audio ended.
    fn collect(&self, heard: &mut dyn FnMut(&str, bool)) -> Result<bool, SpeechError> {
        let mut ended = false;
        // SAFETY: `event` is a valid out value. A recognition event hands over one
        // reference to its result, which `from_raw` takes and releases.
        unsafe {
            // A timeout is a success code, so an error here is a real one.
            self.context
                .WaitForNotifyEvent(TICK.as_millis() as u32)
                .map_err(engine)?;
            loop {
                let mut event = SPEVENT::default();
                let mut fetched = 0;
                self.context
                    .GetEvents(1, &mut event, &mut fetched)
                    .map_err(engine)?;
                if fetched == 0 {
                    break;
                }
                let id = event._bitfield & 0xffff;
                if id == SPEI_END_SR_STREAM.0 {
                    ended = true;
                } else if id == SPEI_RECOGNITION.0 && event.lParam.0 != 0 {
                    let result = ISpRecoResult::from_raw(event.lParam.0 as *mut _);
                    let mut text = PWSTR::null();
                    result
                        .GetText(ALL_WORDS, ALL_WORDS, true, &mut text, None)
                        .map_err(engine)?;
                    if !text.is_null() {
                        let phrase = String::from_utf16_lossy(text.as_wide());
                        CoTaskMemFree(Some(text.as_ptr().cast()));
                        let phrase = phrase.trim();
                        if !phrase.is_empty() {
                            let details = result.GetPhrase().map_err(engine)?;
                            let sure = !details.is_null() && {
                                let sure = (*details).Base.Rule.Confidence != DOUBTFUL;
                                CoTaskMemFree(Some(details.cast()));
                                sure
                            };
                            heard(phrase, sure);
                        }
                    }
                }
            }
        }
        Ok(ended)
    }

    /// Listens until the audio ends, `stop` or the limit, then lets the engine
    /// finish the words already said.
    fn run(&self, stop: &Stop, limit: Duration) -> Result<String, SpeechError> {
        let mut words = String::new();
        let mut add = |phrase: &str, _| {
            if !words.is_empty() {
                words.push(' ');
            }
            words.push_str(phrase);
        };
        let started = Instant::now();
        while !stop.is_stopped() && started.elapsed() < limit {
            if self.collect(&mut add)? {
                return heard(words);
            }
        }
        // SAFETY: the recognizer is live. This closes the microphone.
        unsafe { self.recognizer.SetRecoState(SPRST_INACTIVE) }.map_err(engine)?;
        let stopped = Instant::now();
        while stopped.elapsed() < FINISH && !self.collect(&mut add)? {}
        heard(words)
    }

    /// Hands over each phrase as soon as it is finished, until `live` stops or
    /// nobody has spoken for `quiet`. Phrases the engine doubts are dropped: noise
    /// in the room is not a message. True when the audio ended by itself.
    fn live(
        &self,
        live: &Live,
        quiet: Duration,
        phrase: &mut dyn FnMut(String),
    ) -> Result<bool, SpeechError> {
        let mut held = false;
        // Closing the microphone ends its stream, which is no reason to stop.
        let mut closed = 0;
        let mut last = Instant::now();
        while !live.stop.is_stopped() && last.elapsed() < quiet {
            if live.is_held() != held {
                held = !held;
                closed += u32::from(held);
                let state = if held { SPRST_INACTIVE } else { SPRST_ACTIVE };
                // SAFETY: the recognizer is live. Held closes the microphone.
                unsafe { self.recognizer.SetRecoState(state) }.map_err(engine)?;
            }
            let mut spoke = false;
            let ended = self.collect(&mut |words, sure| {
                // What was heard just before a stop or a hold is not sent either.
                if sure && !live.stop.is_stopped() && !live.is_held() {
                    spoke = true;
                    phrase(words.to_owned());
                }
            })?;
            if spoke || held {
                last = Instant::now();
            }
            if ended {
                if closed == 0 {
                    return Ok(true);
                }
                closed -= 1;
            }
        }
        Ok(false)
    }
}

impl Drop for Dictation {
    fn drop(&mut self) {
        // SAFETY: both are live. The microphone is closed on every way out.
        unsafe {
            let _ = self.recognizer.SetRecoState(SPRST_INACTIVE);
            let _ = self.grammar.SetDictationState(SPRS_INACTIVE);
        }
    }
}

fn heard(words: String) -> Result<String, SpeechError> {
    if words.is_empty() {
        Err(SpeechError::NothingHeard)
    } else {
        Ok(words)
    }
}

pub(crate) fn listen(stop: &Stop, limit: Duration) -> Result<String, SpeechError> {
    let _com = Com::start()?;
    // SAFETY: COM is started. Without a device id this is the default microphone.
    let microphone: ISpAudio =
        unsafe { CoCreateInstance(&SpMMAudioIn, None, CLSCTX_INPROC_SERVER) }
            .map_err(|_| SpeechError::NoMicrophone)?;
    let source = microphone.cast().map_err(engine)?;
    Dictation::new(&source, SpeechError::NoMicrophone)?.run(stop, limit)
}

pub(crate) fn listen_live(
    live: &Live,
    quiet: Duration,
    phrase: &mut dyn FnMut(String),
) -> Result<(), SpeechError> {
    let _com = Com::start()?;
    // SAFETY: COM is started. Without a device id this is the default microphone.
    let microphone: ISpAudio =
        unsafe { CoCreateInstance(&SpMMAudioIn, None, CLSCTX_INPROC_SERVER) }
            .map_err(|_| SpeechError::NoMicrophone)?;
    let source = microphone.cast().map_err(engine)?;
    match Dictation::new(&source, SpeechError::NoMicrophone)?.live(live, quiet, phrase)? {
        // It was unplugged.
        true => Err(SpeechError::NoMicrophone),
        false => Ok(()),
    }
}

/// A recording as a source of speech. COM must be started on this thread.
fn recording(path: &Path) -> Result<windows::core::IUnknown, SpeechError> {
    // SAFETY: COM is started, and the path string outlives the call.
    let stream: ISpStream = unsafe {
        let stream: ISpStream =
            CoCreateInstance(&SpStream, None, CLSCTX_INPROC_SERVER).map_err(engine)?;
        stream
            .BindToFile(
                &HSTRING::from(path.as_os_str()),
                SPFM_OPEN_READONLY,
                None,
                None,
                0,
            )
            .map_err(|_| SpeechError::BadRecording)?;
        stream
    };
    stream.cast().map_err(engine)
}

pub(crate) fn transcribe_wave(path: &Path) -> Result<String, SpeechError> {
    let _com = Com::start()?;
    Dictation::new(&recording(path)?, SpeechError::BadRecording)?
        .run(&Stop::default(), Duration::from_secs(600))
}

fn voice() -> Result<ISpVoice, SpeechError> {
    // SAFETY: COM is started on this thread by the callers.
    unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER) }
        .map_err(|_| SpeechError::NoVoice)
}

/// `CLSID_SpObjectTokenCategory`, which the `windows` crate leaves out.
const TOKEN_CATEGORY: windows::core::GUID =
    windows::core::GUID::from_u128(0xa910187f_0c7a_45ac_92cc_59edafb77b53);
/// Windows keeps the voices of its older and newer speech settings apart. The
/// speech engine reads with both.
const VOICE_PLACES: [&str; 2] = [
    r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech_OneCore\Voices",
    r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices",
];
const MAX_VOICES: u32 = 200;

/// Installed voices with their names. COM must be started on this thread.
fn installed() -> Vec<(String, ISpObjectToken)> {
    let mut found: Vec<(String, ISpObjectToken)> = Vec::new();
    for place in VOICE_PLACES {
        // SAFETY: the strings outlive the calls, and a returned name is freed once.
        unsafe {
            let Ok(category) = CoCreateInstance::<_, ISpObjectTokenCategory>(
                &TOKEN_CATEGORY,
                None,
                CLSCTX_INPROC_SERVER,
            ) else {
                continue;
            };
            if category.SetId(&HSTRING::from(place), false).is_err() {
                continue;
            }
            let Ok(tokens): Result<IEnumSpObjectTokens, _> =
                category.EnumTokens(PCWSTR::null(), PCWSTR::null())
            else {
                continue;
            };
            let mut count = 0;
            if tokens.GetCount(&mut count).is_err() {
                continue;
            }
            for index in 0..count.min(MAX_VOICES) {
                let Ok(token) = tokens.Item(index) else {
                    continue;
                };
                let Ok(name) = token.GetStringValue(PCWSTR::null()) else {
                    continue;
                };
                let text = name.to_string().unwrap_or_default().trim().to_owned();
                CoTaskMemFree(Some(name.0.cast()));
                // The same voice is often in both places, once as "Desktop".
                let known = text.replace(" Desktop", "");
                if !text.is_empty() && !found.iter().any(|(name, _)| *name == known) {
                    found.push((text, token));
                }
            }
        }
    }
    found
}

pub(crate) fn voices() -> Result<Vec<String>, SpeechError> {
    let _com = Com::start()?;
    Ok(installed().into_iter().map(|(name, _)| name).collect())
}

/// Sets how `voice` sounds, and returns the text and flags that say it so.
fn prepare(voice: &ISpVoice, text: &str, manner: &Manner) -> (HSTRING, u32) {
    if !manner.voice.is_empty() {
        let chosen = installed()
            .into_iter()
            .find(|(name, _)| *name == manner.voice);
        if let Some((_, token)) = chosen {
            // SAFETY: both objects are live. A refusal keeps the Windows voice.
            let _ = unsafe { voice.SetVoice(&token) };
        }
    }
    // SAFETY: a plain call on a live object.
    let _ = unsafe { voice.SetRate(manner.speed.clamp(-10, 10)) };
    if manner.pitch == 0 {
        // Never read as speech markup: markup can name files to play.
        return (HSTRING::from(text), SPF_IS_NOT_XML.0 as u32);
    }
    // Pitch exists only as markup, so the text itself is escaped and can hold none.
    (
        HSTRING::from(format!(
            "<pitch absmiddle=\"{}\">{}</pitch>",
            manner.pitch.clamp(-10, 10),
            escaped(text)
        )),
        SPF_IS_XML.0 as u32,
    )
}

fn escaped(text: &str) -> String {
    text.replace(|c: char| c.is_control() && c != '\n', " ")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) fn speak(text: &str, manner: &Manner, stop: &Stop) -> Result<(), SpeechError> {
    let _com = Com::start()?;
    let voice = voice()?;
    let (text, flags) = prepare(&voice, text, manner);
    let flags = flags | SPF_ASYNC.0 as u32;
    // SAFETY: the text outlives the call, which copies it, and `status` is a valid
    // out value.
    unsafe {
        voice
            .Speak(&text, flags, None)
            .map_err(|_| SpeechError::NoVoice)?;
        loop {
            if stop.is_stopped() {
                let _ = voice.Speak(None, SPF_PURGEBEFORESPEAK.0 as u32, None);
                return Ok(());
            }
            voice
                .WaitUntilDone(TICK.as_millis() as u32)
                .map_err(engine)?;
            let mut status = SPVOICESTATUS::default();
            voice
                .GetStatus(&mut status, std::ptr::null_mut())
                .map_err(engine)?;
            if status.dwRunningState & SPRS_DONE.0 as u32 != 0 {
                return status.hrLastResult.ok().map_err(engine);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::Win32::Media::Speech::SPFM_CREATE_ALWAYS;

    /// `SPDFID_WaveFormatEx`, which the `windows` crate leaves out.
    const WAVE_FORMAT: windows::core::GUID =
        windows::core::GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);

    /// Says `text` into a recording instead of the speakers, so nothing is heard.
    fn record(path: &Path, text: &str, manner: &Manner) -> Result<(), SpeechError> {
        let _com = Com::start()?;
        let format = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: 16_000,
            nAvgBytesPerSec: 32_000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        // SAFETY: every pointer is to a live local value for the length of the call.
        unsafe {
            let stream: ISpStream =
                CoCreateInstance(&SpStream, None, CLSCTX_INPROC_SERVER).map_err(engine)?;
            stream
                .BindToFile(
                    &HSTRING::from(path.as_os_str()),
                    SPFM_CREATE_ALWAYS,
                    Some(&WAVE_FORMAT),
                    Some(&format),
                    0,
                )
                .map_err(engine)?;
            let voice = voice()?;
            voice.SetOutput(&stream, true).map_err(engine)?;
            let (text, flags) = prepare(&voice, text, manner);
            voice
                .Speak(&text, flags, None)
                .map_err(|_| SpeechError::NoVoice)?;
            stream.Close().map_err(engine)
        }
    }

    #[test]
    fn a_recording_becomes_words_without_a_microphone() {
        let folder = tempfile::tempdir().unwrap();
        let wave = folder.path().join("said.wav");
        // A build machine may have no voice or no recognizer: that has its own answer.
        match record(
            &wave,
            "Please open the file and run the test",
            &Manner::default(),
        ) {
            Err(SpeechError::NoVoice) => return,
            other => other.unwrap(),
        }
        match transcribe_wave(&wave) {
            Err(SpeechError::NoRecognizer) => {}
            other => {
                let words = other.unwrap().to_lowercase();
                assert!(
                    words.contains("file") || words.contains("test"),
                    "heard: {words}"
                );
            }
        }
    }

    #[test]
    fn live_listening_hands_over_phrases_one_by_one_and_stops_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let wave = folder.path().join("said.wav");
        let said = "Please open the file. ... Now run the test. ... Then close the window.";
        match record(&wave, said, &Manner::default()) {
            Err(SpeechError::NoVoice) => return,
            other => other.unwrap(),
        }
        let _com = Com::start().unwrap();
        let hear = |live: &Live, phrase: &mut dyn FnMut(String)| {
            Dictation::new(&recording(&wave).unwrap(), SpeechError::BadRecording)
                .and_then(|session| session.live(live, Duration::from_secs(20), phrase))
        };
        let mut phrases = Vec::new();
        match hear(&Live::default(), &mut |phrase| phrases.push(phrase)) {
            Err(SpeechError::NoRecognizer) => return,
            other => assert!(other.unwrap(), "the recording ends"),
        }
        assert!(!phrases.is_empty(), "heard nothing");
        // After the first phrase nothing more arrives once it is stopped.
        let live = Live::default();
        let mut count = 0;
        hear(&live, &mut |_| {
            count += 1;
            live.stop.stop();
        })
        .unwrap();
        assert_eq!(count, 1);
        // While held, nothing is heard at all.
        let live = Live::default();
        live.hold(true);
        let until = live.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            until.stop.stop();
        });
        let ended = hear(&live, &mut |phrase| panic!("heard {phrase}")).unwrap();
        assert!(!ended, "it waits until it is stopped");
    }

    #[test]
    fn every_installed_voice_and_manner_makes_sound() {
        let folder = tempfile::tempdir().unwrap();
        let size = |name: &str, manner: &Manner| {
            let wave = folder.path().join(name);
            record(&wave, "Tests <b>passed</b> & done", manner)
                .map(|()| wave.metadata().unwrap().len())
        };
        let voices = voices().unwrap();
        println!("{voices:#?}");
        for (index, voice) in voices.into_iter().enumerate() {
            let manner = Manner {
                voice,
                ..Manner::default()
            };
            assert!(
                size(&format!("{index}.wav"), &manner).unwrap() > 8_000,
                "{manner:?}"
            );
        }
        let Ok(normal) = size("normal.wav", &Manner::default()) else {
            return;
        };
        let with = |speed, pitch| Manner {
            voice: "a voice that is gone".into(),
            speed,
            pitch,
        };
        assert!(size("fast.wav", &with(8, 0)).unwrap() < normal);
        assert!(size("slow.wav", &with(-8, 0)).unwrap() > normal);
        assert!(size("high.wav", &with(0, 6)).unwrap() > 8_000);
    }

    #[test]
    fn text_cannot_carry_speech_markup() {
        assert_eq!(
            escaped("<audio src=\"x\"/> & </pitch>"),
            "&lt;audio src=\"x\"/&gt; &amp; &lt;/pitch&gt;"
        );
    }

    #[test]
    fn a_file_that_is_not_a_recording_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("notes.wav");
        std::fs::write(&file, b"not audio").unwrap();
        assert!(matches!(
            transcribe_wave(&file),
            Err(SpeechError::BadRecording | SpeechError::NoRecognizer)
        ));
    }
}
