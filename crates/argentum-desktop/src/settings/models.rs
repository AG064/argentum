// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Models: which one does what, providers, and models on this computer.

use argentum_view::say;
use argentum_view::{
    domain::{AppCommand, DEFAULT_PROVIDER_ID, ProviderPresetSummary, ProviderProfile},
    forms::{Form, shown_tokens},
    jobs::{Job, LocalModel, SignIn, Speed, Start},
    known::set_compact_point,
    market::{ENGINE, Kind as MarketKind, size},
    settings::{Place, Unit},
    takes::Takes,
};
use gpui::{
    AnyElement, Context, IntoElement, Role, SharedString, Window, div, prelude::*, px, relative,
};

use super::{
    Asked, Key, Settings, SettingsEvent,
    allow::Question,
    rows::{Choice, Stands},
};
use crate::{
    icons::{icon, icon_at, provider_icon},
    kit::{Named, bar, button_for, describes, icon_button, input, live_dot, name, row, takes},
    market::At,
    theme::theme,
};

/// It is signed in to with the browser and has no key.
pub const PLAN: &str = "chatgpt";
/// This one is any server, so it has a form of its own.
const ANY_SERVER: &str = "openai-compatible";
/// A longer list of models starts folded.
const MODELS: usize = 24;

/// The name of a model file, without the kind of file it is.
pub fn file_name(name: &str) -> SharedString {
    name.trim_end_matches(".gguf").to_owned().into()
}

impl Settings {
    pub(super) fn models(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut providers: Vec<AnyElement> = self
            .hosted()
            .map(|profile| self.provider_row(profile, cx))
            .collect();
        providers.push(self.this_computer(cx));
        providers.push(self.go(
            Some("plus"),
            tr!("Add a provider"),
            None,
            Place::AddProvider,
            cx,
        ));
        let mut sections = Vec::new();
        sections.extend(self.group(Place::Models, said!("For each task"), Vec::new(), cx));
        sections.push(self.section(tr!("Providers"), providers, cx));
        let points = self.compact_points(cx);
        sections.extend(self.group(Place::Models, said!("Chats"), points, cx));
        sections
    }

    /// The models whose chats are summarized at a percentage of their own, and a way to
    /// give one to another.
    fn compact_points(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (model, short, percent) in self.known.compact_points() {
            let label = SharedString::from(tr!("With {model} at", model = short));
            let key = Key::CompactAt(model.clone().into());
            let shown = Unit::Percent.show(i64::from(percent));
            let value = self.text_value(
                key.clone(),
                &label,
                shown.into(),
                false,
                Stands::Number(px(72.)),
                cx,
            );
            let remove = tr!("Remove {label}", label = short);
            let id = format!("no compact {model}");
            let bin = self.bin(id, remove, cx, move |this, _, cx| {
                if let Some(command) = set_compact_point(&model, None) {
                    this.command(command, cx);
                }
            });
            let control = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(value)
                .child(bin);
            rows.push(self.with_refusal(&key, row(name(label, None, cx), control, cx), cx));
        }
        let others = self.known.without_compact_point();
        let others = others.map(|one| Choice::model(one, &self.book));
        let others: Vec<Choice> = others.collect();
        if !others.is_empty() {
            let label = tr!("Own value for a model");
            let choose = self.pick(
                Key::CompactWith,
                label,
                tr!("Choose a model"),
                (false, "".into()),
                others,
                cx,
                |this, model, cx| {
                    if let Some(command) = this.known.start_compact_point(&model) {
                        this.command(command, cx);
                    }
                },
            );
            rows.push(row(name(label, None, cx), choose, cx).into_any_element());
        }
        rows
    }

    /// Every provider but this computer, which has a page of its own.
    fn hosted(&self) -> impl Iterator<Item = &ProviderProfile> {
        let profiles = self.known.profiles.iter();
        profiles.filter(|profile| profile.id != DEFAULT_PROVIDER_ID)
    }

    /// What is missing before this provider can answer.
    fn lacks(&self, provider: &str) -> Option<&'static str> {
        if provider == PLAN {
            (!self.known.has_key(provider)).then_some(tr!("Signed out"))
        } else {
            (self.known.wants_key(provider) && !self.known.has_key(provider))
                .then_some(tr!("No key"))
        }
    }

    pub(super) fn provider_row(
        &self,
        profile: &ProviderProfile,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let known = self.known.providers.iter().find(|one| one.id == profile.id);
        let models = known.map_or(0, |one| one.models.len());
        let state: Option<SharedString> = match (self.lacks(&profile.id), models) {
            (Some(lacks), _) => Some(lacks.into()),
            (None, 0) => None,
            (None, many) => Some(count!(many, "{n} model", "{n} models").into()),
        };
        let id = SharedString::from(profile.id.clone());
        self.opens(
            Some(provider_icon(&profile.endpoint, profile.kind)),
            say::provider(profile).into(),
            state,
            cx,
            move |this, window, cx| this.show_provider(id.clone(), window, cx),
        )
    }

    pub fn show_provider(
        &mut self,
        id: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.provider = id.into();
        self.show(Place::Provider, window, cx);
        let provider_id = self.provider.to_string();
        self.command(AppCommand::ListProviderModels { provider_id }, cx);
    }

    /// A value that is typed hidden, or a way to type it.
    fn hidden(
        &self,
        key: Key,
        there: bool,
        gone: &'static str,
        cx: &mut Context<Self>,
        remove: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let look = theme(cx).clone();
        if let Some(field) = self.is_typing(&key) {
            return input(&look)
                .w(px(280.))
                .border_color(look.silver)
                .child(field.clone())
                .into_any_element();
        }
        let label = if there { tr!("Replace") } else { tr!("Add") };
        let id = format!("{key:?}");
        div()
            .flex()
            .gap(px(6.))
            .child(self.press(id.clone(), label, cx, move |this, window, cx| {
                this.begin(key.clone(), window, cx)
            }))
            .when(there, |row| {
                row.child(self.bin(format!("no {id}"), gone, cx, move |this, _, cx| {
                    remove(this, cx)
                }))
            })
            .into_any_element()
    }

    fn account_row(&self, provider: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let there = self.known.has_key(provider);
        if provider.as_ref() == PLAN {
            let detail = if there {
                tr!("Signed in")
            } else {
                tr!("Signed out")
            };
            let control = self.sign_in(provider, there, cx);
            return row(name(tr!("Account"), Some(detail.into()), cx), control, cx)
                .into_any_element();
        }
        let key = Key::Secret(provider.clone());
        let detail = if there { tr!("Saved") } else { tr!("Missing") };
        let id = provider.to_string();
        let control = self.hidden(
            key.clone(),
            there,
            tr!("Remove the key"),
            cx,
            move |this, cx| {
                let provider = id.clone();
                this.job(Job::RemoveKey { provider }, cx);
            },
        );
        self.with_refusal(
            &key,
            row(name(tr!("API key"), Some(detail.into()), cx), control, cx),
            cx,
        )
    }

    pub(super) fn sign_in(
        &self,
        provider: &str,
        there: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let provider = provider.to_owned();
        match &self.known.sign_in {
            SignIn::Waiting => div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(look.size(12.5))
                .text_color(look.text_3)
                .child(tr!("Waiting for the browser"))
                .child(
                    self.quiet("leave-sign-in", tr!("Cancel"), cx, |this, _, cx| {
                        this.close_form(cx);
                    }),
                )
                .into_any_element(),
            _ if there => self.press("sign-out", tr!("Sign out"), cx, move |this, _, cx| {
                let provider = provider.clone();
                this.job(Job::SignOut { provider }, cx);
            }),
            _ => self.press("sign-in", tr!("Sign in"), cx, move |this, _, cx| {
                let provider = provider.clone();
                this.job(Job::SignIn { provider }, cx);
            }),
        }
    }

    pub(super) fn provider(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let id = self.provider.clone();
        let Some(profile) = self.known.profile(&id).cloned() else {
            return vec![self.nothing(tr!("Removed"), cx)];
        };
        let mut sections = Vec::new();
        if self.asked == Some(Asked::RemoveProvider(id.clone())) {
            let provider = id.to_string();
            sections.push(self.asks(
                Question {
                    title: tr!("Remove {label}?", label = say::provider(&profile)).into(),
                    command: None,
                    facts: Vec::new(),
                    text: if self.known.wants_key(&id) {
                        tr!("Its key is removed too. Chats stay.").into()
                    } else {
                        tr!("Chats stay.").into()
                    },
                    yes: tr!("Remove"),
                },
                cx,
                move |this, cx| {
                    this.asked = None;
                    this.place = Place::Models;
                    let provider = provider.clone();
                    this.job(Job::RemoveProvider { provider }, cx);
                    cx.notify();
                },
            ));
        }
        let known = self.known.providers.iter().find(|one| one.id == *id);
        let mut rows = Vec::new();
        if id.as_ref() == PLAN || self.known.wants_key(&id) {
            rows.push(self.account_row(&id, cx));
        }
        rows.push(self.fact(tr!("Address"), profile.endpoint.clone(), cx));
        rows.push(self.connection(&id, cx));
        rows.extend(self.account_left(&id, cx));
        // The provider does not say how much a model of an own server can hold.
        let own = profile.id == ANY_SERVER || profile.id.starts_with("server-");
        if own {
            let key = Key::Room(id.clone());
            let room = self.known.budgets.get(id.as_ref());
            let shown = room.map(|room| shown_tokens(room.usable_context_tokens).into());
            let value = self.text_value(
                key.clone(),
                tr!("Context size"),
                shown.clone().unwrap_or_else(|| tr!("Not set").into()),
                shown.is_none(),
                Stands::Number(px(130.)),
                cx,
            );
            rows.push(self.with_refusal(
                &key,
                row(name(tr!("Context size"), None, cx), value, cx),
                cx,
            ));
        }
        sections.push(self.section("", rows, cx));
        if let Some(known) = known {
            sections.extend(self.models_of(known, cx));
        }
        sections.push(self.month_of(&id, cx));
        let gone = id.clone();
        sections.push(
            div()
                .pt(look.space(22.))
                .flex()
                .justify_end()
                .child(self.quiet(
                    "remove provider",
                    tr!("Remove {label}", label = say::provider(&profile)),
                    cx,
                    move |this, _, cx| {
                        this.asked = Some(Asked::RemoveProvider(gone.clone()));
                        this.scroll.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    },
                ))
                .into_any_element(),
        );
        sections
    }

    /// What is left on the account, where the provider says it.
    fn account_left(&self, id: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.known.says_left(id) {
            return Vec::new();
        }
        let left = self.known.left(id, super::usage::now());
        let trouble = self.known.reports.get(id).map(|(_, trouble)| trouble);
        let trouble = trouble.filter(|trouble| !trouble.is_empty());
        let Some(left) = left else {
            // Nothing to say is no trouble. A reading that failed is one.
            let trouble = trouble.map(|trouble| {
                let why = argentum_view::desk::problem(trouble).text;
                row(name(tr!("Balance"), Some(why.into()), cx), div(), cx).into_any_element()
            });
            return trouble.into_iter().collect();
        };
        let mut rows = Vec::new();
        if let Some(balance) = left.balance {
            let more = balance.lines.iter().map(|line| say::of_account(line));
            let more = more.collect::<Vec<_>>().join(", ");
            let more = (balance.lines.len() > 1).then_some(more);
            rows.push(
                row(
                    name(tr!("Balance"), more.map(Into::into), cx),
                    div()
                        .text_size(theme(cx).size(13.))
                        .text_color(theme(cx).text_2)
                        .child(say::amount(&balance.remaining)),
                    cx,
                )
                .into_any_element(),
            );
        }
        for window in &left.windows {
            rows.push(self.window_row(say::allowance(window), window, cx));
        }
        rows
    }

    fn connection(&self, id: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let tested = self.known.tested.get(id.as_ref());
        let testing = self.testing.as_ref() == Some(id);
        let detail = tested
            .filter(|tested| !tested.works && !testing)
            .map(|tested| tested.detail.clone().into());
        let id = id.clone();
        row(
            name(tr!("Connection"), detail, cx),
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .when(testing, |state| {
                    state.child(live_dot("testing", cx)).child(tr!("Testing"))
                })
                .when(!testing && tested.is_some_and(|one| one.works), |state| {
                    state.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(icon("check", look.text_2))
                            .child(tr!("Works")),
                    )
                })
                .when(!testing, |state| {
                    state.child(self.press("test", tr!("Test"), cx, move |this, _, cx| {
                        this.testing = Some(id.clone());
                        let order = this.known.try_out(&id);
                        this.order(order, cx);
                        cx.notify();
                    }))
                }),
            cx,
        )
        .into_any_element()
    }

    fn models_of(
        &self,
        provider: &argentum_view::desk::Provider,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let look = theme(cx).clone();
        if provider.models.is_empty() {
            let trouble = provider.trouble.clone()?;
            return Some(self.section(tr!("Models"), vec![self.fact(trouble, "", cx)], cx));
        }
        let wanted = self.narrow.read(cx).text().trim().to_lowercase();
        let long = provider.models.len() > MODELS;
        let found: Vec<_> = provider
            .models
            .iter()
            .filter(|model| {
                !long
                    || model.name.to_lowercase().contains(&wanted)
                    || model.id.to_lowercase().contains(&wanted)
            })
            .collect();
        let mark = SharedString::from("all models");
        let all = !long || self.unfolded.contains(&mark);
        let mut rows: Vec<AnyElement> = Vec::new();
        if long {
            rows.push(
                div()
                    .p(px(8.))
                    .child(
                        input(&look)
                            .child(icon_at("search", px(14.), look.text_3))
                            .child(div().flex_1().min_w_0().child(self.narrow.clone())),
                    )
                    .into_any_element(),
            );
        }
        let count = found.len();
        let places = provider.models.iter();
        let places =
            places.map(|one| Takes::by(&self.book, &one.id, one.inputs.as_deref()).places());
        let places = places.max().unwrap_or_default();
        for model in found.into_iter().take(if all { 400 } else { MODELS }) {
            let mut facts: Vec<String> = Vec::new();
            if model.free {
                facts.push(tr!("Free").to_owned());
            }
            if let Some(window) = model.window {
                facts.push(tr!("{amount} tokens", amount = shown_tokens(window)));
            }
            let facts = SharedString::from(facts.join(", "));
            let id = SharedString::from(format!("takes {}", model.id));
            let end = div()
                .id(SharedString::from(format!("fact {}", model.id)))
                .role(Role::Label)
                .aria_value(facts.clone())
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .child(takes(
                    id,
                    Takes::by(&self.book, &model.id, model.inputs.as_deref()),
                    places,
                    cx,
                ))
                .child(facts);
            rows.push(row(name(model.name.clone(), None, cx), end, cx).into_any_element());
        }
        if !all && count > MODELS {
            rows.push(
                self.pressable(tr!("Show all").into(), cx, move |this, _, cx| {
                    this.fold(mark.clone(), cx)
                })
                .text_color(look.text_2)
                .child(tr!("Show all {count}", count))
                .into_any_element(),
            );
        }
        if count == 0 {
            rows.push(self.fact(tr!("Nothing found"), "", cx));
        }
        Some(self.section(tr!("Models"), rows, cx))
    }

    fn month_of(&self, id: &SharedString, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let usage = self.known.rows.iter().find(|row| row.profile_id == **id);
        let used = usage.map_or(0, |row| row.month_tokens);
        let limit = usage.and_then(|row| row.monthly_limit);
        let part = limit.map(|limit| used as f32 / limit.max(1) as f32);
        let month = div()
            .child(row(
                name(
                    tr!("Tokens used"),
                    part.map(|part| {
                        tr!("{percent}% of the limit", percent = (part * 100.).round()).into()
                    }),
                    cx,
                ),
                div()
                    .text_size(look.size(13.))
                    .text_color(look.text_2)
                    .child(Unit::Tokens.show(i64::try_from(used).unwrap_or(i64::MAX))),
                cx,
            ))
            .children(part.map(|part| {
                div().px(px(16.)).pb(look.space(16.)).child(bar(
                    part.min(1.),
                    if part >= 0.9 {
                        look.danger
                    } else {
                        look.silver
                    },
                    look.line_strong,
                ))
            }));
        let key = Key::MonthLimit(id.clone());
        let shown = limit.map_or_else(
            || tr!("No limit").into(),
            |limit| shown_tokens(limit).into(),
        );
        let limit_row = row(
            name(tr!("Stop at"), None, cx),
            self.text_value(
                key.clone(),
                tr!("Monthly limit"),
                shown,
                limit.is_none(),
                Stands::Number(px(130.)),
                cx,
            ),
            cx,
        );
        self.section_with(
            tr!("This month"),
            Some(self.only_here(cx)),
            vec![
                month.into_any_element(),
                self.with_refusal(&key, limit_row, cx),
            ],
            cx,
        )
    }

    // Adding one

    pub(super) fn add_provider(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let wanted = self.narrow.read(cx).text().trim().to_lowercase();
        let mut sections = vec![
            div()
                .pt(look.space(18.))
                .child(
                    input(&look)
                        .child(icon_at("search", px(15.), look.text_3))
                        .child(div().flex_1().min_w_0().child(self.narrow.clone())),
                )
                .into_any_element(),
        ];
        let fits = |preset: &&ProviderPresetSummary| {
            preset.supported
                && preset.id != ANY_SERVER
                && preset.id != DEFAULT_PROVIDER_ID
                && (preset.label.to_lowercase().contains(&wanted) || preset.id.contains(&wanted))
        };
        let presets: Vec<ProviderPresetSummary> =
            self.known.presets.iter().filter(fits).cloned().collect();
        type Belongs = fn(&ProviderPresetSummary) -> bool;
        let groups: [(&'static str, Belongs); 3] = [
            (tr!("Tested with Argentum"), |one| one.tested && !one.local),
            (tr!("More"), |one| !one.tested && !one.local),
            (tr!("On this computer or your network"), |one| one.local),
        ];
        for (title, belongs) in groups {
            let mut rows: Vec<AnyElement> = Vec::new();
            for preset in presets.iter().filter(|one| belongs(one)) {
                rows.extend(self.preset_row(preset, cx));
            }
            if title.starts_with("On this")
                && tr!("Your own server").to_lowercase().contains(&wanted)
            {
                rows.extend(self.adding(Form::Server, tr!("Your own server"), cx));
            }
            if !rows.is_empty() {
                sections.push(self.section(title, rows, cx));
            }
        }
        if sections.len() == 1 {
            sections.push(self.nothing(tr!("Nothing found"), cx));
        }
        sections
    }

    pub(super) fn preset_row(
        &self,
        preset: &ProviderPresetSummary,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let id = SharedString::from(preset.id.clone());
        let form = Form::Provider(id.to_string());
        let endpoint = preset.endpoint.as_deref().unwrap_or_default();
        let mark = provider_icon(endpoint, preset.kind);
        if self.known.profile(&id).is_some() {
            let shown = id.clone();
            return vec![self.opens(
                Some(mark),
                preset.label.clone().into(),
                Some(tr!("Added").into()),
                cx,
                move |this, window, cx| this.show_provider(shown.clone(), window, cx),
            )];
        }
        let label = self.marked(mark, preset.label.clone(), None, cx);
        if preset.id == PLAN {
            let control = self.sign_in(PLAN, false, cx);
            return vec![row(label, control, cx).into_any_element()];
        }
        if self.is_filling(&form) {
            let mut rows = vec![
                row(
                    label,
                    div().when(!preset.docs_url.is_empty(), |end| {
                        let page = preset.docs_url.clone();
                        end.child(
                            self.quiet("get-key", tr!("Get a key"), cx, move |_, _, cx| {
                                cx.open_url(&page)
                            }),
                        )
                    }),
                    cx,
                )
                .into_any_element(),
            ];
            rows.extend(self.filled(cx));
            return rows;
        }
        let (local, preset_id) = (preset.local, preset.id.clone());
        let named = tr!("Add {label}", label = preset.label);
        let add = button_for(
            SharedString::from(format!("add {id}")),
            tr!("Add"),
            named,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if local {
                let preset = preset_id.clone();
                this.job(Job::AddProvider { preset, key: None }, cx);
            } else {
                this.open_form(form.clone(), window, cx);
            }
        }));
        vec![row(label, add, cx).into_any_element()]
    }

    // This computer

    /// Opens the local models, or the module that brings them.
    fn this_computer(&self, cx: &mut Context<Self>) -> AnyElement {
        let engine = &self.known.engine;
        if engine.version.is_some() {
            let running = engine.running.as_deref().map(file_name);
            return self.go(
                Some("cpu"),
                tr!("This computer"),
                running,
                Place::LocalModels,
                cx,
            );
        }
        self.opens(
            Some("cpu"),
            tr!("This computer").into(),
            Some(tr!("Not set up").into()),
            cx,
            |_, _, cx| cx.emit(SettingsEvent::Market(At::Item(ENGINE.into()))),
        )
    }

    pub(super) fn local_models(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections = Vec::new();
        if let Some(Asked::RemoveModel(model)) = &self.asked {
            let file = model.to_string();
            let engine = &self.known.engine;
            let bytes = engine.models.iter().find(|one| one.name == file);
            let bytes = size(bytes.map_or(0, LocalModel::size));
            sections.push(self.asks(
                Question {
                    title: tr!("Remove {file_name}?", file_name = file_name(model)).into(),
                    command: None,
                    facts: Vec::new(),
                    text: tr!("Frees {bytes}. Getting it back is a new download.", bytes).into(),
                    yes: tr!("Remove"),
                },
                cx,
                move |this, cx| {
                    this.asked = None;
                    let name = file.clone();
                    this.job(Job::DeleteModel { name }, cx);
                    cx.notify();
                },
            ));
        }
        sections.extend(self.start_asks(cx));
        sections.extend(self.speed_asks(cx));
        let mut models: Vec<AnyElement> = self
            .known
            .engine
            .models
            .iter()
            .map(|model| self.local_model(model, cx))
            .collect();
        models.push(self.opens(
            Some("plus"),
            tr!("Get more models").into(),
            None,
            cx,
            |_, _, cx| cx.emit(SettingsEvent::Market(At::Kind(MarketKind::Model))),
        ));
        sections.push(self.section(tr!("Models"), models, cx));
        let version = self.known.engine.version.clone();
        let mut engine = vec![self.opens(
            None,
            "llama.cpp".into(),
            version.map(Into::into),
            cx,
            |_, _, cx| cx.emit(SettingsEvent::Market(At::Item(ENGINE.into()))),
        )];
        engine.extend(self.local_room(cx));
        sections.extend(self.group(Place::LocalModels, said!("Engine"), engine, cx));
        sections.extend(self.group(Place::LocalModels, said!("Fine tuning"), Vec::new(), cx));
        let there = self.known.token;
        let token = self.hidden(
            Key::HuggingFace,
            there,
            tr!("Remove the token"),
            cx,
            |this, cx| this.job(Job::RemoveToken, cx),
        );
        let saved = there.then(|| SharedString::from(tr!("Saved")));
        sections.push(self.section(
            tr!("Downloads"),
            vec![self.with_refusal(
                &Key::HuggingFace,
                row(name(tr!("Hugging Face token"), saved, cx), token, cx),
                cx,
            )],
            cx,
        ));
        sections
    }

    /// What would run, before it does.
    pub(super) fn start_asks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Start::Asks { name, facts } = &self.known.start else {
            return None;
        };
        let facts = facts
            .iter()
            .map(|(what, value)| ((*what).into(), value.clone().into()))
            .collect();
        Some(self.asks(
            Question {
                title: tr!("Start {file_name}?", file_name = file_name(name)).into(),
                command: None,
                facts,
                text: tr!("Runs until you stop it or close Argentum.").into(),
                yes: tr!("Start"),
            },
            cx,
            |this, cx| this.job(Job::StartModel, cx),
        ))
    }

    /// All that would be shared, before the form opens.
    fn speed_asks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let Speed::Is {
            report: Some(report),
            ..
        } = &self.known.speed
        else {
            return None;
        };
        if self.asked != Some(Asked::ShareSpeed) {
            return None;
        }
        let facts = report.facts.iter();
        let address = report.address.clone();
        Some(
            self.asks(
                Question {
                    title: tr!("Share this speed?").into(),
                    command: None,
                    facts: facts
                        .map(|(what, value)| ((*what).into(), value.clone().into()))
                        .collect(),
                    text: tr!("Opens a form with these lines on GitHub. You send it there.").into(),
                    yes: tr!("Open GitHub"),
                },
                cx,
                move |this, cx| {
                    this.asked = None;
                    cx.open_url(&address);
                    cx.notify();
                },
            ),
        )
    }

    /// What can be done about the speed of the model that runs.
    fn speed_acts(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let measure = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.asked = None;
            this.job(Job::MeasureSpeed, cx);
        };
        match &self.known.speed {
            Speed::Unknown => vec![self.quiet("measure", tr!("Measure speed"), cx, measure)],
            Speed::Measuring => {
                vec![self.quiet("leave-speed", tr!("Cancel"), cx, |this, _, cx| {
                    this.job(Job::LeaveSpeed, cx);
                })]
            }
            Speed::Is { report, .. } => {
                let again = icon_button("measure", "refresh", tr!("Measure again"), cx)
                    .on_click(cx.listener(move |this, _, window, cx| measure(this, window, cx)));
                let share = report.is_some().then(|| {
                    self.quiet("share-speed", tr!("Share"), cx, |this, _, cx| {
                        this.asked = Some(Asked::ShareSpeed);
                        cx.notify();
                    })
                });
                [Some(again.into_any_element()), share]
                    .into_iter()
                    .flatten()
                    .collect()
            }
        }
    }

    fn local_model(&self, model: &LocalModel, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let called = file_name(&model.name);
        let file = SharedString::from(model.name.clone());
        let known = &self.known;
        let running = known.engine.running.as_deref() == Some(model.name.as_str());
        let state = match &known.start {
            Start::Checking(name) if *name == model.name => Some(tr!("Checking").to_owned()),
            Start::Starting(name) if *name == model.name => Some(tr!("Starting").to_owned()),
            Start::Stopping if running => Some(tr!("Stopping").to_owned()),
            _ if running => Some(match known.speed {
                Speed::Unknown => tr!("Running").to_owned(),
                Speed::Measuring => tr!("Measuring").to_owned(),
                Speed::Is { tenths, .. } => tr!(
                    "{speed} tokens/s",
                    speed = say::tenth(tenths / 10, tenths % 10)
                ),
            }),
            _ => None,
        };
        let busy = matches!(
            known.start,
            Start::Checking(_) | Start::Starting(_) | Start::Stopping
        );
        let detail = SharedString::from(format!("{}, {}", size(model.size()), model.fit.label()));
        let reads = Takes::pictures(Some(model.pictures.is_some()));
        let gone = file.clone();
        row(
            div()
                .child(name(called.clone(), None, cx))
                .child(
                    describes(
                        SharedString::from(format!("takes {called}")),
                        reads,
                        detail,
                        cx,
                    )
                    .text_size(look.size(12.))
                    .line_height(relative(1.45))
                    .text_color(look.text_3),
                )
                .into_any_element(),
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .children(state.map(|state| {
                    div()
                        .id(SharedString::from(format!("state {called}")))
                        .role(Role::Label)
                        .named(state.clone())
                        .pr(px(6.))
                        .text_size(look.size(12.5))
                        .text_color(look.text_3)
                        .child(state)
                }))
                .when(!busy && running, |end| end.children(self.speed_acts(cx)))
                .when(!busy, |end| {
                    let act = if running { tr!("Stop") } else { tr!("Start") };
                    end.child(
                        self.press(format!("run {called}"), act, cx, move |this, _, cx| {
                            let name = file.to_string();
                            this.job(
                                if running {
                                    Job::StopModel
                                } else {
                                    Job::CheckModel { name }
                                },
                                cx,
                            );
                        }),
                    )
                })
                .when(!busy && !running, |end| {
                    end.child(self.bin(
                        format!("delete {called}"),
                        tr!("Remove {called}", called),
                        cx,
                        move |this, _, cx| {
                            this.asked = Some(Asked::RemoveModel(gone.clone()));
                            cx.notify();
                        },
                    ))
                }),
            cx,
        )
        .into_any_element()
    }

    /// How much the model that runs here may hold.
    fn local_room(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let room = self.known.rooms.get(DEFAULT_PROVIDER_ID)?;
        if room.choices.is_empty() {
            return None;
        }
        let list = room.choices.iter().map(|tokens| Choice {
            label: shown_tokens(u64::from(*tokens)).into(),
            ..Choice::new(&tokens.to_string(), "")
        });
        let key = Key::Room(DEFAULT_PROVIDER_ID.into());
        let list = self.pick(
            key.clone(),
            tr!("Context size"),
            shown_tokens(u64::from(room.tokens)),
            (false, room.tokens.to_string().into()),
            list.collect(),
            cx,
            |this, value, cx| {
                if let Ok(context_tokens) = value.parse() {
                    let profile_id = DEFAULT_PROVIDER_ID.to_owned();
                    this.command(
                        AppCommand::SaveProviderContext {
                            profile_id,
                            context_tokens,
                        },
                        cx,
                    );
                }
            },
        );
        let label = name(tr!("Context size"), None, cx);
        Some(self.with_refusal(&key, row(label, list, cx), cx))
    }

    /// A pencil beside something that can be written again.
    pub(super) fn pen(
        &self,
        key: Key,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        icon_button(key.id(), "pencil", label.into(), cx)
            .role(Role::Button)
            .on_click(cx.listener(move |this, _, window, cx| this.begin(key.clone(), window, cx)))
            .into_any_element()
    }
}
