// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is filled in from below: a key, a note, a command, an address.

use argentum_view::{
    desk::Order,
    domain::{AppCommand, hooks::HookPoint},
    forms::Form,
    hooks::{TOOLS, tool, when},
    jobs::{Job, Pairing, Secret, SignIn, Start},
    say,
};

use crate::{
    Layer, Phone,
    page::{Paper, Row, Tone},
};

const POINT: &str = "point";
const TOOL: &str = "tool";

/// The commands that can run around a tool are typed on a computer more often than on a
/// phone, so the form is the same one, field by field.
fn draw(form: &Form, title: &str, help: &str, phone: &Phone, layer: &Layer) -> Paper {
    let mut paper = Paper::new("form", title);
    for (ix, blank) in form.blanks().iter().enumerate() {
        let id = ix.to_string();
        let text = layer.typed.get(&id).cloned().unwrap_or_default();
        let field = paper.field(id, say::look(blank.0), text, say::look(blank.1));
        if blank.2 {
            field.hidden();
        } else if *form == Form::Hook && ix == 0 {
            field.note(tr!("Runs without asking"));
        }
        if *form == Form::Hook && ix == 0 {
            phone.hook_rows(&mut paper, layer);
        }
    }
    if !help.is_empty() {
        let page = help.to_owned();
        paper
            .open("get-key", tr!("Get a key"), "", move |phone| {
                phone.open_address(&page);
            })
            .icon("external-link");
    }
    let sent = form.clone();
    paper.foot("send", form.act(), Tone::Main, move |phone| {
        phone.send_form(&sent);
    });
    paper
}

impl Phone {
    pub(crate) fn open_form(&mut self, form: Form) {
        let title = match form {
            Form::Provider(_) => tr!("Add a provider"),
            Form::Server => tr!("Your own server"),
            Form::Memory => tr!("Add a memory"),
            Form::Correction => tr!("Add a correction"),
            Form::Hook => tr!("Add a command"),
            Form::Source => tr!("Add an address"),
            Form::Pair => tr!("Enter another device's address"),
        };
        self.fill_in(form, title, "");
    }

    /// A provider needs its key, and the page where one gets it.
    pub(crate) fn add_provider(&mut self, preset: &str, title: &str, page: &str) {
        self.fill_in(Form::Provider(preset.to_owned()), title, page);
    }

    fn fill_in(&mut self, form: Form, title: &str, help: &str) {
        self.sent = None;
        let (title, help) = (title.to_owned(), help.to_owned());
        self.show_sheet("form", move |phone, layer| {
            Some(draw(&form, &title, &help, phone, layer))
        });
    }

    fn hook_of(layer: &Layer) -> (HookPoint, Option<&str>) {
        let point = HookPoint::parse(layer.typed(POINT)).unwrap_or(HookPoint::AfterTool);
        let tool = Some(layer.typed(TOOL)).filter(|tool| !tool.is_empty());
        (point, tool)
    }

    /// When a command runs, and for which tool.
    fn hook_rows(&self, paper: &mut Paper, layer: &Layer) {
        let (point, chosen) = Self::hook_of(layer);
        // A list would take the place of the form, so the choices stand in it.
        let row = Row::Choice {
            chosen: HookPoint::ALL.iter().position(|one| *one == point),
            options: HookPoint::ALL.map(|one| when(one).to_owned()).to_vec(),
        };
        paper.acts(POINT, tr!("When"), row, |phone, input| {
            let ix = usize::try_from(input.number()).unwrap_or(0);
            if let (Some(layer), Some(point)) = (phone.top(), HookPoint::ALL.get(ix)) {
                layer.typed.insert(POINT.into(), point.as_str().to_owned());
            }
        });
        if !point.is_tool_point() {
            return;
        }
        let all = std::iter::once("").chain(TOOLS.map(|(id, _)| id));
        let all: Vec<&'static str> = all.collect();
        let name = |id: &str| match id {
            "" => tr!("Every tool").to_owned(),
            id => tool(id).to_owned(),
        };
        let row = Row::Choice {
            chosen: all.iter().position(|id| *id == chosen.unwrap_or_default()),
            options: all.iter().map(|id| name(id)).collect(),
        };
        paper.acts(TOOL, tr!("For"), row, move |phone, input| {
            let ix = usize::try_from(input.number()).unwrap_or(0);
            if let (Some(layer), Some(id)) = (phone.top(), all.get(ix)) {
                layer.typed.insert(TOOL.into(), (*id).to_owned());
            }
        });
    }

    fn send_form(&mut self, form: &Form) {
        let Some(layer) = &self.sheet else { return };
        let texts: Vec<String> = (0..form.blanks().len())
            .map(|ix| layer.typed(&ix.to_string()).to_owned())
            .collect();
        match form.orders(&texts, Self::hook_of(layer), &self.known) {
            Ok(orders) => self.submit(orders),
            Err((at, why)) => self.refuse(&at.to_string(), why),
        }
    }

    // Single fields

    /// One text to change, in a field with some room.
    pub(crate) fn write_text(
        &mut self,
        title: &str,
        text: &str,
        lines: u8,
        done: impl Fn(&mut Self, &str) + 'static,
    ) {
        let title = title.to_owned();
        let done = std::rc::Rc::new(done);
        let mut layer = Layer::new("text", move |_, layer| {
            let mut paper = Paper::new("text", title.clone());
            let text = layer.typed.get("text").cloned().unwrap_or_default();
            paper.field("text", title.clone(), text, "").tall(lines);
            let done = done.clone();
            paper.foot("done", tr!("Save"), Tone::Main, move |phone| {
                let text = phone.typed("text");
                phone.sheet = None;
                done(phone, &text);
            });
            Some(paper)
        });
        layer.typed.insert("text".into(), text.to_owned());
        self.sheet = Some(layer);
    }

    /// One key, never shown.
    pub(crate) fn write_secret(
        &mut self,
        title: &str,
        example: &str,
        missing: &'static str,
        order: impl Fn(Secret) -> Order + 'static,
    ) {
        let (title, example) = (title.to_owned(), example.to_owned());
        let order = std::rc::Rc::new(order);
        self.show_sheet("secret", move |_, layer| {
            let mut paper = Paper::new("secret", title.clone());
            let text = layer.typed.get("key").cloned().unwrap_or_default();
            paper
                .field("key", title.clone(), text, example.clone())
                .hidden();
            let order = order.clone();
            paper.foot("done", tr!("Save"), Tone::Main, move |phone| {
                let key = phone.typed("key");
                if key.is_empty() {
                    return phone.refuse("key", missing);
                }
                phone.submit(vec![order(Secret::new(key))]);
            });
            Some(paper)
        });
    }

    pub(crate) fn write_key(&mut self, provider: &str) {
        let provider = provider.to_owned();
        self.write_secret(
            tr!("API key"),
            tr!("Paste the key"),
            tr!("Paste a key first"),
            move |key| {
                Order::Job(Job::SaveKey {
                    provider: provider.clone(),
                    key,
                })
            },
        );
    }

    // Leaving

    /// Stops what waits for something outside the app: another device, a browser.
    pub(crate) fn stop_waiting(&mut self) {
        if self.known.pairing != Pairing::Idle {
            self.known.pairing = Pairing::Idle;
            self.job(Job::LeavePairing);
        }
        if matches!(self.known.start, Start::Checking(_) | Start::Asks { .. }) {
            self.known.start = Start::Idle;
            self.job(Job::LeaveModel);
        }
        if self.known.sign_in == SignIn::Waiting {
            self.known.sign_in = SignIn::Idle;
            self.job(Job::LeaveSignIn);
        }
    }

    /// Takes something away and offers to bring it back.
    pub(crate) fn take_away(
        &mut self,
        text: impl Into<String>,
        order: AppCommand,
        back: AppCommand,
    ) {
        self.command(order);
        self.say_with(text, tr!("Undo"), move |phone| phone.command(back.clone()));
    }
}
