// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Voice: how Argentum sounds, and its own voice.

use argentum_view::{
    jobs::Job,
    market::size,
    settings::{Place, Value},
    voice::{OwnVoice, Stage},
};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{Asked, Settings, SettingsEvent, allow::Question};
use crate::{
    kit::{bar, name, row},
    theme::theme,
};

impl Settings {
    /// Whether the sample is read right now.
    pub fn set_trying(&mut self, tries: bool, cx: &mut Context<Self>) {
        if self.tries != tries {
            self.tries = tries;
            cx.notify();
        }
    }

    pub(super) fn voice(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections = Vec::new();
        let own = self.known.own_voice.as_ref();
        sections.extend(own.and_then(|own| self.voice_question(own, cx)));
        let sample = row(
            name("Sample", None, cx),
            self.press(
                "sample",
                if self.tries { "Stop" } else { "Play" },
                cx,
                |_, _, cx| cx.emit(SettingsEvent::TryVoice),
            ),
            cx,
        );
        sections.extend(self.group(
            Place::Voice,
            "Speaking",
            vec![sample.into_any_element()],
            cx,
        ));
        if let Some(own) = own {
            sections.push(self.section("Argentum's voice", vec![self.own_voice(own, cx)], cx));
        }
        sections
    }

    fn own_voice(&self, own: &OwnVoice, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let line = match own.stage {
            Stage::Absent | Stage::Here => {
                format!("English, Russian and more, {}", size(own.bytes))
            }
            Stage::Coming(here) => format!("{} of {}", size(here), size(own.bytes)),
        };
        let control = match own.stage {
            Stage::Absent => self.press("get voice", "Get", cx, |this, _, cx| {
                this.asked = Some(Asked::GetVoice);
                cx.notify();
            }),
            Stage::Coming(_) => self.press("leave voice", "Cancel", cx, |this, _, cx| {
                this.job(Job::LeaveVoice, cx);
            }),
            Stage::Here => self.bin(
                "remove voice".to_owned(),
                format!("Remove {}", own.name),
                cx,
                |this, _, cx| {
                    this.asked = Some(Asked::RemoveVoice);
                    cx.notify();
                },
            ),
        };
        div()
            .child(row(
                name(own.name.clone(), Some(line.into()), cx),
                control,
                cx,
            ))
            .children(match own.stage {
                Stage::Coming(here) => Some(div().px(px(16.)).pb(look.space(16.)).child(bar(
                    here as f32 / own.bytes.max(1) as f32,
                    look.silver,
                    look.line_strong,
                ))),
                _ => None,
            })
            .into_any_element()
    }

    fn voice_question(&self, own: &OwnVoice, cx: &mut Context<Self>) -> Option<AnyElement> {
        let called = &own.name;
        let bytes = size(own.bytes);
        let (question, job) = match (&self.asked, own.stage) {
            (Some(Asked::GetVoice), Stage::Absent) => (
                Question {
                    title: format!("Get {called}?").into(),
                    command: None,
                    facts: vec![
                        ("Size".into(), bytes.into()),
                        ("From".into(), own.from.clone().into()),
                        ("License".into(), own.license.clone().into()),
                    ],
                    text: "Speaks on this computer. Nothing it reads is sent anywhere.".into(),
                    yes: "Get",
                },
                Job::GetVoice,
            ),
            (Some(Asked::RemoveVoice), Stage::Here) => (
                Question {
                    title: format!("Remove {called}?").into(),
                    command: None,
                    facts: Vec::new(),
                    text: format!("Frees {bytes}. Getting it back is a new download.").into(),
                    yes: "Remove",
                },
                Job::RemoveVoice,
            ),
            _ => return None,
        };
        let called = called.clone();
        Some(self.asks(question, cx, move |this, cx| {
            this.asked = None;
            // The system's voice reads from then on.
            if job == Job::RemoveVoice && this.book.get("voice.name").word() == called {
                this.set("voice.name", Value::is(""), cx);
            }
            this.job(job.clone(), cx);
            cx.notify();
        }))
    }
}
