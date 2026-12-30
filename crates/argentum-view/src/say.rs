// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the window says, in the language of its owner.
//!
//! The code holds the English text, and that text is the name of the translation in the
//! file of a language. Where a translation is missing, the English one shows. Only texts
//! of Argentum go through here: what a person, a model or a tool wrote stays as it is.

// On Android the values of a thread are made by other code of the standard library, where
// the lint does not see that ours are constant already.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

use argentum_domain::{
    usage_settings::cost_text, widgets::WidgetPlace, ProviderKind, ProviderProfile, ThinkingMode,
    UsageWindow, UsageWindowKind,
};

use crate::{jobs::InMemory, market::size, settings::Place};

/// A text of the window in the language of its owner.
///
/// Where one English word stands for two things, `tr!(in "a list", "Open")` says which.
///
/// `tr!("Copy")` is a `&'static str`. With values it is a `String`: `tr!("Get {name}",
/// name)`, or `tr!("Get {name}", name = item.title())`.
#[macro_export]
macro_rules! tr {
    ($text:literal) => {
        $crate::say::text($text)
    };
    (in $sense:literal, $text:literal) => {
        $crate::say::meant(concat!($text, " [", $sense, "]"), $text)
    };
    ($text:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::say::fill($text, &[$((stringify!($name), $crate::tr!(@value $name $(, $value)?))),+])
    };
    (@value $name:ident) => {
        &$name
    };
    (@value $name:ident, $value:expr) => {
        &$value
    };
}

/// A text that is kept in English and translated where it is shown.
#[macro_export]
macro_rules! said {
    ($text:literal) => {
        $text
    };
}

/// The same for a number of things: `count!(files, "{n} file", "{n} files")`.
#[macro_export]
macro_rules! count {
    ($number:expr, $one:literal, $more:literal $(, $name:ident $(= $value:expr)?)* $(,)?) => {
        $crate::say::count(
            u64::try_from($number).unwrap_or(0),
            $one,
            $more,
            &[$((stringify!($name), $crate::tr!(@value $name $(, $value)?))),*],
        )
    };
}

mod core;
mod step;

pub use core::{of_account, of_core};
pub use step::{of_step, of_use};

/// A language of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    English,
    German,
    Russian,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::German, Self::Russian];

    /// Its short name in settings and files.
    pub const fn tag(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
            Self::Russian => "ru",
        }
    }

    /// What its speakers call it, so they find it whatever is chosen now.
    pub const fn own_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
            Self::Russian => "\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}",
        }
    }

    /// The language of a tag such as `de`, `de-AT` or `de_DE.UTF-8`.
    pub fn of(tag: &str) -> Option<Self> {
        let first = tag.split(['-', '_', '.']).next()?;
        let known = |one: &Self| one.tag().eq_ignore_ascii_case(first);
        Self::ALL.into_iter().find(known)
    }

    /// The first language of the system that Argentum speaks.
    pub fn first_of<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        let mut known = tags.into_iter().filter_map(Self::of);
        known.next().unwrap_or(Self::English)
    }

    const fn file(self) -> Option<&'static str> {
        match self {
            Self::English => None,
            Self::German => Some(include_str!("../languages/de.json")),
            Self::Russian => Some(include_str!("../languages/ru.json")),
        }
    }

    /// Which of its counted forms belongs to a number.
    const fn form(self, number: u64) -> usize {
        match self {
            Self::English | Self::German => (number != 1) as usize,
            Self::Russian => match (number % 10, number % 100) {
                (1, last) if last != 11 => 0,
                (2..=4, last) if last < 12 || last > 14 => 1,
                _ => 2,
            },
        }
    }

    #[cfg(test)]
    const fn forms(self) -> usize {
        match self {
            Self::English | Self::German => 2,
            Self::Russian => 3,
        }
    }

    /// The sign between a number and its parts.
    const fn point(self) -> char {
        match self {
            Self::English => '.',
            Self::German | Self::Russian => ',',
        }
    }

    fn words(self) -> Option<&'static Words> {
        static KNOWN: [OnceLock<Words>; Language::ALL.len()] =
            [const { OnceLock::new() }; Language::ALL.len()];
        let file = self.file()?;
        Some(KNOWN[self as usize].get_or_init(|| read(file).unwrap_or_default()))
    }
}

/// The texts of a language by the English ones. More than one form belongs to a count.
type Words = HashMap<String, Vec<String>>;

fn read(file: &str) -> Result<Words, String> {
    let all: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(file).map_err(|error| error.to_string())?;
    let text = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    all.into_iter()
        .map(|(english, said)| {
            let forms = match &said {
                serde_json::Value::Array(forms) => forms.iter().map(text).collect(),
                one => text(one).map(|one| vec![one]),
            };
            let forms = forms.filter(|forms| !forms.is_empty());
            forms
                .map(|forms| (english.clone(), forms))
                .ok_or_else(|| format!("{english:?} has no text"))
        })
        .collect()
}

static CHOSEN: AtomicU8 = AtomicU8::new(Language::English as u8);

thread_local! {
    /// What this thread speaks instead, for tests that run side by side.
    static HERE: Cell<Option<Language>> = const { Cell::new(None) };
    /// Texts that were asked for and have no translation, in builds for testing.
    static MISSED: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}

/// The language that is spoken now.
pub fn language() -> Language {
    HERE.get().unwrap_or_else(|| {
        let chosen = CHOSEN.load(Ordering::Relaxed);
        let is = |one: &Language| *one as u8 == chosen;
        Language::ALL
            .into_iter()
            .find(is)
            .unwrap_or(Language::English)
    })
}

/// Speaks a language from now on.
pub fn speak(language: Language) {
    CHOSEN.store(language as u8, Ordering::Relaxed);
}

/// Speaks a language on this thread alone, or again what was chosen for all.
pub fn speak_here(language: Option<Language>) {
    HERE.set(language);
}

/// The texts without a translation that this thread asked for since the last time.
pub fn missed() -> Vec<&'static str> {
    MISSED.take().into_iter().collect()
}

/// What the levels of thinking are called.
pub fn thinking(level: ThinkingMode) -> &'static str {
    match level {
        ThinkingMode::Off => tr!("Off"),
        ThinkingMode::Low => tr!("Low"),
        ThinkingMode::Medium => tr!("Medium"),
        ThinkingMode::High => tr!("High"),
        ThinkingMode::Max => tr!("Max"),
    }
}

/// The name of a provider. The engine on this device goes by where it runs.
pub fn provider(profile: &ProviderProfile) -> String {
    match profile.kind {
        ProviderKind::LocalLlamaCpp if cfg!(target_os = "android") => tr!("This phone").to_owned(),
        ProviderKind::LocalLlamaCpp => tr!("This computer").to_owned(),
        _ => profile.label.clone(),
    }
}

/// What the mark of a loaded local model says: which one, and how much RAM it uses.
pub fn in_memory(name: &str, now: &InMemory) -> String {
    match now.bytes {
        _ if now.loading => tr!("{name} is loading into RAM", name),
        Some(bytes) => tr!(
            "{name} is loaded and uses {amount} of RAM",
            name,
            amount = size(bytes)
        ),
        None => tr!("{name} is loaded in RAM", name),
    }
}

/// Where a widget stands.
pub fn widget_place(place: WidgetPlace) -> &'static str {
    match place {
        WidgetPlace::Sidebar => tr!("Sidebar"),
        WidgetPlace::AboveMessage => tr!("Above the message box"),
        WidgetPlace::SidePanel => tr!("Side panel"),
        WidgetPlace::StatusBar => tr!("Status bar"),
        WidgetPlace::NewChat => tr!("New chat page"),
        WidgetPlace::Floating => tr!("Over the window"),
    }
}

/// How much a page of the settings holds, for the row that opens it: "2 files", "4 saved".
/// Empty when it holds nothing.
pub fn holds(place: Place, count: usize) -> String {
    if count == 0 {
        return String::new();
    }
    match place {
        Place::Instructions => count!(count, "{n} file", "{n} files"),
        Place::Checks | Place::Hooks => count!(count, "{n} command", "{n} commands"),
        Place::Approvals => count!(count, "{n} approval", "{n} approvals"),
        Place::Sources => count!(count, "{n} address", "{n} addresses"),
        Place::Changes => count!(count, "{n} change", "{n} changes"),
        _ => count!(count, "{n} saved", "{n} saved"),
    }
}

/// What an allowance of a provider is called: "5-hour", "Weekly" or its own name.
pub fn allowance(window: &UsageWindow) -> String {
    match (window.label.as_str(), window.kind) {
        ("", UsageWindowKind::Session) => tr!(in "of an allowance", "Session").to_owned(),
        ("", UsageWindowKind::Weekly) => tr!(in "of an allowance", "Weekly").to_owned(),
        ("", UsageWindowKind::Monthly) => tr!(in "of an allowance", "Monthly").to_owned(),
        ("", UsageWindowKind::Other) => tr!("Allowance").to_owned(),
        ("5-hour", _) => tr!("5-hour").to_owned(),
        _ => of_core(&window.name()),
    }
}

/// The same where there is room for a few letters only: "5h" or "wk".
pub fn allowance_in_short(window: &UsageWindow) -> String {
    match (window.label.is_empty(), window.kind) {
        (true, UsageWindowKind::Session) => tr!("se").to_owned(),
        (true, UsageWindowKind::Weekly) => tr!("wk").to_owned(),
        (true, UsageWindowKind::Monthly) => tr!("mo").to_owned(),
        (true, UsageWindowKind::Other) => tr!("al").to_owned(),
        _ if window.label == "5-hour" => tr!("5h").to_owned(),
        _ => window.short_name().to_lowercase(),
    }
}

/// An amount of money: "$0.42", or "0,42 $" where the sign follows.
pub fn cost(currency: &str, millionths: u64) -> String {
    let amount = cost_text("", millionths);
    let amount = amount.replace('.', &language().point().to_string());
    match language() {
        Language::English => format!("{currency}{amount}"),
        Language::German | Language::Russian => format!("{amount}\u{a0}{currency}"),
    }
}

/// An amount as a provider wrote it, "$18.40" or "18.40 USD", the way people here do.
pub fn amount(text: &str) -> String {
    if language() == Language::English {
        return text.to_owned();
    }
    let sign: String = text.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let rest = &text[sign.len()..];
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.');
    let (number, after) = rest.split_at(end.unwrap_or(rest.len()));
    if number.is_empty() || sign.chars().count() > 3 {
        return text.to_owned();
    }
    let number = number.replace('.', &language().point().to_string());
    match sign.strip_prefix('-') {
        None if sign.is_empty() => format!("{number}{after}"),
        None => format!("{number}\u{a0}{}{after}", sign.trim()),
        Some("") => format!("-{number}{after}"),
        Some(sign) => format!("-{number}\u{a0}{}{after}", sign.trim()),
    }
}

/// How long until an allowance starts anew: "2 d 4 h". Nothing where that is not known
/// or has already happened.
pub fn starts_anew_in(window: &UsageWindow, now: u64) -> Option<String> {
    let seconds = window.resets_at_unix_seconds?.checked_sub(now)?;
    let (days, hours, minutes) = (
        seconds / 86_400,
        seconds % 86_400 / 3_600,
        seconds % 3_600 / 60,
    );
    Some(match (days, hours, minutes) {
        _ if seconds == 0 => return None,
        (0, 0, 0) => tr!("under a minute").to_owned(),
        (0, 0, minutes) => tr!("{minutes} min", minutes),
        (0, hours, 0) => tr!("{hours} h", hours),
        (0, hours, minutes) => tr!("{hours} h {minutes} min", hours, minutes),
        (days, 0, _) => tr!("{days} d", days),
        (days, hours, _) => tr!("{days} d {hours} h", days, hours),
    })
}

/// A day such as "December 26, 2026".
pub fn day(day: time::Date) -> String {
    let (month, number, year) = (month_in_date(day.month()), day.day(), day.year());
    tr!("{month} {day}, {year}", month, day = number, year)
}

/// The translation where there is one. Names of things have none, and that is no gap.
pub fn look(english: &str) -> &str {
    let words = language().words();
    let forms = words.and_then(|words| words.get(english));
    forms.map_or(english, |forms| &forms[0])
}

/// Whether a text has a translation that reads the same.
pub fn same(english: &str) -> bool {
    let words = language().words();
    let forms = words.and_then(|words| words.get(english));
    forms.is_some_and(|forms| forms[0] == english)
}

fn forms(english: &'static str) -> Option<&'static [String]> {
    let words = language().words()?;
    let found = words.get(english);
    if cfg!(debug_assertions) && found.is_none() {
        MISSED.with_borrow_mut(|missed| missed.insert(english));
    }
    found.map(Vec::as_slice)
}

/// A text of Argentum. Use [`tr!`](crate::tr), so its translation is checked for.
pub fn text(english: &'static str) -> &'static str {
    forms(english).map_or(english, |forms| &forms[0])
}

/// A text whose English has more than one meaning. `key` is the text with its meaning.
pub fn meant(key: &'static str, english: &'static str) -> &'static str {
    forms(key).map_or(english, |forms| &forms[0])
}

/// A text with values in the places that are named in it, such as `{name}`. A value is
/// put in as it is, whatever it holds.
pub fn fill(english: &'static str, values: &[(&str, &dyn Display)]) -> String {
    put(text(english), values)
}

/// A text of a fixed table. It is translated when it is read, so a table can be
/// constant and still follow the language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said(&'static str);

impl Said {
    pub const fn new(english: &'static str) -> Self {
        Self(english)
    }

    pub const fn english(self) -> &'static str {
        self.0
    }

    pub fn now(self) -> &'static str {
        if self.0.is_empty() {
            return "";
        }
        text(self.0)
    }

    /// In the language that is spoken and in English, to be found by either.
    pub fn both(self) -> String {
        match self.now() {
            now if now == self.0 => now.to_owned(),
            now => format!("{now} {}", self.0),
        }
    }
}

/// A text of the list of things to add. What an owner or a publisher wrote stays.
#[expect(clippy::ptr_arg, reason = "whose text it is decides")]
pub fn listed(known: &Cow<'static, str>) -> Cow<'static, str> {
    match known {
        Cow::Borrowed(english) => Cow::Borrowed(look(english)),
        own => own.clone(),
    }
}

/// The same with the English text beside it, to be found by either.
#[expect(clippy::ptr_arg, reason = "whose text it is decides")]
pub fn listed_both(known: &Cow<'static, str>) -> String {
    match listed(known) {
        now if now == *known => now.into_owned(),
        now => format!("{now} {known}"),
    }
}

/// A name inside of a sentence, where only what is a name everywhere keeps its capital:
/// "GitHub token", but "server address".
pub fn inside(english: &str) -> String {
    let text = look(english);
    let word = text.split(' ').next().unwrap_or_default();
    let small = match language() {
        Language::English => ["Server", "Key", "Added", "In", "On"].contains(&word),
        Language::German => ["In", "Auf", "Von"].contains(&word),
        // A name from elsewhere is not in these letters.
        Language::Russian => {
            let own = |letter: char| ('\u{410}'..='\u{44f}').contains(&letter);
            word.starts_with(own) && !word.chars().skip(1).any(char::is_uppercase)
        }
    };
    if small {
        word.to_lowercase() + &text[word.len()..]
    } else {
        text.to_owned()
    }
}

/// A text for a number of things. The number stands at `{n}`.
pub fn count(
    number: u64,
    one: &'static str,
    more: &'static str,
    values: &[(&str, &dyn Display)],
) -> String {
    let language = language();
    let text = match forms(more) {
        Some(forms) => &forms[language.form(number).min(forms.len() - 1)],
        None if number == 1 => one,
        None => more,
    };
    let shown = whole(number);
    let mut all: Vec<(&str, &dyn Display)> = vec![("n", &shown)];
    all.extend_from_slice(values);
    put(text, &all)
}

fn put(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut whole = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        whole.push_str(&rest[..start]);
        rest = &rest[start..];
        let value = rest.find('}').and_then(|end| {
            let known = values.iter().find(|(name, _)| *name == &rest[1..end]);
            known.map(|(_, value)| (value, end + 1))
        });
        match value {
            Some((value, end)) => {
                whole.push_str(&value.to_string());
                rest = &rest[end..];
            }
            None => {
                whole.push('{');
                rest = &rest[1..];
            }
        }
    }
    whole.push_str(rest);
    whole
}

/// A number with this many places after the point, as the language writes it.
pub fn decimal(number: f64, places: usize) -> String {
    let text = format!("{number:.places$}");
    match language().point() {
        '.' => text,
        point => text.replace('.', &point.to_string()),
    }
}

/// A number and one place after the point.
pub fn tenth(whole: u64, tenth: u64) -> String {
    format!("{whole}{}{tenth}", language().point())
}

/// A size that was put in words elsewhere, such as "4.2 KB".
pub fn own_point(size: String) -> String {
    let (number, unit) = size.split_once(' ').unwrap_or((&size, ""));
    let unit = match unit {
        "B" => tr!("B"),
        "KB" => tr!("KB"),
        "MB" => tr!("MB"),
        _ => return size,
    };
    let point = language().point().to_string();
    format!("{} {unit}", number.replace('.', &point))
}

/// The short name of a day.
pub fn weekday(day: time::Weekday) -> &'static str {
    match day {
        time::Weekday::Monday => tr!("Mon"),
        time::Weekday::Tuesday => tr!("Tue"),
        time::Weekday::Wednesday => tr!("Wed"),
        time::Weekday::Thursday => tr!("Thu"),
        time::Weekday::Friday => tr!("Fri"),
        time::Weekday::Saturday => tr!("Sat"),
        time::Weekday::Sunday => tr!("Sun"),
    }
}

/// The short name of a month.
pub fn month(month: time::Month) -> &'static str {
    use time::Month;
    match month {
        Month::January => tr!("Jan"),
        Month::February => tr!("Feb"),
        Month::March => tr!("Mar"),
        Month::April => tr!("Apr"),
        Month::May => tr!(in "short", "May"),
        Month::June => tr!("Jun"),
        Month::July => tr!("Jul"),
        Month::August => tr!("Aug"),
        Month::September => tr!("Sep"),
        Month::October => tr!("Oct"),
        Month::November => tr!("Nov"),
        Month::December => tr!("Dec"),
    }
}

/// The name of a month beside a day.
pub fn month_in_date(month: time::Month) -> &'static str {
    use time::Month;
    match month {
        Month::January => tr!(in "in a date", "January"),
        Month::February => tr!(in "in a date", "February"),
        Month::March => tr!(in "in a date", "March"),
        Month::April => tr!(in "in a date", "April"),
        Month::May => tr!(in "in a date", "May"),
        Month::June => tr!(in "in a date", "June"),
        Month::July => tr!(in "in a date", "July"),
        Month::August => tr!(in "in a date", "August"),
        Month::September => tr!(in "in a date", "September"),
        Month::October => tr!(in "in a date", "October"),
        Month::November => tr!(in "in a date", "November"),
        Month::December => tr!(in "in a date", "December"),
    }
}

/// The name of a month by itself.
pub fn month_alone(month: time::Month) -> &'static str {
    use time::Month;
    match month {
        Month::January => tr!(in "alone", "January"),
        Month::February => tr!(in "alone", "February"),
        Month::March => tr!(in "alone", "March"),
        Month::April => tr!(in "alone", "April"),
        Month::May => tr!(in "alone", "May"),
        Month::June => tr!(in "alone", "June"),
        Month::July => tr!(in "alone", "July"),
        Month::August => tr!(in "alone", "August"),
        Month::September => tr!(in "alone", "September"),
        Month::October => tr!(in "alone", "October"),
        Month::November => tr!(in "alone", "November"),
        Month::December => tr!(in "alone", "December"),
    }
}

/// A whole number, with its thousands set apart.
pub fn whole(number: u64) -> String {
    let digits = number.to_string();
    let apart = match language() {
        Language::English => ',',
        Language::German => '.',
        Language::Russian => '\u{a0}',
    };
    let mut text = String::with_capacity(digits.len() + 4);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(apart);
        }
        text.push(digit);
    }
    text
}

/// "3.9 million", "42 thousand" or "812".
pub fn tokens(amount: u64) -> String {
    match amount {
        0..=999 => amount.to_string(),
        1_000..=999_499 => tr!(
            "{amount} thousand",
            amount = decimal(amount as f64 / 1e3, 0)
        ),
        _ => tr!("{amount} million", amount = decimal(amount as f64 / 1e6, 1)),
    }
}

/// "December 5".
pub fn date(day: time::Date) -> String {
    let (month, day) = (month_in_date(day.month()), day.day());
    tr!("{month} {day}", month, day)
}

#[cfg(test)]
mod tests;
