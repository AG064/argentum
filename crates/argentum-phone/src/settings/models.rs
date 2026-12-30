// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Providers: their keys, what they still allow, their models and the month.

use argentum_view::{
    desk::problem,
    domain::{
        AppCommand, DEFAULT_PROVIDER_ID, ProviderPresetSummary, ProviderProfile,
        model_names::provider_mark,
    },
    forms::{Form, shown_tokens, tokens},
    jobs::{Job, SignIn},
    known::{room, set_compact_point},
    say,
    settings::{Kind, Place, Unit, find},
};

use super::{Choice, usage::part_of};
use crate::{
    Layer, Phone,
    page::{Input, Last, Paper, Row, Tone},
    seconds,
};

/// The plan one signs in to in place of a key.
pub(crate) const PLAN: &str = "chatgpt";
/// A server of one's own, which is added with its address.
const ANY_SERVER: &str = "openai-compatible";
/// More models of a provider than this are searched for, not looked through.
const MODELS: usize = 24;

fn mark_of(profile: &ProviderProfile) -> &'static str {
    provider_mark(&profile.endpoint, profile.kind).unwrap_or_default()
}

impl Phone {
    pub(super) fn model_page(&self, paper: &mut Paper) {
        self.group(paper, Place::Models, "For each task");
        paper.section(tr!("Providers"));
        let profiles = self.known.profiles.iter();
        for profile in profiles.filter(|one| one.id != DEFAULT_PROVIDER_ID) {
            self.provider_row(paper, profile);
        }
        paper
            .open("add", tr!("Add a provider"), "", |phone| {
                phone.go(Place::AddProvider);
            })
            .at_once()
            .icon("plus");
        self.group(paper, Place::Models, "Chats");
        self.compact_points(paper);
    }

    /// The models whose chats are summarized at a percentage of their own, and a way to
    /// give one to another.
    fn compact_points(&self, paper: &mut Paper) {
        let mut any = false;
        let Some(setting) = find("models.compact") else {
            return;
        };
        let Kind::Amount { min, max, step, .. } = setting.kind else {
            return;
        };
        // The mark on the track shows where all other chats are.
        let usual = self.book.get(setting.id);
        for (model, short, percent) in self.known.compact_points() {
            any = true;
            let id = format!("compact:{model}");
            let row = Row::Slider {
                min,
                max,
                step,
                now: i64::from(percent),
                usual: usual.amount(),
                shown: Unit::Percent.show(i64::from(percent)),
            };
            let label = tr!("With {model} at", model = short);
            let own = model.clone();
            paper
                .acts(id, label, row, move |phone, input| {
                    let percent = u8::try_from(input.number().clamp(min, max)).ok();
                    let command = percent.and_then(|at| set_compact_point(&own, Some(at)));
                    command.into_iter().for_each(|one| phone.command(one));
                })
                .press(
                    "no-point",
                    tr!("Remove {label}", label = short),
                    Tone::Quiet,
                    move |phone| {
                        let command = set_compact_point(&model, None);
                        command.into_iter().for_each(|one| phone.command(one));
                    },
                )
                .with_icon("trash");
        }
        if self.known.without_compact_point().next().is_none() {
            return;
        }
        let label = if any {
            tr!("With another model at")
        } else {
            tr!("With one model at")
        };
        paper.open("compact-with", label, tr!("Choose a model"), |phone| {
            phone.desk.want_models();
            phone.pick(
                tr!("Choose a model"),
                |phone| {
                    let models = phone.known.without_compact_point();
                    let list = models.map(|(value, name, provider)| Choice {
                        note: provider.to_owned(),
                        ..Choice::new(value, name)
                    });
                    (list.collect(), String::new())
                },
                |phone, model| {
                    let command = phone.known.start_compact_point(model);
                    command.into_iter().for_each(|one| phone.command(one));
                },
            );
        });
    }

    /// What a provider lacks to answer.
    fn lacks(&self, provider: &str) -> Option<&'static str> {
        let has = self.known.has_key(provider);
        if provider == PLAN {
            (!has).then_some(tr!("Signed out"))
        } else {
            (self.known.wants_key(provider) && !has).then_some(tr!("No key"))
        }
    }

    pub(super) fn provider_row(&self, paper: &mut Paper, profile: &ProviderProfile) {
        let mut listed = self.known.providers.iter();
        let models = listed
            .find(|one| one.id == profile.id)
            .map_or(0, |one| one.models.len());
        let state = match (self.lacks(&profile.id), models) {
            (Some(lacks), _) => lacks.to_owned(),
            (None, 0) => String::new(),
            (None, many) => count!(many, "{n} model", "{n} models"),
        };
        let id = profile.id.clone();
        paper
            .open(
                format!("provider:{id}"),
                &profile.label,
                state,
                move |phone| phone.show_provider(&id),
            )
            .mark(mark_of(profile))
            .icon("server");
    }

    pub(crate) fn show_provider(&mut self, id: &str) {
        self.command(AppCommand::ListProviderModels {
            provider_id: id.to_owned(),
        });
        self.pass_all(argentum_view::known::Known::wanted(Place::Provider));
        let left = self.known.read_account(id, seconds());
        self.pass_all(left.into_iter().collect());
        let id = id.to_owned();
        self.page("settings:provider", move |phone, layer| {
            phone.provider(&id, layer)
        });
    }

    fn provider(&self, id: &str, layer: &Layer) -> Option<Paper> {
        let profile = self.known.profile(id)?;
        let mut paper = Paper::new("settings:provider", &profile.label);
        if id == PLAN || self.known.wants_key(id) {
            self.account_row(&mut paper, id);
        }
        paper.fact(tr!("Address"), &profile.endpoint);
        self.connection(&mut paper, id);
        self.account_left(&mut paper, id);
        // A server of one's own does not say how much its model can hold.
        if profile.id == ANY_SERVER || profile.id.starts_with("server-") {
            let size = self.known.budgets.get(id);
            let row = Row::Text {
                text: size
                    .map_or_else(String::new, |size| shown_tokens(size.usable_context_tokens)),
                example: tr!("Not set").to_owned(),
                secret: false,
                number: false,
                lines: 1,
                live: false,
            };
            let provider = id.to_owned();
            paper.acts("room", tr!("Context size"), row, move |phone, input| {
                if input.is_typing() {
                    return;
                }
                match tokens(input.text()) {
                    Some(size) => phone.command(AppCommand::SaveProviderBudget {
                        profile_id: provider.clone(),
                        limits: room(size),
                    }),
                    None => phone.refuse("room", tr!("From 1,024 to 100 million tokens")),
                }
            });
        }
        self.models_of(&mut paper, id, layer);
        self.month_of(&mut paper, id);
        let (gone, label) = (id.to_owned(), profile.label.clone());
        paper
            .section("")
            .open("remove", tr!("Remove {label}", label), "", move |phone| {
                phone.remove_provider(&gone, &label)
            })
            .at_once()
            .icon("trash");
        Some(paper)
    }

    fn remove_provider(&mut self, id: &str, label: &str) {
        let text = if self.known.wants_key(id) {
            tr!("Its key is removed too. Chats stay.")
        } else {
            tr!("Chats stay.")
        };
        let provider = id.to_owned();
        let yes = tr!("Remove");
        self.ask(tr!("Remove {label}?", label), text, yes, move |phone| {
            phone.pages.pop_if(|page| page.name == "settings:provider");
            phone.job(Job::RemoveProvider {
                provider: provider.clone(),
            });
        });
    }

    fn account_row(&self, paper: &mut Paper, id: &str) {
        let there = self.known.has_key(id);
        if id == PLAN {
            let note = if there {
                tr!("Signed in")
            } else {
                tr!("Signed out")
            };
            self.sign_in(paper, tr!("Account"), there).note(note);
            return;
        }
        let provider = id.to_owned();
        let label = if there { tr!("Replace") } else { tr!("Add") };
        let row = paper
            .button("key", tr!("API key"), label, Tone::Plain, move |phone| {
                phone.write_key(&provider);
            })
            .note(if there { tr!("Saved") } else { tr!("Missing") });
        if there {
            let provider = id.to_owned();
            row.press("no-key", tr!("Remove the key"), Tone::Quiet, move |phone| {
                phone.job(Job::RemoveKey {
                    provider: provider.clone(),
                });
            })
            .with_icon("trash");
        }
    }

    pub(crate) fn sign_in<'a>(&self, paper: &'a mut Paper, label: &str, there: bool) -> Last<'a> {
        let provider = || PLAN.to_owned();
        if self.known.sign_in == SignIn::Waiting {
            return paper
                .button("leave", label, tr!("Cancel"), Tone::Quiet, |phone| {
                    phone.stop_waiting();
                })
                .note(tr!("Waiting for the browser"));
        }
        if there {
            paper.button(
                "sign-out",
                label,
                tr!("Sign out"),
                Tone::Plain,
                move |phone| {
                    phone.job(Job::SignOut {
                        provider: provider(),
                    });
                },
            )
        } else {
            paper.button(
                "sign-in",
                label,
                tr!("Sign in"),
                Tone::Plain,
                move |phone| {
                    phone.job(Job::SignIn {
                        provider: provider(),
                    });
                },
            )
        }
    }

    fn connection(&self, paper: &mut Paper, id: &str) {
        let testing = self.testing.as_deref() == Some(id);
        let tested = self.known.tested.get(id).filter(|_| !testing);
        let note = match tested {
            _ if testing => tr!("Testing").to_owned(),
            Some(tested) if tested.works => tr!("Works").to_owned(),
            Some(tested) => tested.detail.clone(),
            None => String::new(),
        };
        let bad = tested.is_some_and(|tested| !tested.works);
        let label = tr!("Connection");
        if testing {
            paper.fact(label, note);
            return;
        }
        let provider = id.to_owned();
        paper
            .button("test", label, tr!("Test"), Tone::Plain, move |phone| {
                phone.testing = Some(provider.clone());
                let order = phone.known.try_out(&provider);
                phone.pass(order);
            })
            .note(note)
            .tone(if bad { "danger" } else { "" });
    }

    /// What the account still has, where the provider says it.
    fn account_left(&self, paper: &mut Paper, id: &str) {
        if !self.known.says_left(id) {
            return;
        }
        let Some(left) = self.known.left(id, seconds()) else {
            let trouble = self.known.reports.get(id).map(|(_, trouble)| trouble);
            if let Some(trouble) = trouble.filter(|trouble| !trouble.is_empty()) {
                paper.trouble(format!("{}: {}", tr!("Balance"), problem(trouble).text));
            }
            return;
        };
        if let Some(balance) = &left.balance {
            let more = balance.lines.iter().map(|line| say::of_account(line));
            let more = more.collect::<Vec<_>>().join(", ");
            let note = if balance.lines.len() > 1 {
                more
            } else {
                String::new()
            };
            paper
                .fact(tr!("Balance"), say::amount(&balance.remaining))
                .note(note);
        }
        for window in &left.windows {
            self.window_row(paper, say::allowance(window), window);
        }
    }

    fn models_of(&self, paper: &mut Paper, id: &str, layer: &Layer) {
        let Some(provider) = self.known.providers.iter().find(|one| one.id == id) else {
            return;
        };
        paper.section(tr!("Models"));
        if provider.models.is_empty() {
            if let Some(trouble) = &provider.trouble {
                paper.trouble(trouble);
            }
            return;
        }
        let long = provider.models.len() > MODELS;
        if long {
            paper.finds(tr!("Search"));
        }
        let wanted = layer.wanted();
        let fits = |text: &str| text.to_lowercase().contains(&wanted);
        let models = provider.models.iter();
        let found: Vec<_> = models
            .filter(|model| !long || fits(&model.name) || fits(&model.id))
            .collect();
        let all = !long || !wanted.is_empty() || layer.is_open("all");
        let most = if all { 400 } else { MODELS };
        for model in found.iter().take(most) {
            let mut facts = Vec::new();
            if model.free {
                facts.push(tr!("Free").to_owned());
            }
            if let Some(window) = model.window {
                facts.push(tr!("{amount} tokens", amount = shown_tokens(window)));
            }
            let value = facts.join(", ");
            paper.row(
                format!("model:{}", model.id),
                &model.name,
                Row::Fact { value },
            );
        }
        if found.is_empty() {
            paper.words(tr!("Nothing found"));
        } else if !all && found.len() > MODELS {
            let label = tr!("Show all {count}", count = found.len());
            paper.open("all", label, "", |phone| phone.unfold("all"));
        }
    }

    fn month_of(&self, paper: &mut Paper, id: &str) {
        let usage = self.known.rows.iter().find(|row| row.profile_id == id);
        let used = usage.map_or(0, |row| row.month_tokens);
        let limit = usage.and_then(|row| row.monthly_limit);
        paper.section(tr!("This month"));
        paper.only(self.project_name());
        let value = Unit::Tokens.show(i64::try_from(used).unwrap_or(i64::MAX));
        match limit {
            Some(limit) => {
                let part = part_of(used, limit);
                let row = Row::Bar {
                    part: Some(part),
                    shown: value,
                    all: Vec::new(),
                };
                let percent = u128::from(used) * 100 / u128::from(limit.max(1));
                paper
                    .row("used", tr!("Tokens used"), row)
                    .note(tr!("{percent}% of the limit", percent))
                    .tone(if part >= 900 { "danger" } else { "" });
            }
            None => {
                paper.fact(tr!("Tokens used"), value);
            }
        }
        let row = Row::Text {
            text: limit.map_or_else(String::new, shown_tokens),
            example: tr!("No limit").to_owned(),
            secret: false,
            number: false,
            lines: 1,
            live: false,
        };
        let profile = id.to_owned();
        paper.acts("limit", tr!("Stop at"), row, move |phone, input| {
            phone.limit_month(&profile, input);
        });
    }

    fn limit_month(&mut self, profile: &str, input: &Input) {
        if input.is_typing() {
            return;
        }
        let text = input.text().trim();
        let limit = Unit::Tokens.read(text).filter(|limit| *limit >= 1000);
        let limit = limit.and_then(|limit| u64::try_from(limit).ok());
        if limit.is_none() && !text.is_empty() {
            return self.refuse("limit", tr!("At least 1,000 tokens"));
        }
        self.command(AppCommand::SetProviderSpendLimit {
            profile_id: profile.to_owned(),
            monthly_tokens: limit,
        });
    }

    // Adding one

    pub(crate) fn more_providers(&self, paper: &mut Paper, layer: &Layer) {
        paper.finds(tr!("Search"));
        let wanted = layer.wanted();
        let fits = |preset: &&ProviderPresetSummary| {
            preset.supported
                && preset.id != ANY_SERVER
                && preset.id != DEFAULT_PROVIDER_ID
                && (preset.label.to_lowercase().contains(&wanted) || preset.id.contains(&wanted))
        };
        let presets: Vec<_> = self.known.presets.iter().filter(fits).collect();
        type Belongs = fn(&ProviderPresetSummary) -> bool;
        // A server that runs on the same device as the app is no use on a phone, but one
        // in the same network is.
        let groups: [(&str, Belongs); 2] = [
            (tr!("Tested with Argentum"), |one| one.tested && !one.local),
            (tr!("More"), |one| !one.tested && !one.local),
        ];
        let mut any = false;
        for (title, belongs) in groups {
            paper.section(title);
            for preset in presets.iter().filter(|one| belongs(one)) {
                any = true;
                self.preset_row(paper, preset);
            }
        }
        let own = tr!("Your own server");
        if own.to_lowercase().contains(&wanted) {
            any = true;
            paper
                .section("")
                .open("server", own, "", |phone| phone.open_form(Form::Server))
                .icon("plus");
        }
        if !any {
            paper.section("").words(tr!("Nothing found"));
        }
    }

    /// The page before the list has the new provider on it.
    pub(crate) fn leave_presets(&mut self) {
        let list = format!("settings:{}", Place::AddProvider.label());
        if self.pages.last().is_some_and(|page| page.name == list) {
            self.pages.pop();
            self.say(tr!("Provider added"));
        }
    }

    pub(crate) fn preset_row(&self, paper: &mut Paper, preset: &ProviderPresetSummary) {
        let id = preset.id.clone();
        let endpoint = preset.endpoint.as_deref().unwrap_or_default();
        let mark = provider_mark(endpoint, preset.kind).unwrap_or_default();
        if self.known.profile(&id).is_some() {
            paper
                .open(
                    format!("added:{id}"),
                    &preset.label,
                    tr!("Added"),
                    move |phone| phone.show_provider(&id),
                )
                .mark(mark)
                .icon("server");
            return;
        }
        if id == PLAN {
            self.sign_in(paper, &preset.label, false)
                .mark(mark)
                .icon("server");
            return;
        }
        let page = preset.docs_url.clone();
        let label = tr!("Add {label}", label = preset.label);
        paper
            .open(format!("add:{id}"), &preset.label, "", move |phone| {
                phone.add_provider(&id, &label, &page);
            })
            .mark(mark)
            .icon("server");
    }
}
