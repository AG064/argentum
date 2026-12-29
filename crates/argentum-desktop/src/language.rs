// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Which language the window speaks: the one that was chosen, or that of the system.

use std::cell::Cell;
use std::sync::OnceLock;

use argentum_view::{
    domain::UiLanguage,
    say::{self, Language},
};

thread_local! {
    /// What the system is said to be set to, where it is not to be asked.
    static PRETENDED: Cell<Option<Language>> = const { Cell::new(None) };
}

/// Speaks what was chosen. Returns whether that is another language than before.
pub fn choose(chosen: Option<UiLanguage>) -> bool {
    let language = match chosen {
        None | Some(UiLanguage::System) => of_system(),
        Some(UiLanguage::English) => Language::English,
        Some(UiLanguage::German) => Language::German,
        Some(UiLanguage::Russian) => Language::Russian,
    };
    let before = say::language();
    // Tests run side by side, each on a thread of its own.
    if cfg!(test) {
        say::speak_here(Some(language));
    } else {
        say::speak(language);
    }
    before != language
}

/// Pictures and tests do not follow the computer they are made on.
#[cfg(feature = "pictures")]
pub fn pretend(language: Language) {
    PRETENDED.set(Some(language));
}

fn of_system() -> Language {
    static SYSTEM: OnceLock<Language> = OnceLock::new();
    if let Some(language) = PRETENDED.get() {
        return language;
    }
    if cfg!(test) {
        return Language::English;
    }
    *SYSTEM.get_or_init(|| {
        let tags = tags();
        Language::first_of(tags.iter().map(String::as_str))
    })
}

/// The languages of the person who is signed in, the preferred one first.
#[cfg(windows)]
fn tags() -> Vec<String> {
    const MUI_LANGUAGE_NAME: u32 = 0x8;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserPreferredUILanguages(
            flags: u32,
            count: *mut u32,
            names: *mut u16,
            size: *mut u32,
        ) -> i32;
    }

    let (mut count, mut size) = (0, 0);
    // SAFETY: without a buffer only the needed size is written.
    let asked = unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if asked == 0 {
        return Vec::new();
    }
    let mut names = vec![0_u16; size as usize];
    // SAFETY: the buffer holds as many letters as `size` says.
    let read = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut size)
    };
    if read == 0 {
        return Vec::new();
    }
    let names = names.split(|letter| *letter == 0);
    names
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[cfg(not(windows))]
fn tags() -> Vec<String> {
    let read = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let one = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(read);
    // The list counts only where a language is set at all.
    let list = one.as_ref().and_then(|_| read("LANGUAGE"));
    let list = list.unwrap_or_default();
    list.split(':').map(str::to_owned).chain(one).collect()
}
