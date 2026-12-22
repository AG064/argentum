// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Windows desktop speech engine, run inside this process.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Media::Speech::{
    ISpAudio, ISpRecoContext, ISpRecoGrammar, ISpRecoResult, ISpRecognizer, ISpStream, ISpVoice,
    SpInprocRecognizer, SpMMAudioIn, SpStream, SpVoice, SPEI_END_SR_STREAM, SPEI_RECOGNITION,
    SPEI_RESERVED1, SPEI_RESERVED2, SPEVENT, SPEVENTENUM, SPFM_OPEN_READONLY, SPF_ASYNC,
    SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SPLO_STATIC, SPRST_ACTIVE, SPRST_INACTIVE, SPRS_ACTIVE,
    SPRS_DONE, SPRS_INACTIVE, SPVOICESTATUS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};

use crate::{SpeechError, Stop};

/// How often a waiting call looks at `Stop`.
const TICK: Duration = Duration::from_millis(50);
/// How long the engine may work on the words said just before the stop.
const FINISH: Duration = Duration::from_secs(5);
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

    /// Waits one tick and adds the phrases that are ready. True once the audio ended.
    fn collect(&self, words: &mut String) -> Result<bool, SpeechError> {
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
                            if !words.is_empty() {
                                words.push(' ');
                            }
                            words.push_str(phrase);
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
        let started = Instant::now();
        while !stop.is_stopped() && started.elapsed() < limit {
            if self.collect(&mut words)? {
                return heard(words);
            }
        }
        // SAFETY: the recognizer is live. This closes the microphone.
        unsafe { self.recognizer.SetRecoState(SPRST_INACTIVE) }.map_err(engine)?;
        let stopped = Instant::now();
        while stopped.elapsed() < FINISH && !self.collect(&mut words)? {}
        heard(words)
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

pub(crate) fn transcribe_wave(path: &Path) -> Result<String, SpeechError> {
    let _com = Com::start()?;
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
    let source = stream.cast().map_err(engine)?;
    Dictation::new(&source, SpeechError::BadRecording)?
        .run(&Stop::default(), Duration::from_secs(600))
}

fn voice() -> Result<ISpVoice, SpeechError> {
    // SAFETY: COM is started on this thread by the callers.
    unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER) }
        .map_err(|_| SpeechError::NoVoice)
}

pub(crate) fn speak(text: &str, stop: &Stop) -> Result<(), SpeechError> {
    let _com = Com::start()?;
    let voice = voice()?;
    // Never read as speech markup: markup can name files to play.
    let flags = (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32;
    // SAFETY: the text outlives the call, which copies it, and `status` is a valid
    // out value.
    unsafe {
        voice
            .Speak(&HSTRING::from(text), flags, None)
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
    fn record(path: &Path, text: &str) -> Result<(), SpeechError> {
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
            voice
                .Speak(&HSTRING::from(text), SPF_IS_NOT_XML.0 as u32, None)
                .map_err(|_| SpeechError::NoVoice)?;
            stream.Close().map_err(engine)
        }
    }

    #[test]
    fn a_recording_becomes_words_without_a_microphone() {
        let folder = tempfile::tempdir().unwrap();
        let wave = folder.path().join("said.wav");
        // A build machine may have no voice or no recognizer: that has its own answer.
        match record(&wave, "Please open the file and run the test") {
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
