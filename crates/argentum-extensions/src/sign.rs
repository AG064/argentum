// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! How the sign on the screen looks and what it says while the agent uses an
//! application. The theme gives the color and the app gives the words in the
//! language of its owner. A question for permission gets only the words from
//! here: its colors never follow a theme.

use std::sync::{PoisonError, RwLock};

use argentum_domain::UiColor;

const fn color(r: u8, g: u8, b: u8) -> UiColor {
    UiColor { r, g, b, a: 255 }
}

/// The Argentum red, until a theme says otherwise.
pub(crate) const RED: UiColor = color(0xD2, 0x20, 0x2E);
const WHITE: UiColor = color(0xFF, 0xFF, 0xFF);
const BLACK: UiColor = color(0x0B, 0x0B, 0x0C);
/// A line has to stand out this much from a white and from a black screen.
const SEEN: f64 = 3.0;

/// What the agent does with a control. The names come from the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing<'a> {
    Press(&'a str),
    Click(&'a str),
    Fill(&'a str),
    TurnOn(&'a str),
    TurnOff(&'a str),
    Open(&'a str),
    Close(&'a str),
    ScrollUp,
    ScrollDown,
    ScrollLeft,
    ScrollRight,
    WaitFor(&'a str),
    Type,
    TypeIn(&'a str),
}

/// Everything the sign and the question say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text<'a> {
    /// On the edge of a window in use.
    UsingWindow,
    /// Beside the cursor.
    LookingAtWindow,
    LookingAtScreen,
    Thinking,
    /// A step, and which one of how many.
    Step(Doing<'a>, usize, usize),
    /// Words of a step that still waits for its control.
    Waits(&'a str),
    /// The button that ends phone use, and what a screen reader says for it.
    Stop,
    StopAbout,
    /// The question beside an application.
    MayUse,
    WholeRun,
    TooLong(usize),
    /// One line of what the agent wants to do, as the core words it.
    Line(&'a str),
    Allow,
    AllowRun,
    Refuse,
}

struct Look {
    line: UiColor,
    say: fn(&Text<'_>) -> String,
}

static LOOK: RwLock<Look> = RwLock::new(Look {
    line: RED,
    say: english,
});

/// The sign takes this color from now on.
pub fn wear(line: UiColor) {
    LOOK.write().unwrap_or_else(PoisonError::into_inner).line = UiColor { a: 255, ..line };
}

/// The words come from `say` from now on.
pub fn speak(say: fn(&Text<'_>) -> String) {
    LOOK.write().unwrap_or_else(PoisonError::into_inner).say = say;
}

/// `text` in the language of the owner. Names an application gives its controls
/// cannot turn the words around or hide some.
pub(crate) fn say(text: Text<'_>) -> String {
    let say = LOOK.read().unwrap_or_else(PoisonError::into_inner).say;
    plain(&say(&text))
}

/// Without the marks that change the order or the look of the text around them.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .map(|one| match one {
            '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}' => '\u{FFFD}',
            one => one,
        })
        .collect()
}

/// The colors of the sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Colors {
    pub(crate) line: UiColor,
    /// Words on the line color, and the edge of the cursor.
    pub(crate) ink: UiColor,
    /// Beside a line that would get lost on a white or on a black screen.
    pub(crate) rim: Option<UiColor>,
}

impl Colors {
    pub(crate) fn of(line: UiColor) -> Self {
        let (white, black) = (line.contrast(WHITE), line.contrast(BLACK));
        let ink = if white >= black { WHITE } else { BLACK };
        Self {
            line,
            ink,
            rim: (white.min(black) < SEEN).then_some(ink),
        }
    }

    pub(crate) fn now() -> Self {
        Self::of(LOOK.read().unwrap_or_else(PoisonError::into_inner).line)
    }
}

/// What it says when no app translates it, as in the terminal.
fn english(text: &Text<'_>) -> String {
    match *text {
        Text::UsingWindow => "Argentum is using this window".into(),
        Text::LookingAtWindow => "Looking at this window".into(),
        Text::LookingAtScreen => "Looking at the screen".into(),
        Text::Thinking => "Thinking about the next step".into(),
        Text::Step(doing, number, steps) => {
            let doing = match doing {
                Doing::Press(name) => format!("Pressing {name}"),
                Doing::Click(name) => format!("Clicking {name}"),
                Doing::Fill(name) => format!("Filling in {name}"),
                Doing::TurnOn(name) => format!("Turning on {name}"),
                Doing::TurnOff(name) => format!("Turning off {name}"),
                Doing::Open(name) => format!("Opening {name}"),
                Doing::Close(name) => format!("Closing {name}"),
                Doing::ScrollUp => "Scrolling up".into(),
                Doing::ScrollDown => "Scrolling down".into(),
                Doing::ScrollLeft => "Scrolling left".into(),
                Doing::ScrollRight => "Scrolling right".into(),
                Doing::WaitFor(name) => format!("Waiting for {name}"),
                Doing::Type => "Typing".into(),
                Doing::TypeIn(name) => format!("Typing in {name}"),
            };
            if steps > 1 {
                format!("{doing} ({number} of {steps})")
            } else {
                doing
            }
        }
        Text::Waits(step) => format!("Waiting. Next: {step}"),
        Text::Stop => "Argentum: Stop".into(),
        Text::StopAbout => "Argentum is using this phone. Stop".into(),
        Text::MayUse => "May Argentum use this application?".into(),
        Text::WholeRun => {
            "In this run: the agent may use any of your applications until it is done.".into()
        }
        Text::Line(line) => line.to_owned(),
        Text::TooLong(1) => {
            "1 step, too long to show here. Open Argentum to read and allow it.".into()
        }
        Text::TooLong(steps) => {
            format!("{steps} steps, too long to show here. Open Argentum to read and allow them.")
        }
        Text::Allow => "Allow once".into(),
        Text::AllowRun => "Allow in this run".into(),
        Text::Refuse => "Deny".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_of_a_theme_gives_a_sign_that_can_be_seen() {
        let red = Colors::of(RED);
        assert_eq!((red.ink, red.rim), (WHITE, None));
        for red in (0..=255).step_by(15) {
            for green in (0..=255).step_by(15) {
                for blue in (0..=255).step_by(15) {
                    let colors = Colors::of(color(red, green, blue));
                    assert!(colors.line.contrast(colors.ink) >= 4.4, "{colors:?}");
                    for screen in [WHITE, BLACK] {
                        let line = colors.line.contrast(screen) >= SEEN;
                        let rim = colors.rim.is_some_and(|rim| rim.contrast(screen) >= SEEN);
                        assert!(line || rim, "{colors:?} on {screen:?}");
                    }
                }
            }
        }
    }
}
