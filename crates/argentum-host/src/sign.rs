// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The words on the screen while the agent uses an application, in the language of
//! the app.

use argentum_cli::sign::{Doing, Text};
use argentum_view::{count, say::of_use, tr};

pub(crate) fn say(text: &Text<'_>) -> String {
    match *text {
        Text::UsingWindow => tr!("Argentum is using this window").into(),
        Text::LookingAtWindow => tr!("Looking at this window").into(),
        Text::LookingAtScreen => tr!("Looking at the screen").into(),
        Text::Thinking => tr!("Thinking about the next step").into(),
        Text::Step(doing, number, steps) => {
            let doing = step(doing);
            if steps > 1 {
                tr!("{doing} ({number} of {steps})", doing, number, steps)
            } else {
                doing
            }
        }
        Text::Waits(step) => tr!("Waiting. Next: {step}", step),
        Text::Stop => tr!("Argentum: Stop").into(),
        Text::StopAbout => tr!("Argentum is using this phone. Stop").into(),
        Text::MayUse => tr!("May Argentum use this application?").into(),
        Text::WholeRun => {
            tr!("In this run: the agent may use any of your applications until it is done.").into()
        }
        Text::TooLong(steps) => count!(
            steps,
            "{n} step, too long to show here. Open Argentum to read and allow it.",
            "{n} steps, too long to show here. Open Argentum to read and allow them."
        ),
        Text::Line(line) => of_use(line),
        Text::Allow => tr!("Allow once").into(),
        Text::AllowRun => tr!("Allow in this run").into(),
        Text::Refuse => tr!("Deny").into(),
    }
}

fn step(doing: Doing<'_>) -> String {
    match doing {
        Doing::Press(name) => tr!("Pressing {name}", name),
        Doing::Click(name) => tr!("Clicking {name}", name),
        Doing::Fill(name) => tr!("Filling in {name}", name),
        Doing::TurnOn(name) => tr!("Turning on {name}", name),
        Doing::TurnOff(name) => tr!("Turning off {name}", name),
        Doing::Open(name) => tr!("Opening {name}", name),
        Doing::Close(name) => tr!("Closing {name}", name),
        Doing::ScrollUp => tr!("Scrolling up").into(),
        Doing::ScrollDown => tr!("Scrolling down").into(),
        Doing::ScrollLeft => tr!("Scrolling left").into(),
        Doing::ScrollRight => tr!("Scrolling right").into(),
        Doing::WaitFor(name) => tr!("Waiting for {name}", name),
        Doing::Type => tr!("Typing").into(),
        Doing::TypeIn(name) => tr!("Typing in {name}", name),
    }
}

#[cfg(test)]
mod tests {
    use argentum_view::say::{Language, speak_here};

    use super::*;

    #[test]
    fn the_sign_speaks_the_language_of_the_app() {
        let press = Text::Step(Doing::Press("Save"), 2, 5);
        for (language, step, question) in [
            (
                Language::English,
                "Pressing Save (2 of 5)",
                "May Argentum use this application?",
            ),
            (
                Language::German,
                "Drückt Save (2 von 5)",
                "Darf Argentum diese App benutzen?",
            ),
            (
                Language::Russian,
                "Нажимает Save (2 из 5)",
                "Разрешить Argentum работать в этом приложении?",
            ),
        ] {
            speak_here(Some(language));
            assert_eq!(say(&press), step);
            assert_eq!(say(&Text::MayUse), question);
        }
        speak_here(None);
    }
}
