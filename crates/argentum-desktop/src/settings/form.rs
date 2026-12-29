// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is added to a list by filling something in. A key is typed hidden and goes
//! nowhere but into the order that stores it.

use argentum_view::say;
use argentum_view::{
    desk::Order,
    domain::{
        AppCommand,
        hooks::{AgentHook, HookPoint},
        usage_settings::validate_source_url,
    },
    hooks::{TOOLS, time_limit, tool, when},
    jobs::{Job, Pairing, Secret, SignIn, Start},
    known::{own_server, room},
    settings::Unit,
};
use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, ParentElement, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};

use super::{
    Key, Settings, SettingsEvent,
    rows::{Choice, notice},
};
use crate::{
    field::{Field, FieldEvent},
    kit::{input, main_button, name, row},
    theme::theme,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// The key of a provider that is being added, by its preset.
    Provider(SharedString),
    Server,
    Memory,
    Correction,
    /// A command that runs around the agent's work.
    Hook,
    Source,
    Pair,
}

/// One thing to fill in: its name, an example, and whether it is typed hidden.
struct Blank(&'static str, &'static str, bool);

impl Form {
    fn blanks(&self) -> &'static [Blank] {
        match self {
            Self::Provider(_) => &[Blank(said!("API key"), said!("Paste the key"), true)],
            Self::Server => &[
                Blank(said!("Address"), "http://127.0.0.1:8000/v1", false),
                Blank(said!("Model"), "qwen3-coder-30b", false),
                Blank(said!("Context size"), said!("32,768 tokens"), false),
            ],
            Self::Memory => &[Blank(
                said!("Memory"),
                said!("Use tabs in this project"),
                false,
            )],
            Self::Correction => &[
                Blank(
                    said!("What should it have done?"),
                    said!("Run only the changed tests"),
                    false,
                ),
                Blank(said!("The right command"), "cargo test -p store", false),
            ],
            Self::Hook => &[
                Blank(said!("Command"), "cargo fmt", false),
                Blank(said!("Time limit"), said!("30 seconds"), false),
            ],
            Self::Source => &[
                Blank(said!("Address"), "https://limits.example.com/you", false),
                Blank(said!("Key, if it needs one"), said!("Paste the key"), true),
            ],
            Self::Pair => &[Blank(
                said!("Address of the other device"),
                "192.168.1.20",
                false,
            )],
        }
    }

    fn act(&self) -> &'static str {
        match self {
            Self::Pair => tr!("Connect"),
            _ => tr!("Add"),
        }
    }

    pub fn sends(&self, order: &AppCommand) -> bool {
        matches!(
            (self, order),
            (Self::Memory, AppCommand::AddMemoryNote { .. })
                | (Self::Correction, AppCommand::AddCorrection { .. })
                | (Self::Hook, AppCommand::AddAgentHook { .. })
                | (Self::Server, AppCommand::SaveProviderProfile { .. })
                | (Self::Server, AppCommand::SaveProviderBudget { .. })
        )
    }

    pub fn sends_job(&self, job: &Job) -> bool {
        matches!(
            (self, job),
            (Self::Provider(_), Job::AddProvider { .. })
                | (Self::Source, Job::AddSource { .. })
                | (Self::Pair, Job::FindDevice { .. })
        )
    }
}

/// A form that is open.
pub struct Filling {
    pub form: Form,
    fields: Vec<Entity<Field>>,
    /// Which field was not taken, and why.
    pub refused: Option<(usize, SharedString)>,
    /// When a command runs, and for which tool. Without one it is for every tool.
    pub hook: (HookPoint, Option<SharedString>),
    _watch: Vec<Subscription>,
}

impl Settings {
    pub fn open_form(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        self.close_open(window, cx);
        self.typing = None;
        self.sent = None;
        self.failed = None;
        let fields: Vec<Entity<Field>> = form
            .blanks()
            .iter()
            .map(|Blank(label, example, secret)| {
                cx.new(|cx| {
                    let field = Field::new(*label, *example, 1, cx);
                    if *secret { field.secret() } else { field }
                })
            })
            .collect();
        let watch = fields
            .iter()
            .map(|field| {
                cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                    FieldEvent::Submitted => this.send_form(window, cx),
                    FieldEvent::Changed => {
                        if let Some(form) = &mut this.form {
                            form.refused = None;
                        }
                        cx.notify();
                    }
                })
            })
            .collect();
        if let Some(first) = fields.first() {
            window.focus(&first.focus_handle(cx), cx);
        }
        self.form = Some(Filling {
            form,
            fields,
            refused: None,
            hook: (HookPoint::AfterTool, None),
            _watch: watch,
        });
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn add_hook_for_picture(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_form(Form::Hook, window, cx);
        if let Some(open) = &self.form {
            let field = open.fields[0].clone();
            field.update(cx, |field, cx| field.write(text, window, cx));
        }
    }

    pub fn is_filling(&self, form: &Form) -> bool {
        self.form.as_ref().is_some_and(|open| open.form == *form)
    }

    /// Leaves whatever waits for an answer on this page. Says whether there was one.
    pub fn close_form(&mut self, cx: &mut Context<Self>) -> bool {
        let known = &mut self.known;
        let mut leave = Vec::new();
        if self.form.take().is_none() {
            if known.pairing != Pairing::Idle {
                known.pairing = Pairing::Idle;
                leave.push(Order::Job(Job::LeavePairing));
            } else if matches!(known.start, Start::Checking(_) | Start::Asks { .. }) {
                known.start = Start::Idle;
                leave.push(Order::Job(Job::LeaveModel));
            } else if known.sign_in == SignIn::Waiting {
                known.sign_in = SignIn::Idle;
                leave.push(Order::Job(Job::LeaveSignIn));
            } else {
                return false;
            }
            cx.emit(SettingsEvent::Order(leave));
        }
        self.sent = None;
        cx.notify();
        true
    }

    fn send_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.form else { return };
        let texts: Vec<String> = open
            .fields
            .iter()
            .map(|field| field.read(cx).text().trim().to_owned())
            .collect();
        match self.orders_of(&open.form.clone(), &texts) {
            Err((at, why)) => {
                if let Some(open) = &mut self.form {
                    if let Some(field) = open.fields.get(at) {
                        window.focus(&field.focus_handle(cx), cx);
                    }
                    open.refused = Some((at, why.into()));
                }
            }
            Ok(orders) => {
                self.sent = self.form.take();
                window.focus(&self.focus, cx);
                cx.emit(SettingsEvent::Order(orders));
            }
        }
        cx.notify();
    }

    /// What a filled in form asks for, or which field does not fit.
    fn orders_of(
        &self,
        form: &Form,
        texts: &[String],
    ) -> Result<Vec<Order>, (usize, &'static str)> {
        let needed = |ix: usize, why| match texts.get(ix) {
            Some(text) if !text.is_empty() => Ok(text.clone()),
            _ => Err((ix, why)),
        };
        let secret = |ix: usize| {
            let text = texts.get(ix).filter(|text| !text.is_empty());
            text.map(|text| Secret::new(text.clone()))
        };
        Ok(match form {
            Form::Provider(preset) => {
                needed(0, tr!("Paste a key first"))?;
                vec![Order::Job(Job::AddProvider {
                    preset: preset.to_string(),
                    key: secret(0),
                })]
            }
            Form::Server => {
                let address = needed(0, tr!("Type an address first"))?;
                let model = needed(1, tr!("Type the model's name first"))?;
                let size = needed(2, tr!("How much can the model hold?"))?;
                let size = tokens(&size).ok_or((2, tr!("From 1,024 to 100 million tokens")))?;
                let taken = |id: &str| self.known.profile(id).is_some();
                let profile = own_server(&address, &model, taken, !self.known.can_answer())
                    .ok_or((0, tr!("Starts with http:// or https://")))?;
                let profile_id = profile.id.clone();
                vec![
                    Order::App(AppCommand::SaveProviderProfile { profile }),
                    Order::App(AppCommand::SaveProviderBudget {
                        profile_id,
                        limits: room(size),
                    }),
                ]
            }
            Form::Memory => vec![Order::App(AppCommand::AddMemoryNote {
                text: needed(0, tr!("Type something first"))?,
            })],
            Form::Correction => vec![Order::App(AppCommand::AddCorrection {
                correction: needed(0, tr!("Type something first"))?,
                expected: vec![needed(1, tr!("Type the command first"))?],
            })],
            Form::Hook => {
                let line = needed(0, tr!("Type a command first"))?;
                let time = time_limit(texts.get(1).map_or("", String::as_str))
                    .ok_or((1, tr!("From 1 second to 5 minutes")))?;
                let open = self.form.as_ref();
                let (point, tool) =
                    open.map_or((HookPoint::AfterTool, None), |open| open.hook.clone());
                let taken = |id: &str| self.known.hooks.iter().any(|hook| hook.id == id);
                let hook = AgentHook::typed(&line, point, tool.as_deref(), time, taken)
                    .map_err(|_| (0, tr!("This is too long, or there are too many already")))?;
                vec![Order::App(AppCommand::AddAgentHook { hook })]
            }
            Form::Source => {
                let address = needed(0, tr!("Type an address first"))?;
                validate_source_url(&address).map_err(|_| (0, tr!("Starts with https://")))?;
                vec![Order::Job(Job::AddSource {
                    address,
                    key: secret(1),
                })]
            }
            Form::Pair => vec![Order::Job(Job::FindDevice {
                address: needed(0, tr!("Type an address first"))?,
            })],
        })
    }

    pub fn filled(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(open) = &self.form else {
            return Vec::new();
        };
        let look = theme(cx).clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (ix, (field, Blank(label, ..))) in
            open.fields.iter().zip(open.form.blanks()).enumerate()
        {
            let label = say::look(label);
            let refused = open.refused.as_ref().filter(|(at, _)| *at == ix);
            // Said here, since nobody is asked when it runs.
            let note =
                (open.form == Form::Hook && ix == 0).then(|| tr!("Runs without asking").into());
            let line = row(
                name(label, note, cx),
                input(&look).w(px(320.)).max_w_full().child(field.clone()),
                cx,
            );
            let line = div().child(line);
            rows.push(
                line.children(refused.map(|(_, why)| notice(why.clone(), cx)))
                    .into_any_element(),
            );
            if open.form == Form::Hook && ix == 0 {
                rows.extend(self.hook_choices(open.hook.clone(), cx));
            }
        }
        let act = main_button("send-form", open.form.act(), cx)
            .on_click(cx.listener(|this, _, window, cx| this.send_form(window, cx)));
        rows.push(
            div()
                .px(px(16.))
                .py(look.space(9.))
                .flex()
                .justify_end()
                .items_center()
                .gap(px(8.))
                .child(
                    self.quiet("leave-form", tr!("Cancel"), cx, |this, window, cx| {
                        this.close_form(cx);
                        window.focus(&this.focus, cx);
                    }),
                )
                .child(act)
                .into_any_element(),
        );
        rows
    }

    /// When a command runs, and for which tool where there is one.
    fn hook_choices(
        &self,
        (point, chosen): (HookPoint, Option<SharedString>),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let labeled = |value: &str, label: &str| Choice {
            label: label.to_owned().into(),
            ..Choice::new(value, "")
        };
        let points = HookPoint::ALL.map(|point| labeled(point.as_str(), when(point)));
        let points = self.pick(
            Key::HookPoint,
            tr!("When it runs"),
            when(point),
            (false, point.as_str().into()),
            Vec::from(points),
            cx,
            |this, point, cx| {
                if let (Some(open), Some(point)) = (&mut this.form, HookPoint::parse(&point)) {
                    open.hook.0 = point;
                }
                cx.notify();
            },
        );
        let mut rows = vec![row(name(tr!("When"), None, cx), points, cx).into_any_element()];
        if point.is_tool_point() {
            let chosen = chosen.unwrap_or_default();
            let every = tr!("Every tool");
            let mut list = vec![labeled("", every)];
            list.extend(TOOLS.map(|(id, label)| labeled(id, label)));
            let shown = match chosen.as_ref() {
                "" => every.into(),
                id => SharedString::from(tool(id).to_owned()),
            };
            let tools = self.pick(
                Key::HookTool,
                tr!("For which tool"),
                shown,
                (false, chosen),
                list,
                cx,
                |this, tool, cx| {
                    if let Some(open) = &mut this.form {
                        open.hook.1 = (!tool.is_empty()).then(|| tool.into());
                    }
                    cx.notify();
                },
            );
            rows.push(row(name(tr!("For"), None, cx), tools, cx).into_any_element());
        }
        rows
    }

    /// A row that opens a form, or the form itself while it is open.
    pub fn adding(
        &self,
        form: Form,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.is_filling(&form) {
            return self.filled(cx);
        }
        let look = theme(cx);
        vec![
            self.pressable(label.into(), cx, move |this, window, cx| {
                this.open_form(form.clone(), window, cx);
            })
            .text_color(look.text_2)
            .child(crate::icons::icon("plus", look.text_2))
            .child(label)
            .into_any_element(),
        ]
    }
}

/// A number of tokens as it is typed, for example "32k" or "32,768 tokens".
pub fn tokens(typed: &str) -> Option<u64> {
    let amount = Unit::Tokens.read(typed.trim_end_matches("tokens").trim())?;
    u64::try_from(amount)
        .ok()
        .filter(|amount| (1024..=100_000_000).contains(amount))
}

pub fn shown_tokens(amount: u64) -> SharedString {
    Unit::Tokens
        .show(i64::try_from(amount).unwrap_or(i64::MAX))
        .into()
}
