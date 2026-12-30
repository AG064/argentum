// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The goal of a chat: the line on the message box, and the dialog that sets one.

use argentum_view::{
    domain::{AppCommand, SessionId, VerificationRunnerId},
    goal::{AMOUNTS, Aim, MAX_CHECKS, Shown, Stand, Word},
};

use super::*;
use crate::{
    icons::icon_at,
    kit::{OnPane, input, main_button, over_window, quiet, step_inside, switch},
    theme::Theme,
};

/// A goal that is being written down.
pub(super) struct Aiming {
    text: Entity<Field>,
    /// One field for each of the amounts.
    amounts: Vec<Entity<Field>>,
    checks: Vec<VerificationRunnerId>,
    confirm: bool,
    /// The switch was pressed, so it moves.
    moved: bool,
    more: bool,
    /// The amount that cannot be read, and why.
    refused: Option<(usize, String)>,
    focus: FocusHandle,
    /// Where the keyboard was before.
    from: Option<FocusHandle>,
    _watch: Vec<Subscription>,
}

impl Aiming {
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl Shell {
    // The line

    /// What the chat works towards and how far it is, in one line on the message box.
    /// Pressed, it says more.
    pub(super) fn goal_line(&self, look: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_shown("shown.goal", cx) {
            return None;
        }
        let shown = self.desk.goal_shown(now_ms())?;
        let open = self.goal_open;
        let (text, focus) = (look.text_2, look.accent_ink);
        let (name, line) = (shown.name(), shown.line().to_owned());
        let stop = if name.ends_with('?') { "" } else { "." };
        let named = match &shown.used {
            Some(used) => format!("{name}{stop} {line}, {used}"),
            None => format!("{name}{stop} {line}"),
        };
        let mark = if shown.stand == Stand::Reached {
            "check"
        } else {
            "target"
        };
        let head = div()
            .id("goal")
            .role(Role::Button)
            .named(named)
            .aria_expanded(open)
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .h(look.space(36.))
            .pl(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(look.round(9.))
            .text_color(look.text_3)
            .cursor_pointer()
            .hover(move |style| style.text_color(text))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(icon_at(mark, px(15.), look.text_2))
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.6))
                    .truncate()
                    .text_color(look.text)
                    .child(name),
            )
            // Opened, the whole goal stands above.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(!open, |words| words.child(line)),
            )
            .children(shown.used.clone().map(|used| {
                div()
                    .flex_none()
                    .min_w(px(28.))
                    .text_right()
                    .text_size(look.size(12.5))
                    .child(used)
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.goal_open = !this.goal_open;
                cx.notify();
            }));
        Some(
            div()
                .w_full()
                .when(open, |slot| slot.child(self.goal_more(&shown, look)))
                .child(
                    div().w_full().flex().items_center().child(head).child(
                        div()
                            .flex_none()
                            .pl(px(8.))
                            .pr(px(5.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .children(self.goal_buttons(&shown, look, cx)),
                    ),
                )
                .into_any_element(),
        )
    }

    fn goal_buttons(&self, shown: &Shown, look: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let size = look.space(28.);
        let small = |id: &'static str, name: &'static str, label: &'static str, cx: &App| {
            icon_button(id, name, label, cx).size(size)
        };
        if matches!(shown.word, Some(Word::Reached(_) | Word::Passes)) {
            return vec![
                button("goal yes", tr!("Confirm"), cx)
                    .h(size)
                    .on_click(cx.listener(|this, _, _, cx| this.answer_goal(true, cx)))
                    .into_any_element(),
                quiet("goal no", tr!("Not yet"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.answer_goal(false, cx)))
                    .into_any_element(),
            ];
        }
        match shown.stand {
            Stand::Working => vec![
                small("goal pause", "pause", tr!("Pause goal"), cx)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.desk.pause_goal();
                        this.settle(cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            ],
            Stand::Reached => vec![
                small("goal close", "x", tr!("Remove goal"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.remove_goal(false, cx)))
                    .into_any_element(),
            ],
            Stand::Waits | Stand::Paused => {
                let mut all = vec![
                    small("goal remove", "trash", tr!("Remove goal"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.remove_goal(true, cx)))
                        .into_any_element(),
                ];
                if shown.goes {
                    let on = small("goal on", "play", tr!("Continue goal"), cx);
                    let on = on.on_click(cx.listener(|this, _, _, cx| {
                        this.desk.go_on(now_ms());
                        this.chat.update(cx, |chat, cx| chat.go_to_end(cx));
                        this.settle(cx);
                        cx.notify();
                    }));
                    all.push(on.into_any_element());
                }
                // While another run works, the goal can only stay as it is written.
                if !self.desk.is_busy() {
                    let edit = small("goal edit", "pencil", tr!("Edit goal"), cx);
                    let edit = edit.on_click(cx.listener(|this, _, window, cx| {
                        this.write_goal(window, cx);
                    }));
                    all.push(edit.into_any_element());
                }
                all
            }
        }
    }

    fn answer_goal(&mut self, reached: bool, cx: &mut Context<Self>) {
        self.desk.answer_goal(reached, now_ms());
        self.settle(cx);
        cx.notify();
    }

    /// A goal that is not reached can come back.
    fn remove_goal(&mut self, back: bool, cx: &mut Context<Self>) {
        let known = self.desk.open().zip(self.desk.goal().map(Aim::of));
        self.goal_open = false;
        self.desk.remove_goal();
        if let Some((chat, aim)) = known.filter(|_| back) {
            self.goal_gone = Some(aim);
            self.say(tr!("Goal removed").into(), Some(Undo::Goal(chat)), cx);
        }
        self.settle(cx);
        cx.notify();
    }

    pub(super) fn can_return_goal(&self, chat: SessionId) -> bool {
        self.goal_gone.is_some()
            && self.desk.open() == Some(chat)
            && self.desk.goal().is_none()
            && !self.desk.is_busy()
    }

    pub(super) fn return_goal(&mut self, cx: &mut Context<Self>) {
        if let Some(aim) = self.goal_gone.take() {
            self.desk.return_goal(aim);
            self.settle(cx);
        }
    }

    /// What the message "/goal" alone asks for.
    pub(super) fn show_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk.goal().is_some() {
            self.goal_open = true;
            cx.notify();
        } else {
            self.write_goal(window, cx);
        }
    }

    /// The seconds of a goal go on while nothing else happens.
    pub(super) fn watch_goal(&mut self, cx: &mut Context<Self>) {
        let ticks =
            |this: &Self, cx: &App| this.desk.goal_ticks() && this.is_shown("shown.goal", cx);
        if self.goal_ticks.is_some() || !ticks(self, cx) {
            return;
        }
        self.goal_ticks = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let goes = this.update(cx, |this, cx| {
                    let goes = ticks(this, cx);
                    if !goes {
                        this.goal_ticks = None;
                    }
                    cx.notify();
                    goes
                });
                if !goes.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    /// The whole goal, what was said about it, what it used, and its checks.
    fn goal_more(&self, shown: &Shown, look: &Theme) -> impl IntoElement + use<> {
        let facts = self.desk.goal_facts(now_ms()).into_iter().map(|fact| {
            div()
                .flex()
                .gap(px(6.))
                .child(div().text_color(look.text_3).child(fact.name))
                .child(fact.value)
        });
        let checks = self.desk.goal_checks();
        let checks = checks.into_iter().enumerate().map(|(ix, check)| {
            let (mark, state) = match check.passes {
                Some(true) => (icon("check", look.text_2).into_any_element(), tr!("Passed")),
                Some(false) => (icon("x", look.danger).into_any_element(), tr!("Failed")),
                None => (
                    div()
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(dot(look.line_strong))
                        .into_any_element(),
                    tr!("Not run yet"),
                ),
            };
            div()
                .id(("goal check", ix))
                .role(Role::ListItem)
                .named(check.name.clone())
                .aria_description(state)
                .flex()
                .items_center()
                .gap(px(6.))
                .child(mark)
                .child(check.name)
        });
        let checks: Vec<_> = checks.collect();
        let words = |id: &'static str, text: String, color: gpui::Hsla| {
            div()
                .id(id)
                .role(Role::Status)
                .named(text.clone())
                .max_h(look.size(13. * 1.45 * 6.))
                .overflow_y_scroll()
                .line_height(relative(1.45))
                .text_color(color)
                .child(text)
        };
        div()
            .px(px(12.))
            .pt(look.space(11.))
            .pb(look.space(10.))
            .border_b_1()
            .border_color(look.line)
            .flex()
            .flex_col()
            .gap(look.space(9.))
            .child(words("goal text", shown.text.clone(), look.text))
            .children(
                shown
                    .word
                    .as_ref()
                    .map(|word| words("goal says", word.said(), look.text_2)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(20.))
                    .gap_y(px(4.))
                    .children(facts),
            )
            .when(!checks.is_empty(), |more| {
                more.child(
                    div()
                        .id("goal checks")
                        .role(Role::List)
                        .named(tr!("Checks"))
                        .flex()
                        .flex_wrap()
                        .gap_x(px(20.))
                        .gap_y(px(4.))
                        .children(checks),
                )
            })
    }

    // The dialog

    /// Whether a goal can be set now.
    pub(super) fn takes_goal(&self, cx: &App) -> bool {
        self.is_shown("shown.goal", cx) && self.desk.ready() && !self.desk.is_busy()
    }

    /// Opens the dialog, with the goal the chat has.
    pub(super) fn write_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.takes_goal(cx) {
            return;
        }
        self.open = None;
        let aim = self.desk.goal().map(Aim::of).unwrap_or_default();
        let from = window.focused(cx);
        let text = cx.new(|cx| {
            Field::new(
                said!("Goal"),
                said!("What should be true at the end?"),
                6,
                cx,
            )
        });
        text.update(cx, |field, cx| field.put(&aim.text, window, cx));
        let amounts = AMOUNTS.iter().enumerate().map(|(ix, amount)| {
            let label = if amount.of_run {
                tr!("{name} of one run", name = amount.name.now())
            } else {
                amount.name.now().to_owned()
            };
            let field = cx.new(|cx| Field::new(label, said!("No limit"), 1, cx));
            if let Some(value) = aim.amount(ix) {
                field.update(cx, |field, cx| field.put(&amount.show(value), window, cx));
            }
            field
        });
        let amounts: Vec<_> = amounts.collect();
        let watch = std::iter::once(&text).chain(&amounts).map(|field| {
            cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                FieldEvent::Submitted => this.set_goal(window, cx),
                FieldEvent::Changed => {
                    if let Some(aiming) = &mut this.aiming {
                        aiming.refused = None;
                    }
                    cx.notify();
                }
            })
        });
        let watch = watch.collect();
        window.focus(&text.focus_handle(cx), cx);
        self.aiming = Some(Aiming {
            text,
            amounts,
            more: aim.is_detailed(),
            confirm: aim.confirm,
            checks: aim.checks,
            moved: false,
            refused: None,
            focus: cx.focus_handle(),
            from,
            _watch: watch,
        });
        self.pass(Order::App(AppCommand::InspectVerificationRunners), cx);
        self.pass(Order::App(AppCommand::ListStandingApprovals), cx);
        cx.notify();
    }

    pub(super) fn close_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(aiming) = self.aiming.take() else {
            return;
        };
        let handle = aiming.from.unwrap_or_else(|| self.place_focus(cx));
        window.focus(&handle, cx);
        cx.notify();
    }

    fn set_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.settings.read(cx).known().proofs();
        let Some(aiming) = &mut self.aiming else {
            return;
        };
        let text = aiming.text.read(cx).text().trim().to_owned();
        if text.is_empty() {
            window.focus(&aiming.text.focus_handle(cx), cx);
            return;
        }
        let mut aim = Aim {
            text,
            confirm: aiming.confirm && !aiming.checks.is_empty(),
            // What can no longer run here would keep the goal from ever being reached.
            checks: aiming
                .checks
                .iter()
                .filter(|check| known.iter().any(|one| one.runner == **check && !one.waits))
                .cloned()
                .collect(),
            ..Aim::default()
        };
        for (ix, amount) in AMOUNTS.iter().enumerate() {
            match amount.read(aiming.amounts[ix].read(cx).text()) {
                Ok(value) => aim.limit(ix, value),
                Err(why) => {
                    aiming.refused = Some((ix, why));
                    aiming.more |= ix > 1;
                    window.focus(&aiming.amounts[ix].focus_handle(cx), cx);
                    cx.notify();
                    return;
                }
            }
        }
        if self.desk.set_goal(aim) {
            self.aiming = None;
            self.goal_open = false;
            self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
            window.focus(&self.field.focus_handle(cx), cx);
            self.settle(cx);
        }
        cx.notify();
    }

    pub(super) fn goal_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let aiming = self.aiming.as_ref()?;
        let look = theme(cx).clone();
        let empty = aiming.text.read(cx).text().trim().is_empty() || self.desk.is_busy();
        let has = !aiming.checks.is_empty();
        let label = |text: &'static str| {
            div()
                .text_size(look.size(12.5))
                .text_color(look.text_2)
                .child(text)
        };
        let field = aiming.text.clone();
        let words = input(&look)
            .id("goal text")
            .h_auto()
            .min_h(look.space(64.))
            .py(look.space(8.))
            .items_start()
            .line_height(relative(1.5))
            .on_click(move |_, window, cx| window.focus(&field.focus_handle(cx), cx))
            .child(div().flex_1().min_w_0().child(aiming.text.clone()));
        let amounts = |from: usize, to: usize, cx: &App| {
            let small = narrow(window);
            div()
                .grid()
                .grid_cols(if small { 1 } else { 2 })
                .gap(px(12.))
                .children((from..to).map(|ix| self.amount(aiming, ix, &look, cx)))
        };
        let body = div()
            .id("goal body")
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(look.space(16.))
            .child(words)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(look.space(8.))
                    .child(label(tr!("Done when")))
                    .child(self.goal_ends(aiming, &look, cx)),
            )
            .when(has, |body| {
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(tr!("I confirm it myself"))
                        .child(
                            switch(
                                "goal confirm",
                                tr!("I confirm it myself"),
                                aiming.confirm,
                                aiming.moved,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(aiming) = &mut this.aiming {
                                    aiming.confirm = !aiming.confirm;
                                    aiming.moved = true;
                                }
                                cx.notify();
                            })),
                        ),
                )
            })
            .child(amounts(0, 2, cx))
            .child(
                quiet("goal limits", tr!("More limits"), cx)
                    .ml(px(-9.))
                    .self_start()
                    .gap(px(4.))
                    .aria_expanded(aiming.more)
                    .child(crate::icons::icon_at(
                        if aiming.more {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        px(13.),
                        look.text_3,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(aiming) = &mut this.aiming {
                            aiming.more = !aiming.more;
                        }
                        cx.notify();
                    })),
            )
            .when(aiming.more, |body| {
                body.child(amounts(2, 5, cx))
                    .child(label(tr!("Each run")))
                    .child(amounts(5, AMOUNTS.len(), cx))
            });
        let inside = aiming.focus.clone();
        let back = inside.clone();
        let (first, last) = (aiming.text.focus_handle(cx), aiming.text.focus_handle(cx));
        let card = div()
            .id("goal dialog")
            .role(Role::Dialog)
            .named(tr!("Goal"))
            .track_focus(&aiming.focus)
            .on_action(move |_: &NextControl, window, cx| {
                step_inside(true, &inside, &first, window, cx);
            })
            .on_action(move |_: &PreviousControl, window, cx| {
                step_inside(false, &back, &last, window, cx);
            })
            .w_full()
            .max_w(px(500.))
            .max_h(room(window).height - px(96.))
            .occlude()
            .flex()
            .flex_col()
            .gap(look.space(16.))
            .p(px(20.))
            .stands_on(look.float(), look.round(16.))
            .border_1()
            .border_color(look.rim())
            .shadow(look.floating())
            .text_size(look.size(13.5))
            .text_color(look.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(look.size(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon_alone("target", px(18.), look.text_2))
                    .child(tr!("Goal")),
            )
            .child(body)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("goal cancel", tr!("Cancel"), cx)
                            .h(look.space(34.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_goal(window, cx)),
                            ),
                    )
                    .child(
                        main_button("goal start", tr!("Start"), cx)
                            .when(empty, |start| start.opacity(0.45).cursor_default())
                            .on_click(cx.listener(|this, _, window, cx| this.set_goal(window, cx))),
                    ),
            )
            .with_animation("goal opens", arrive(), |card, time| {
                card.opacity(time).mt(px(12. * (1. - time)))
            });
        Some(over_window(card, gpui::black().opacity(0.45), window))
    }

    fn amount(&self, aiming: &Aiming, ix: usize, look: &Theme, cx: &App) -> impl IntoElement {
        let field = aiming.amounts[ix].clone();
        let handle = field.focus_handle(cx);
        let why = aiming.refused.as_ref().filter(|(at, _)| *at == ix);
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .text_size(look.size(12.5))
                    .text_color(look.text_2)
                    .child(AMOUNTS[ix].label()),
            )
            .child(
                input(look)
                    .id(("goal amount", ix))
                    .when(why.is_some(), |frame| frame.border_color(look.danger))
                    .on_click(move |_, window, cx| window.focus(&handle, cx))
                    .child(div().flex_1().min_w_0().child(field)),
            )
            .children(why.map(|(_, why)| {
                div()
                    .id(("goal refused", ix))
                    .role(Role::Alert)
                    .named(why.clone())
                    .text_size(look.size(12.))
                    .text_color(look.danger)
                    .child(why.clone())
            }))
    }

    /// What shows that the goal is reached: the agent's word, or checks that pass.
    fn goal_ends(&self, aiming: &Aiming, look: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let part = |id: gpui::ElementId, label: &str, on: bool, look: &Theme| {
            let (hover, focus) = (look.hover, look.accent_ink);
            div()
                .id(id)
                .role(Role::CheckBox)
                .named(label.to_owned())
                .aria_toggled(on.into())
                .tab_index(0)
                .h(look.space(30.))
                .px(px(11.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(look.round(8.))
                .border_1()
                .cursor_pointer()
                .text_size(look.size(13.))
                .map(|part| {
                    if on {
                        part.bg(look.pressed)
                            .border_color(look.silver)
                            .child(crate::icons::icon_at("check", px(13.), look.text))
                    } else {
                        part.border_color(look.line_strong)
                            .text_color(look.text_2)
                            .hover(move |style| style.bg(hover))
                    }
                })
                .focus_visible(move |style| style.border_color(focus))
                .child(label.to_owned())
        };
        let proofs = self.settings.read(cx).known().proofs();
        let waiting = proofs.iter().any(|proof| proof.waits);
        let ready = proofs.into_iter().filter(|proof| !proof.waits).enumerate();
        let full = aiming.checks.len() >= MAX_CHECKS;
        let ready = ready.map(|(ix, proof)| {
            let on = aiming.checks.contains(&proof.runner);
            part(("goal end", ix).into(), &proof.name, on, look)
                .when(full && !on, |part| part.opacity(0.45).cursor_default())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let Some(aiming) = &mut this.aiming else {
                        return;
                    };
                    if let Some(at) = aiming.checks.iter().position(|one| *one == proof.runner) {
                        aiming.checks.remove(at);
                    } else if aiming.checks.len() < MAX_CHECKS {
                        aiming.checks.push(proof.runner.clone());
                    }
                    cx.notify();
                }))
        });
        let ready: Vec<_> = ready.collect();
        div()
            .flex()
            .flex_wrap()
            .gap(px(7.))
            .child(
                part(
                    "goal agent".into(),
                    tr!("The agent says so"),
                    aiming.checks.is_empty(),
                    look,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(aiming) = &mut this.aiming {
                        aiming.checks.clear();
                    }
                    cx.notify();
                })),
            )
            .children(ready)
            .when(waiting, |row| {
                // Checks the project brings run only after somebody looked at them.
                row.child(
                    quiet("goal review", tr!("Review checks"), cx).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.show_settings(Some(Place::Checks), window, cx);
                        },
                    )),
                )
            })
    }

    /// Gives the open chat of the sample a goal with some work behind it.
    #[cfg(any(test, feature = "pictures"))]
    pub fn give_goal(
        &mut self,
        aim: &Aim,
        minutes: u64,
        change: impl FnOnce(&mut argentum_view::domain::Goal),
        cx: &mut Context<Self>,
    ) {
        let (Link::Stage(stage), Some(chat)) = (&mut self.link, self.desk.open()) else {
            return;
        };
        change(stage.give_goal(chat, aim, minutes));
        self.pass(
            Order::App(AppCommand::SelectSession { session_id: chat }),
            cx,
        );
        self.settle(cx);
        cx.notify();
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn unfold_goal(&mut self, cx: &mut Context<Self>) {
        self.goal_open = true;
        cx.notify();
    }

    /// Goes to a limit in the dialog.
    #[cfg(test)]
    pub fn go_to_limit(&self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let aiming = self.aiming.as_ref().expect("an open dialog");
        window.focus(&aiming.amounts[ix].focus_handle(cx), cx);
    }

    #[cfg(feature = "pictures")]
    pub fn set_goal_for_picture(&mut self, aim: Aim, cx: &mut Context<Self>) {
        self.desk.set_goal(aim);
        self.settle(cx);
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn aim_for_picture(
        &mut self,
        text: &str,
        checks: Vec<VerificationRunnerId>,
        more: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.write_goal(window, cx);
        let Some(aiming) = &mut self.aiming else {
            return;
        };
        aiming.checks = checks;
        aiming.more = more;
        let fields = (aiming.text.clone(), aiming.amounts[0].clone());
        fields.0.update(cx, |field, cx| field.put(text, window, cx));
        fields
            .1
            .update(cx, |field, cx| field.put("60 min", window, cx));
    }
}
