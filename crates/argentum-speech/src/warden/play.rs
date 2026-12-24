// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Plays sound on the default speakers while more of it is made.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
    waveOutWrite, CALLBACK_NULL, HWAVEOUT, WAVEFORMATEX, WAVEHDR, WAVE_MAPPER, WHDR_DONE,
};

use super::RATE;
use crate::{SpeechError, Stop};

/// The most sound waiting to be played, so stopping leaves little work undone.
const AHEAD: usize = 4 * RATE;
/// Speakers that play nothing for this long are gone.
const STUCK: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(10);
const HEADER: u32 = size_of::<WAVEHDR>() as u32;

struct Block {
    header: Box<WAVEHDR>,
    /// What `header` points into.
    sound: Vec<i16>,
}

pub(super) struct Speakers {
    device: HWAVEOUT,
    blocks: VecDeque<Block>,
    waiting: usize,
}

impl Speakers {
    pub(super) fn open() -> Result<Self, SpeechError> {
        let format = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: 1,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: 2 * RATE as u32,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut device = HWAVEOUT::default();
        // SAFETY: both pointers are to live local values, and no callback is asked for.
        let answer = unsafe {
            waveOutOpen(
                Some(&mut device),
                WAVE_MAPPER,
                &format,
                None,
                None,
                CALLBACK_NULL,
            )
        };
        if answer != 0 {
            return Err(SpeechError::NoSpeakers);
        }
        Ok(Self {
            device,
            blocks: VecDeque::new(),
            waiting: 0,
        })
    }

    /// Lets go of the blocks that were played.
    fn collect(&mut self) -> bool {
        let mut any = false;
        while let Some(block) = self.blocks.front() {
            // SAFETY: the header is alive. Windows sets the flag from its own thread.
            let flags = unsafe { std::ptr::read_volatile(&raw const block.header.dwFlags) };
            if flags & WHDR_DONE == 0 {
                break;
            }
            if let Some(mut block) = self.blocks.pop_front() {
                // SAFETY: Windows is done with this block, which it prepared.
                unsafe { waveOutUnprepareHeader(self.device, &mut *block.header, HEADER) };
                self.waiting -= block.sound.len();
                any = true;
            }
        }
        any
    }

    /// Waits until at most `left` samples are still to be played.
    fn wait(&mut self, left: usize, stop: &Stop) -> Result<(), SpeechError> {
        let mut moved = Instant::now();
        while !stop.is_stopped() {
            if self.collect() {
                moved = Instant::now();
            }
            if self.waiting <= left {
                break;
            }
            if moved.elapsed() > STUCK {
                return Err(SpeechError::NoSpeakers);
            }
            std::thread::sleep(TICK);
        }
        Ok(())
    }

    pub(super) fn play(&mut self, sound: &[f32], stop: &Stop) -> Result<(), SpeechError> {
        // A block is short, so one that is stuck shows soon.
        for part in sound.chunks(RATE) {
            self.wait(AHEAD, stop)?;
            if stop.is_stopped() {
                break;
            }
            let mut sound = part
                .iter()
                .map(|x| (x.clamp(-1.0, 1.0) * 32_767.0) as i16)
                .collect::<Vec<_>>();
            let mut header = Box::new(WAVEHDR {
                lpData: windows::core::PSTR(sound.as_mut_ptr().cast()),
                dwBufferLength: 2 * sound.len() as u32,
                ..WAVEHDR::default()
            });
            // SAFETY: the header and its sound stay where they are, on the heap, until
            // Windows marks them done or `drop` takes them back.
            unsafe {
                if waveOutPrepareHeader(self.device, &mut *header, HEADER) != 0 {
                    return Err(SpeechError::NoSpeakers);
                }
                if waveOutWrite(self.device, &mut *header, HEADER) != 0 {
                    waveOutUnprepareHeader(self.device, &mut *header, HEADER);
                    return Err(SpeechError::NoSpeakers);
                }
            }
            self.waiting += sound.len();
            self.blocks.push_back(Block { header, sound });
        }
        Ok(())
    }

    /// Lets everything be heard, unless it is stopped.
    pub(super) fn finish(mut self, stop: &Stop) -> Result<(), SpeechError> {
        self.wait(0, stop)
    }
}

impl Drop for Speakers {
    fn drop(&mut self) {
        // SAFETY: the reset makes Windows give back every block before they are freed.
        unsafe {
            waveOutReset(self.device);
            for block in &mut self.blocks {
                waveOutUnprepareHeader(self.device, &mut *block.header, HEADER);
            }
            waveOutClose(self.device);
        }
    }
}
