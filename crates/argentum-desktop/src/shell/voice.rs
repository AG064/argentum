// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speaking a message, talking live and hearing an answer.

use argentum_view::{
    jobs::Report,
    turn::Step,
    voice::{Ear, Fix, Heard, Reading, SAMPLE},
};

use super::*;
use crate::{
    kit::{quiet, tip},
    theme::Theme,
};

/// "0:07"
fn clock(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The words go to the end of what is written already.
fn with_words(written: &str, words: &str) -> String {
    let between = if written.is_empty() || written.ends_with(char::is_whitespace) {
        ""
    } else {
        " "
    };
    format!("{written}{between}{words}")
}

impl Shell {
    /// Takes what the microphone or the speakers did.
    pub(super) fn hear_voice(&mut self, report: &Report, cx: &mut Context<Self>) {
        match self.voice.hear(report) {
            Some(Heard::Write(words)) => self.write(words, cx),
            Some(Heard::StopRun) => {
                if self.live() {
                    self.desk.stop();
                }
            }
            Some(Heard::Tell(text)) => self.say(text.into(), None, cx),
            None => {}
        }
        // The settings and the Marketplace stand where the message box was.
        if (self.in_settings || self.in_market)
            && let Some(trouble) = self.voice.trouble()
        {
            let text = trouble.text.clone().into();
            self.voice.close_trouble();
            self.say(text, None, cx);
        }
        cx.notify();
    }

    fn write(&mut self, words: String, cx: &mut Context<Self>) {
        let (window, field) = (self.window, self.field.clone());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    field.update(cx, |field, cx| {
                        let text = with_words(field.text(), &words);
                        field.put(&text, window, cx);
                    });
                })
                .ok();
        });
    }

    /// Reads what is to be read, and sends what was said live.
    pub(super) fn follow_voice(&mut self, cx: &mut Context<Self>) {
        self.voice.watch(&self.desk);
        if let Some(text) = self.voice.to_send() {
            if !self.live() && self.desk.ready() && self.desk.model().is_none() {
                self.voice.close_ear();
                self.say("Choose a model first".into(), None, cx);
            } else {
                let live = self.live();
                if self.desk.send(&text, now_ms()) {
                    self.voice.sent();
                    if !live {
                        self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
                    }
                }
            }
        }
        let reading = self.voice.reading();
        let row = match reading {
            Some(Reading::Reply(run)) => {
                let mut entries = self.desk.entries().iter();
                entries.position(|entry| entry.run == run)
            }
            _ => None,
        };
        self.chat.update(cx, |chat, cx| chat.set_reading(row, cx));
        let tries = reading == Some(Reading::Sample);
        self.settings
            .update(cx, |settings, cx| settings.set_trying(tries, cx));
    }

    pub(super) fn dictate(&mut self, cx: &mut Context<Self>) {
        self.voice.dictate(now_ms());
        // The seconds go on while nothing else happens.
        self.ticks = matches!(self.voice.ear(), Ear::Dictating(_)).then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let goes_on = this.update(cx, |this, cx| {
                        cx.notify();
                        matches!(this.voice.ear(), Ear::Dictating(_))
                    });
                    if !goes_on.unwrap_or_default() {
                        return;
                    }
                }
            })
        });
        self.settle(cx);
        cx.notify();
    }

    fn talk(&mut self, cx: &mut Context<Self>) {
        self.voice.talk();
        self.settle(cx);
        cx.notify();
    }

    /// Reads an answer, or stops reading it.
    pub(super) fn read_aloud(&mut self, row: usize) {
        let Some(run) = self.desk.entries().get(row).map(|entry| entry.run) else {
            return;
        };
        let turn = self.desk.turn(row);
        let said = turn
            .as_ref()
            .and_then(|turn| match &turn.steps()[turn.answer()?].1 {
                Step::Said { text, .. } => Some(text.as_str()),
                _ => None,
            });
        if let Some(text) = said {
            self.voice.read(Reading::Reply(run), text);
        }
    }

    pub(super) fn try_voice(&mut self, cx: &mut Context<Self>) {
        self.voice.read(Reading::Sample, SAMPLE);
        self.settle(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn show_dictation(&mut self, seconds: i64, cx: &mut Context<Self>) {
        self.voice.dictate(now_ms() - seconds * 1000);
        self.settle(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn show_talk(&mut self, cx: &mut Context<Self>) {
        self.talk(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn show_reading(&mut self, cx: &mut Context<Self>) {
        self.read_aloud(self.desk.entries().len().saturating_sub(1));
        self.settle(cx);
    }

    /// Nothing listens or speaks where it cannot be seen and stopped. The words so far
    /// are kept.
    pub(super) fn leave_voice(&mut self, cx: &mut Context<Self>) {
        if let Ear::Dictating(since) = self.voice.ear() {
            self.voice.dictate(since);
        } else if self.voice.ear() == Ear::Live {
            self.voice.close_ear();
        }
        self.voice.stop_reading();
        self.settle(cx);
    }

    /// What Escape ends first. Says whether there was something.
    pub(super) fn hush(&mut self, cx: &mut Context<Self>) -> bool {
        if matches!(self.voice.ear(), Ear::Dictating(_) | Ear::Writing) {
            self.voice.close_ear();
        } else if self.voice.reading().is_some() {
            self.voice.stop_reading();
        } else if self.voice.ear() == Ear::Live && !self.live() {
            self.voice.close_ear();
        } else {
            return false;
        }
        self.settle(cx);
        cx.notify();
        true
    }

    /// Buttons to speak, beside the one that sends.
    pub(super) fn speak_buttons(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.voice.listens() || self.voice.ear() != Ear::Closed {
            return None;
        }
        Some(
            div()
                .flex()
                .gap(px(2.))
                .child(
                    icon_button("dictate", "mic", "Dictate", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.dictate(cx))),
                )
                .child(
                    icon_button("talk", "audio-lines", "Talk", cx)
                        .on_click(cx.listener(|this, _, _, cx| this.talk(cx))),
                ),
        )
    }

    /// Stands where the button that sends is, while a message is dictated.
    pub(super) fn dictation(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let row = div().flex().items_center().gap(px(4.));
        match self.voice.ear() {
            Ear::Dictating(since) => {
                let time = clock(now_ms() - since);
                Some(
                    row.child(live_dot("listens", cx))
                        .child(
                            div()
                                .id("dictated")
                                .role(Role::Timer)
                                .named("Dictating")
                                .aria_value(time.clone())
                                .min_w(px(34.))
                                .text_size(look.size(13.))
                                .text_color(look.text_2)
                                .child(time),
                        )
                        .child(icon_button("discard", "x", "Discard (Esc)", cx).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.hush(cx);
                            }),
                        ))
                        .child(
                            self.round("done", "Done", cx)
                                .bg(look.text)
                                .cursor_pointer()
                                .hover(|style| style.opacity(0.88))
                                .child(icon_alone("check", px(18.), look.canvas))
                                .tooltip(tip("Done (Enter)"))
                                .on_click(cx.listener(|this, _, _, cx| this.dictate(cx))),
                        ),
                )
            }
            Ear::Writing => Some(
                row.child(
                    div()
                        .id("writes down")
                        .role(Role::Status)
                        .aria_value("Writing")
                        .pr(px(6.))
                        .text_size(look.size(13.))
                        .text_color(look.text_3)
                        .child("Writing"),
                )
                .child(
                    self.round("done", "Done", cx)
                        .bg(look.pressed)
                        .child(icon_alone("check", px(18.), look.text_3)),
                ),
            ),
            Ear::Closed | Ear::Live => None,
        }
    }

    /// While the microphone stays open, or something is read.
    pub(super) fn speaking(
        &self,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let live = self.voice.ear() == Ear::Live;
        let reads = self.voice.reading().is_some();
        if !live && !reads {
            return None;
        }
        let words = if reads {
            "Reading aloud"
        } else {
            "Listening. Each sentence is sent"
        };
        Some(
            self.bar(look)
                .child(if reads {
                    icon("volume", look.text_2).into_any_element()
                } else {
                    live_dot("listens", cx).into_any_element()
                })
                .child(
                    div()
                        .id("speaking")
                        .role(Role::Status)
                        .aria_value(words)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(words),
                )
                .when(reads, |row| {
                    row.child(
                        quiet("stop reading", "Stop reading", cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.voice.stop_reading();
                                this.settle(cx);
                                cx.notify();
                            },
                        )),
                    )
                })
                .when(live, |row| {
                    row.child(
                        quiet("end talk", "End talk", cx)
                            .on_click(cx.listener(|this, _, _, cx| this.talk(cx))),
                    )
                }),
        )
    }

    /// Why nothing was heard or read, and where that can be changed.
    pub(super) fn voice_trouble(
        &self,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let trouble = self.voice.trouble()?;
        Some(
            self.bar(look)
                .child(icon("triangle-alert", look.danger))
                .child(
                    div()
                        .id("voice trouble")
                        .role(Role::Alert)
                        .aria_value(trouble.text.clone())
                        .flex_1()
                        .min_w_0()
                        .py(look.space(9.))
                        .line_height(relative(1.45))
                        .child(trouble.text.clone()),
                )
                .children(trouble.fix.map(|fix| {
                    button("voice fix", fix.label(), cx).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.voice.close_trouble();
                            this.fix_voice(fix, window, cx);
                        },
                    ))
                }))
                .child(
                    icon_button("close trouble", "x", "Dismiss", cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.voice.close_trouble();
                            cx.notify();
                        },
                    )),
                ),
        )
    }

    fn fix_voice(&mut self, fix: Fix, window: &mut Window, cx: &mut Context<Self>) {
        match fix.page() {
            Some(page) => cx.open_url(page),
            None => self.show_settings(Some(Place::Voice), window, cx),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_words_join_the_message() {
        assert_eq!(with_words("", "Add a test."), "Add a test.");
        assert_eq!(with_words("Fix it.", "Add a test."), "Fix it. Add a test.");
        assert_eq!(with_words("Fix it.\n", "Then test."), "Fix it.\nThen test.");
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(67_900), "1:07");
        assert_eq!(clock(-5), "0:00");
    }
}
