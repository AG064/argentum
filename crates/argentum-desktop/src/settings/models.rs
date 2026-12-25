// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Models: which one does what, providers, and models on this computer.

use argentum_view::{
    market::{By, ENGINE, Kind as MarketKind, Text, size},
    settings::{Place, Unit},
};
use gpui::{AnyElement, Context, IntoElement, Role, SharedString, Window, div, prelude::*, px};

use super::{
    Key, Settings, SettingsEvent,
    data::{HOSTED, Provider, TESTED},
    rows::Stands,
};
use crate::{
    icons::icon,
    kit::{bar, icon_button, input, name, row},
    market::At,
    theme::theme,
};

/// These need an address, or are found on this computer. They need no key.
const LOCAL_FROM: usize = 20;

impl Settings {
    pub(super) fn models(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut providers: Vec<AnyElement> = self
            .data
            .providers
            .iter()
            .enumerate()
            .map(|(ix, provider)| self.provider_row(ix, provider, cx))
            .collect();
        providers.push(self.this_computer(cx));
        providers.push(self.go(Some("plus"), "Add a provider", None, Place::AddProvider, cx));
        let mut sections = Vec::new();
        sections.extend(self.group(Place::Models, "For each task", Vec::new(), cx));
        sections.push(self.section("Providers", providers, cx));
        sections.extend(self.group(Place::Models, "Chats", Vec::new(), cx));
        sections
    }

    pub(super) fn provider_row(
        &self,
        ix: usize,
        provider: &Provider,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let models = match provider.models.len() {
            0 => "No models".to_owned(),
            1 => "1 model".to_owned(),
            many => format!("{many} models"),
        };
        self.opens(
            Some("server"),
            provider.name.into(),
            Some(if provider.key {
                models.into()
            } else {
                "No key".into()
            }),
            cx,
            move |this, window, cx| this.show_provider(ix, window, cx),
        )
    }

    pub fn show_provider(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.provider = ix;
        self.show(Place::Provider, window, cx);
    }

    pub(super) fn provider(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let ix = self.provider;
        let Some(provider) = self.data.providers.get(ix) else {
            return vec![self.nothing("Removed", cx)];
        };
        let key = Key::Provider(ix);
        let key_row = if let Some(field) = self.is_typing(key) {
            row(
                name("API key", None, cx),
                input(&look)
                    .w(px(280.))
                    .border_color(look.silver)
                    .child(field.clone()),
                cx,
            )
        } else {
            row(
                name(
                    "API key",
                    Some(if provider.key { "Saved" } else { "Missing" }.into()),
                    cx,
                ),
                div()
                    .flex()
                    .gap(px(6.))
                    .child(self.press(
                        "key",
                        if provider.key { "Replace" } else { "Add" },
                        cx,
                        move |this, window, cx| this.begin(key, window, cx),
                    ))
                    .when(provider.key, |row| {
                        row.child(
                            self.bin("no key", "Remove the key", cx, move |this, _, cx| {
                                this.data.edit().providers[ix].key = false;
                                this.say("Key removed", false, cx);
                                cx.notify();
                            }),
                        )
                    }),
                cx,
            )
        };
        let test = row(
            name("Connection", None, cx),
            if self.tested {
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(look.size(13.))
                    .text_color(look.text_2)
                    .child(icon("check", look.text_2))
                    .child("Works")
                    .into_any_element()
            } else {
                self.press("test", "Test", cx, |this, _, cx| {
                    this.tested = true;
                    cx.notify();
                })
            },
            cx,
        );
        let mut sections = vec![self.section(
            "",
            vec![
                self.with_refusal(key, key_row, cx),
                self.fact("Address", provider.address, cx),
                test.into_any_element(),
            ],
            cx,
        )];
        let models = provider
            .models
            .iter()
            .map(|(model, size)| self.fact(*model, *size, cx))
            .collect();
        sections.push(self.section("Models", models, cx));
        let used = provider.used as f32 / provider.limit.unwrap_or(i64::MAX) as f32;
        let limit = Key::MonthLimit(ix);
        let shown = provider
            .limit
            .map_or("No limit".to_owned(), |limit| Unit::Tokens.show(limit));
        let month = div()
            .child(row(
                name(
                    "Tokens used",
                    provider
                        .limit
                        .map(|_| format!("{:.0}% of the limit", used * 100.).into()),
                    cx,
                ),
                div()
                    .text_size(look.size(13.))
                    .text_color(look.text_2)
                    .child(Unit::Tokens.show(provider.used)),
                cx,
            ))
            .when(provider.limit.is_some(), |row| {
                row.child(div().px(px(16.)).pb(look.space(16.)).child(bar(
                    used,
                    if used >= 0.9 {
                        look.danger
                    } else {
                        look.silver
                    },
                    look.line_strong,
                )))
            });
        let limit_row = row(
            name("Stop at", None, cx),
            self.text_value(
                limit,
                "Monthly limit",
                shown.into(),
                provider.limit.is_none(),
                Stands::Number(px(130.)),
                cx,
            ),
            cx,
        );
        sections.push(self.section(
            "This month",
            vec![
                month.into_any_element(),
                self.with_refusal(limit, limit_row, cx),
            ],
            cx,
        ));
        let gone = provider.name;
        sections.push(
            div()
                .pt(look.space(22.))
                .flex()
                .justify_end()
                .child(self.quiet(
                    "remove provider",
                    format!("Remove {gone}"),
                    cx,
                    move |this, window, cx| {
                        this.remove(format!("{gone} removed"), cx, |data| {
                            data.providers.remove(ix);
                        });
                        this.show(Place::Models, window, cx);
                    },
                ))
                .into_any_element(),
        );
        sections
    }

    pub(super) fn add_provider(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let wanted = self.narrow.read(cx).text().trim().to_lowercase();
        let has = |name: &str| self.data.providers.iter().any(|one| one.name == name);
        let mut sections = vec![
            div()
                .pt(look.space(18.))
                .child(
                    input(&look)
                        .child(crate::icons::icon_at("search", px(15.), look.text_3))
                        .child(div().flex_1().min_w_0().child(self.narrow.clone())),
                )
                .into_any_element(),
        ];
        let groups: [(&'static str, std::ops::Range<usize>); 3] = [
            ("Tested with Argentum", 0..TESTED),
            ("More", TESTED..LOCAL_FROM),
            ("On this computer or your network", LOCAL_FROM..HOSTED.len()),
        ];
        for (title, range) in groups {
            let rows: Vec<AnyElement> = range
                .filter(|ix| HOSTED[*ix].to_lowercase().contains(&wanted))
                .map(|ix| {
                    let name_of = HOSTED[ix];
                    let key = Key::NewProvider(ix);
                    if has(name_of) {
                        return self.fact(name_of, "Added", cx);
                    }
                    let control = if let Some(field) = self.is_typing(key) {
                        input(&look)
                            .w(px(280.))
                            .border_color(look.silver)
                            .child(field.clone())
                            .into_any_element()
                    } else {
                        let id = format!("add {name_of}");
                        self.press(id, "Add", cx, move |this, window, cx| {
                            if (LOCAL_FROM..).contains(&ix) {
                                let _ = this.accept_provider(ix, "local", cx);
                            } else {
                                this.begin(key, window, cx);
                            }
                        })
                    };
                    self.with_refusal(key, row(name(name_of, None, cx), control, cx), cx)
                })
                .collect();
            if !rows.is_empty() {
                sections.push(self.section(title, rows, cx));
            }
        }
        if sections.len() == 1 {
            sections.push(self.nothing("Nothing found", cx));
        }
        sections
    }

    pub(super) fn accept_provider(
        &mut self,
        ix: usize,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        if text.is_empty() {
            return Err("Paste a key first".into());
        }
        let name = HOSTED[ix];
        self.data.edit().providers.push(Provider {
            name,
            address: "",
            key: true,
            models: Vec::new(),
            used: 0,
            limit: None,
        });
        self.say(format!("{name} added"), false, cx);
        cx.notify();
        Ok(())
    }

    /// Opens the local models, or the module that brings them.
    fn this_computer(&self, cx: &mut Context<Self>) -> AnyElement {
        let shelf = self.shelf.read(cx);
        if shelf.is_on(ENGINE) {
            let running = self.running.as_ref().and_then(|id| shelf.find(id));
            let running = running.map(|model| model.name.clone().into());
            return self.go(
                Some("cpu"),
                "This computer",
                running,
                Place::LocalModels,
                cx,
            );
        }
        let state = if shelf.have(ENGINE).is_some() {
            "Off"
        } else {
            "Not set up"
        };
        self.opens(
            Some("cpu"),
            "This computer".into(),
            Some(state.into()),
            cx,
            |_, _, cx| cx.emit(SettingsEvent::Market(At::Item(ENGINE.into()))),
        )
    }

    pub(super) fn local_models(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        let version = shelf.have(ENGINE).map(|have| have.version.clone());
        let here: Vec<(Text, SharedString, SharedString)> = shelf
            .here(MarketKind::Model)
            .into_iter()
            .filter(|model| shelf.have(&model.id).is_some())
            .map(|model| {
                let bytes = shelf.chosen(model).bytes.unwrap_or_default();
                (
                    model.id.clone(),
                    model.name.clone().into(),
                    size(bytes).into(),
                )
            })
            .collect();
        let mut models: Vec<AnyElement> = here
            .into_iter()
            .map(|(id, called, bytes)| {
                let running = self.running.as_ref() == Some(&id);
                let gone = id.clone();
                row(
                    name(called.clone(), Some(bytes), cx),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .when(running, |row| {
                            row.child(
                                div()
                                    .pr(px(6.))
                                    .text_size(look.size(12.5))
                                    .text_color(look.text_3)
                                    .child("Running"),
                            )
                        })
                        .child(self.press(
                            format!("run {called}"),
                            if running { "Stop" } else { "Start" },
                            cx,
                            move |this, _, cx| {
                                // The graphics memory holds one.
                                this.running = (!running).then(|| id.clone());
                                cx.notify();
                            },
                        ))
                        .child(self.bin(
                            format!("delete {called}"),
                            format!("Remove {called}"),
                            cx,
                            move |this, _, cx| {
                                let removed = this.shelf.update(cx, |shelf, cx| {
                                    cx.notify();
                                    shelf.remove(&gone, By::Owner)
                                });
                                if removed.is_ok() {
                                    let text = format!("{called} removed").into();
                                    cx.emit(SettingsEvent::Removed(text));
                                }
                            },
                        )),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        models.push(self.opens(
            Some("plus"),
            "Get more models".into(),
            None,
            cx,
            |_, _, cx| cx.emit(SettingsEvent::Market(At::Kind(MarketKind::Model))),
        ));
        let mut sections = vec![self.section("Models", models, cx)];
        let engine = self.opens(
            None,
            "llama.cpp".into(),
            version.map(Into::into),
            cx,
            |_, _, cx| cx.emit(SettingsEvent::Market(At::Item(ENGINE.into()))),
        );
        sections.extend(self.group(Place::LocalModels, "Engine", vec![engine], cx));
        sections.extend(self.group(Place::LocalModels, "Fine tuning", Vec::new(), cx));
        let key = Key::HuggingFace;
        let token = if let Some(field) = self.is_typing(key) {
            input(&look)
                .w(px(280.))
                .border_color(look.silver)
                .child(field.clone())
                .into_any_element()
        } else if self.data.token {
            div()
                .flex()
                .gap(px(6.))
                .child(self.press("token", "Replace", cx, move |this, window, cx| {
                    this.begin(key, window, cx)
                }))
                .child(self.bin("no token", "Remove the token", cx, |this, _, cx| {
                    this.data.edit().token = false;
                    cx.notify();
                }))
                .into_any_element()
        } else {
            self.press("token", "Add", cx, move |this, window, cx| {
                this.begin(key, window, cx)
            })
        };
        let saved = self.data.token.then(|| SharedString::from("Saved"));
        sections.push(self.section(
            "Downloads",
            vec![self.with_refusal(
                key,
                row(name("Hugging Face token", saved, cx), token, cx),
                cx,
            )],
            cx,
        ));
        sections
    }

    /// A pencil beside something that can be written again.
    pub(super) fn pen(&self, key: Key, label: String, cx: &mut Context<Self>) -> AnyElement {
        icon_button(key.id(), "pencil", label, cx)
            .role(Role::Button)
            .on_click(cx.listener(move |this, _, window, cx| this.begin(key, window, cx)))
            .into_any_element()
    }
}
