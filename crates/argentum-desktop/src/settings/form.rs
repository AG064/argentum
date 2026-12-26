// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is added to a list by filling something in. A key is typed hidden and goes
//! nowhere but into the order that stores it.

use argentum_view::{
    desk::Order,
    domain::{AppCommand, usage_settings::validate_source_url},
    jobs::{Job, Pairing, Secret, SignIn, Start},
    known::{own_server, room},
    settings::Unit,
};
use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, ParentElement, SharedString, Styled,
    Subscription, Window, div, prelude::*, px,
};

use super::{Settings, SettingsEvent, rows::notice};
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
    Source,
    Pair,
}

/// One thing to fill in: its name, an example, and whether it is typed hidden.
struct Blank(&'static str, &'static str, bool);

impl Form {
    fn blanks(&self) -> &'static [Blank] {
        match self {
            Self::Provider(_) => &[Blank("API key", "Paste the key", true)],
            Self::Server => &[
                Blank("Address", "http://127.0.0.1:8000/v1", false),
                Blank("Model", "qwen3-coder-30b", false),
                Blank("Context size", "32,768 tokens", false),
            ],
            Self::Memory => &[Blank("Memory", "Use tabs in this project", false)],
            Self::Correction => &[
                Blank(
                    "What should it have done?",
                    "Run only the changed tests",
                    false,
                ),
                Blank("The right command", "cargo test -p store", false),
            ],
            Self::Source => &[
                Blank("Address", "https://limits.example.com/you", false),
                Blank("Key, if it needs one", "Paste the key", true),
            ],
            Self::Pair => &[Blank("Address of the other device", "192.168.1.20", false)],
        }
    }

    fn act(&self) -> &'static str {
        match self {
            Self::Pair => "Connect",
            _ => "Add",
        }
    }

    pub fn sends(&self, order: &AppCommand) -> bool {
        matches!(
            (self, order),
            (Self::Memory, AppCommand::AddMemoryNote { .. })
                | (Self::Correction, AppCommand::AddCorrection { .. })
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
            _watch: watch,
        });
        cx.notify();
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
                needed(0, "Paste a key first")?;
                vec![Order::Job(Job::AddProvider {
                    preset: preset.to_string(),
                    key: secret(0),
                })]
            }
            Form::Server => {
                let address = needed(0, "Type an address first")?;
                let model = needed(1, "Type the model's name first")?;
                let size = needed(2, "How much can the model hold?")?;
                let size = tokens(&size).ok_or((2, "From 1,024 to 100 million tokens"))?;
                let taken = |id: &str| self.known.profile(id).is_some();
                let profile = own_server(&address, &model, taken, !self.has_usable())
                    .ok_or((0, "Starts with http:// or https://"))?;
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
                text: needed(0, "Type something first")?,
            })],
            Form::Correction => vec![Order::App(AppCommand::AddCorrection {
                correction: needed(0, "Type something first")?,
                expected: vec![needed(1, "Type the command first")?],
            })],
            Form::Source => {
                let address = needed(0, "Type an address first")?;
                validate_source_url(&address).map_err(|_| (0, "Starts with https://"))?;
                vec![Order::Job(Job::AddSource {
                    address,
                    key: secret(1),
                })]
            }
            Form::Pair => vec![Order::Job(Job::FindDevice {
                address: needed(0, "Type an address first")?,
            })],
        })
    }

    /// Whether a model can answer already, so that a new provider does not take over.
    pub fn has_usable(&self) -> bool {
        self.known.selected().is_some_and(|profile| {
            if self.known.wants_key(&profile.id) {
                self.known.has_key(&profile.id)
            } else {
                self.known.tested.get(&profile.id).is_none_or(|t| t.works)
                    && (profile.id != argentum_view::domain::DEFAULT_PROVIDER_ID
                        || self.known.engine.running.is_some())
            }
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
            let refused = open.refused.as_ref().filter(|(at, _)| *at == ix);
            let line = row(
                name(*label, None, cx),
                input(&look).w(px(320.)).max_w_full().child(field.clone()),
                cx,
            );
            let line = div().child(line);
            rows.push(
                line.children(refused.map(|(_, why)| notice(why.clone(), cx)))
                    .into_any_element(),
            );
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
                .child(self.quiet("leave-form", "Cancel", cx, |this, window, cx| {
                    this.close_form(cx);
                    window.focus(&this.focus, cx);
                }))
                .child(act)
                .into_any_element(),
        );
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
