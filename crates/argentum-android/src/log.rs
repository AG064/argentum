// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Android throws away what a program writes to its error output. The lines go to the log
//! of the system instead, which only the owner and the app itself can read.

use std::ffi::{c_char, c_int, CString};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::fd::{FromRawFd, OwnedFd};

const WARN: c_int = 5;
const ERROR_OUTPUT: c_int = 2;

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

unsafe extern "C" {
    fn pipe(ends: *mut c_int) -> c_int;
    fn dup2(from: c_int, to: c_int) -> c_int;
}

/// Sends the error output of this process to the log. Called once.
pub(crate) fn connect() {
    let mut ends = [0; 2];
    // SAFETY: `pipe` fills two numbers. Each is owned here alone from then on.
    let (reads, writes) = unsafe {
        if pipe(ends.as_mut_ptr()) != 0 {
            return;
        }
        (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]))
    };
    // SAFETY: both numbers are open. The error output stays open for the whole process.
    if unsafe { dup2(std::os::fd::AsRawFd::as_raw_fd(&writes), ERROR_OUTPUT) } < 0 {
        return;
    }
    let lines = move || {
        for line in BufReader::new(File::from(reads)).split(b'\n') {
            let Ok(line) = line else { return };
            let text = CString::new(
                line.into_iter()
                    .filter(|byte| *byte != 0)
                    .collect::<Vec<_>>(),
            );
            if let Ok(text) = text {
                // SAFETY: both texts end with a zero and live until the call is over.
                unsafe { __android_log_write(WARN, c"argentum".as_ptr(), text.as_ptr()) };
            }
        }
    };
    let _ = std::thread::Builder::new()
        .name("argentum-log".into())
        .spawn(lines);
}
