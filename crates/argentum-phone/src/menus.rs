// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The lists that open from the message box and from a chat, the search and the side
//! question.

use std::path::PathBuf;

use argentum_view::{
    access::Mode,
    desk::{EXPLAIN, quoted},
    domain::{SessionId, drafts::draft_preview, summary_ask::SummaryPart},
    find::{Around, Deed as Does, Go, Row as Hit},
    jobs::Job,
    market::Kind,
    panel::holds,
    say,
    settings::{Place, find},
    takes::Takes,
    turn::Step,
};

use crate::{
    Layer, Phone, called, is_own, now_ms,
    page::{Paper, Row, Tone, Write},
    settings::page_icon,
    words::Piece,
};

/// More models than this are searched for, not looked through.
const LONG: usize = 8;

impl Phone {
    // The model

    pub(crate) fn models(&mut self) {
        self.desk.want_models();
        self.show_sheet("models", Self::models_page);
    }

    fn models_page(&self, layer: &Layer) -> Option<Paper> {
        let planner = self.planner();
        let title = if planner.is_some() {
            tr!("Model for plans")
        } else {
            tr!("Model")
        };
        let mut paper = Paper::new("models", title);
        let providers = self.desk.providers();
        if providers.iter().map(|one| one.models.len()).sum::<usize>() > LONG {
            paper.finds(tr!("Search"));
        }
        let wanted = layer.wanted();
        let next = self.next_model();
        let levels = next.map(|(profile, model)| {
            let now = self.desk.thinking_of(&profile, &model);
            (self.desk.levels_of(&profile, &model), now)
        });
        if let Some((levels, now)) =
            levels.filter(|(levels, _)| !levels.is_empty() && wanted.is_empty())
        {
            let row = Row::Choice {
                chosen: levels.iter().position(|level| *level == now),
                options: levels
                    .iter()
                    .map(|level| say::thinking(*level).to_owned())
                    .collect(),
            };
            paper.acts("level", tr!("Thinking"), row, move |phone, input| {
                let ix = usize::try_from(input.number()).unwrap_or(usize::MAX);
                if let Some(level) = levels.get(ix) {
                    phone.desk.choose_thinking(*level);
                }
            });
        }
        let mut found = false;
        for provider in providers {
            let fits = |text: &str| text.to_lowercase().contains(&wanted);
            let whole = fits(&provider.name);
            let mut models: Vec<_> = provider
                .models
                .into_iter()
                .filter(|model| whole || fits(&model.name) || fits(&model.id))
                .collect();
            if let Some(planner) = planner {
                for model in &mut models {
                    model.picked = planner.profile_id == provider.id && planner.model == model.id;
                }
            }
            models.sort_by_key(|model| !model.picked);
            let trouble = provider.trouble.filter(|_| whole);
            if models.is_empty() && trouble.is_none() {
                continue;
            }
            found = true;
            paper.section(provider.name.clone());
            if let Some(why) = trouble {
                paper.trouble(why);
            }
            for model in models {
                let free = model.free.then(|| tr!("Free").to_owned());
                let facts = free.into_iter().chain(model.window.map(holds));
                let facts = facts.collect::<Vec<_>>().join(", ");
                let name = self.desk.short_name(&provider.id, &model.id, false);
                let mark = self.desk.maker(&provider.id, &model.id);
                let (profile, id) = (provider.id.clone(), model.id.clone());
                paper
                    .open(
                        format!("{}/{}", provider.id, model.id),
                        name,
                        "",
                        move |phone| phone.choose_model(&profile, &id),
                    )
                    .at_once()
                    .note(facts)
                    .takes(Some(Takes::by(
                        &self.book,
                        &model.id,
                        model.inputs.as_deref(),
                    )))
                    .mark(mark.map_or("", |maker| maker.mark()))
                    .icon("server")
                    .chosen(model.picked);
            }
        }
        if !found {
            paper.section("").words(if wanted.is_empty() {
                tr!("No models yet")
            } else {
                tr!("Nothing found")
            });
        }
        if wanted.is_empty() {
            paper.section("").open("all", tr!("Models"), "", |phone| {
                phone.go(Place::Models);
            });
        }
        Some(paper)
    }

    fn choose_model(&mut self, provider: &str, model: &str) {
        if self.planner().is_some() {
            let own = self.desk.profile().is_some_and(|own| own.id == provider)
                && self.desk.model() == Some(model);
            let choice = (!own).then(|| argentum_view::known::choice(provider, model));
            let value = argentum_view::settings::Value::is(&choice.unwrap_or_default());
            if let Err(why) = self.set("models.plans", value) {
                self.say(why);
            }
            self.store();
        } else {
            self.desk.choose_model(provider, model);
        }
        self.sheet = None;
    }

    // What the agent may do

    pub(crate) fn modes(&mut self) {
        self.show_sheet("modes", |phone, _| {
            let now = phone.desk.mode()?;
            let mut paper = Paper::new("modes", tr!("Permissions"));
            let mut modes: Vec<Mode> = Mode::SCALE.to_vec();
            modes.extend((now == Mode::Custom).then_some(now));
            phone.mode_rows(&mut paper, &modes, now);
            paper.section("");
            phone.mode_rows(&mut paper, &Mode::MORE, now);
            paper
                .section("")
                .switch(
                    "plan-first",
                    tr!("Plan first"),
                    phone.desk.plans_first(),
                    |phone, on| phone.desk.plan_first(on),
                )
                .note(tr!("Changes nothing until you start the work"));
            Some(paper)
        });
    }

    pub(crate) fn mode_rows(&self, paper: &mut Paper, modes: &[Mode], now: Mode) {
        for mode in modes.iter().copied() {
            paper
                .open(mode.id(), mode.label(), "", move |phone| {
                    if mode != now {
                        phone.want_mode(mode);
                    }
                })
                .at_once()
                .note(mode.line())
                .chosen(mode == now);
        }
    }

    /// Asks first where a wrong choice would hurt.
    pub(crate) fn want_mode(&mut self, mode: Mode) {
        if mode.warning().is_empty() {
            self.choose_mode(mode);
        } else {
            self.ask(
                tr!("Turn on {label}?", label = mode.label()),
                mode.warning(),
                tr!("Turn on"),
                move |phone| phone.choose_mode(mode),
            );
        }
    }

    fn choose_mode(&mut self, mode: Mode) {
        self.sheet = None;
        self.desk.choose_mode(mode);
    }

    // What a message can carry

    pub(crate) fn add_menu(&mut self) {
        self.show_sheet("add", |phone, _| {
            let mut paper = Paper::new("add", tr!("Add files and more"));
            paper
                .open("files", tr!("Files"), "", |phone| {
                    phone.sheet = None;
                    phone.want(&serde_json::json!({ "kind": "files" }));
                })
                .at_once()
                .icon("paperclip");
            paper
                .open("photo", tr!("Images"), "", |phone| {
                    phone.sheet = None;
                    phone.want(&serde_json::json!({ "kind": "pictures" }));
                })
                .at_once()
                .icon("image");
            paper
                .open("skills", tr!("Skills"), "", |phone| {
                    phone.desk.want_skills();
                    phone.show_sheet("skills", Self::skills_page);
                })
                .icon("book-open");
            if phone.takes_goal() {
                paper
                    .open("goal", tr!("Goal"), "", Self::write_goal)
                    .at_once()
                    .icon("target");
            }
            if phone.desk.can_ask_aside() {
                paper
                    .open("aside", tr!("Side question"), "", |phone| {
                        phone.open_aside(None);
                    })
                    .at_once()
                    .icon("message-circle-question");
            }
            if !phone.desk.compose.earlier().is_empty() {
                paper
                    .open("earlier", tr!("Earlier drafts"), "", |phone| {
                        phone.show_sheet("earlier", Self::earlier_page);
                    })
                    .icon("clock");
            }
            Some(paper)
        });
    }

    fn skills_page(&self, layer: &Layer) -> Option<Paper> {
        let mut paper = Paper::new("skills", tr!("Skills"));
        let all = self.desk.skills();
        if all.len() > LONG {
            paper.finds(tr!("Search"));
        }
        let wanted = layer.wanted();
        let fits = |text: &str| text.to_lowercase().contains(&wanted);
        let mut any = false;
        for skill in all.iter().filter(|one| fits(&one.name) || fits(&one.about)) {
            any = true;
            let name = skill.name.clone();
            paper
                .open(format!("skill:{name}"), name.clone(), "", move |phone| {
                    phone.choose_skill(&name)
                })
                .at_once()
                .note(skill.about.clone());
        }
        if !any {
            paper.words(if all.is_empty() {
                tr!("No skills yet")
            } else {
                tr!("Nothing found")
            });
        }
        paper
            .section("")
            .open("more", tr!("Get skills"), "", |phone| {
                phone.market(Some(crate::market::At::Kind(Kind::Skill)));
            })
            .icon("boxes");
        Some(paper)
    }

    fn earlier_page(&self, _: &Layer) -> Option<Paper> {
        let texts = self.desk.compose.earlier();
        if texts.is_empty() {
            return None;
        }
        let mut paper = Paper::new("earlier", tr!("Earlier drafts"));
        for (ix, text) in texts.iter().enumerate() {
            paper.open(
                format!("earlier:{ix}"),
                draft_preview(text),
                "",
                move |phone| {
                    phone.desk.compose.use_earlier(ix);
                    phone.sheet = None;
                    phone.draft_written();
                },
            );
        }
        Some(paper)
    }

    // The app and its folders

    /// What does not belong to one chat.
    pub(crate) fn app_menu(&mut self) {
        self.show_sheet("app", |_, _| {
            let mut paper = Paper::new("app", tr!("Argentum"));
            for (id, label, icon) in [
                ("search", tr!("Search"), "search"),
                ("market", tr!("Marketplace"), "boxes"),
                ("settings", tr!("Settings"), "settings"),
                ("folder", tr!("Open another folder"), "folder"),
            ] {
                paper
                    .open(id, label, "", move |phone| {
                        phone.sheet = None;
                        phone.show(id);
                    })
                    .at_once()
                    .icon(icon);
            }
            Some(paper)
        });
    }

    /// The folders to work in, for a new chat.
    pub(crate) fn folder_menu(&mut self) {
        self.show_sheet("folders", |phone, _| {
            let home = phone.desk.is_home();
            let title = if home {
                tr!("Work in")
            } else {
                tr!("New chat in")
            };
            let mut paper = Paper::new("folders", title);
            for path in phone.desk.folders() {
                let folder = PathBuf::from(&path);
                let name = phone.desk.folder_name(&path);
                let name = called(&name, &folder).to_owned();
                // Where the app keeps its own things says nothing to anyone.
                let note = if is_own(&folder) { "" } else { &path };
                let chosen = home && phone.desk.is_open_folder(&path);
                paper
                    .open(format!("open:{path}"), name, "", move |phone| {
                        phone.sheet = None;
                        if !chosen {
                            phone.new_in(folder.clone());
                        }
                    })
                    .at_once()
                    .note(note)
                    .icon("folder")
                    .chosen(chosen);
            }
            paper
                .section("")
                .open("folder", tr!("Open another folder"), "", |phone| {
                    phone.sheet = None;
                    phone.show("folder");
                })
                .at_once()
                .icon("plus");
            Some(paper)
        });
    }

    // A chat

    pub(crate) fn chat_menu(&mut self, chat: SessionId) {
        self.show_sheet("chat", move |phone, _| {
            let row = phone.desk.row(chat)?;
            let (pinned, archived) = (row.pinned, row.archived);
            let mut paper = Paper::new("chat", row.name());
            paper
                .open("rename", tr!("Rename"), "", move |phone| {
                    phone.rename(chat);
                })
                .at_once()
                .icon("pencil");
            if !archived {
                let label = if pinned { tr!("Unpin") } else { tr!("Pin") };
                paper
                    .open("pin", label, "", move |phone| {
                        phone.sheet = None;
                        phone.desk.pin(chat, !pinned);
                    })
                    .at_once()
                    .icon("pin");
            }
            let open = phone.desk.open() == Some(chat);
            if open && phone.desk.can_recap() {
                paper
                    .open("recap", tr!("Recap"), "", |phone| {
                        phone.sheet = None;
                        phone.desk.ask_recap();
                    })
                    .at_once()
                    .icon("align-left");
            }
            if phone.desk.can_continue_chat(chat) {
                paper
                    .open("goes-on", tr!("Continue in a new chat"), "", move |phone| {
                        phone.close_all();
                        phone.desk.continue_chat(chat);
                    })
                    .at_once()
                    .icon("git-fork");
            }
            paper
                .open("export", tr!("Export"), "", move |phone| {
                    phone.sheet = None;
                    phone.export(chat);
                })
                .at_once()
                .icon("download");
            let (label, icon) = if archived {
                (tr!("Bring back"), "undo")
            } else {
                (tr!("Archive"), "archive")
            };
            paper
                .open("archive", label, "", move |phone| {
                    phone.sheet = None;
                    phone.desk.archive(chat, !archived);
                    if !archived {
                        phone.say_with(tr!("Archived"), tr!("Undo"), move |phone| {
                            phone.desk.archive(chat, false);
                        });
                    }
                })
                .at_once()
                .icon(icon);
            Some(paper)
        });
    }

    fn rename(&mut self, chat: SessionId) {
        let name = self.desk.row(chat).map(|row| row.name().to_owned());
        let mut layer = Layer::new("rename", move |phone, layer| {
            phone.desk.row(chat)?;
            let mut paper = Paper::new("rename", tr!("Rename"));
            let text = layer.typed("name").to_owned();
            let empty = text.is_empty();
            paper.field("name", tr!("Name of the chat"), text, tr!("Name"));
            if !empty {
                paper.foot("done", tr!("Rename"), Tone::Main, move |phone| {
                    let name = phone.typed("name");
                    phone.sheet = None;
                    phone.desk.rename(chat, &name);
                });
            }
            Some(paper)
        });
        layer.typed.insert("name".into(), name.unwrap_or_default());
        self.sheet = Some(layer);
    }

    /// Writes the chat into the app's own folder. The screen then offers to share it.
    fn export(&mut self, chat: SessionId) {
        let name = self.desk.file_name(chat);
        let folder = self.system.exports.clone();
        if let Err(why) = std::fs::create_dir_all(&folder) {
            return self.say(why.to_string());
        }
        let mut path = folder.join(name);
        path.set_extension("json");
        self.job(Job::Export { chat, path });
    }

    // The search

    pub(crate) fn search_page(&mut self) {
        self.desk.want_skills();
        self.page("search", |phone, layer| {
            let mut paper = Paper::new("search", tr!("Search"));
            paper.finds(tr!("Search"));
            let groups = Around {
                desk: &phone.desk,
                book: &phone.book,
                shelf: &phone.shelf,
                listens: phone.voice.listens(),
                now: now_ms(),
                offset: phone.offset(),
            }
            .find(&layer.find);
            let mut count = 0;
            for group in groups {
                paper.section(group.title);
                for row in group.rows {
                    // There is no sidebar that stays.
                    if row.go == Go::Do(Does::Sidebar) {
                        continue;
                    }
                    count += 1;
                    phone.hit(&mut paper, count, row);
                }
            }
            if count == 0 {
                paper.section("").words(tr!("Nothing found"));
            }
            Some(paper)
        });
    }

    fn hit(&self, paper: &mut Paper, number: usize, row: Hit) {
        let icon = match &row.go {
            Go::Chat(_) => "message-circle",
            Go::Do(deed) => deed.icon(),
            Go::Page(place) => page_icon(place.page()),
            Go::Setting(id) => {
                let page = find(id).map(|one| one.place.page());
                page.map_or("settings", page_icon)
            }
            Go::Item(id) => self.shelf.find(id).map_or("boxes", |item| &item.mark),
            Go::Project(_) => "folder",
            Go::Skill(_) => "book-open",
        }
        .to_owned();
        let go = row.go;
        let note = row.note.replace('\n', " ");
        // Of a chat it is the time, which stands at the end as in the list of chats.
        let (time, note) = match go {
            Go::Chat(_) if !row.quotes => (note, String::new()),
            _ => (String::new(), note),
        };
        paper
            .open(format!("hit:{number}"), row.name, time, move |phone| {
                phone.go_to(&go);
            })
            .at_once()
            .note(note)
            .icon(&icon);
    }

    fn go_to(&mut self, go: &Go) {
        // The search stays under a page of the settings, so a step back returns to it.
        match go {
            Go::Chat(chat) => self.show_any_chat(*chat),
            Go::Do(deed) => self.do_deed(*deed),
            Go::Page(place) => self.go(*place),
            Go::Setting(id) => self.show_setting(id),
            Go::Item(id) => self.market(Some(crate::market::At::Item(id.clone().into()))),
            Go::Project(folder) => self.open_project(folder.into()),
            Go::Skill(name) => {
                self.close_all();
                self.choose_skill(name);
            }
        }
    }

    fn do_deed(&mut self, deed: Does) {
        let over = matches!(
            deed,
            Does::Market | Does::Settings | Does::Update | Does::Report | Does::Folder
        );
        if !over {
            self.close_all();
        }
        match deed {
            Does::NewChat => self.new_chat(),
            Does::Attach => self.add_menu(),
            Does::Model => self.models(),
            Does::Permissions => self.modes(),
            Does::Dictate => self.dictate(),
            Does::Goal => self.write_goal(),
            Does::Plan => self.desk.plan_first(!self.desk.plans_first()),
            Does::Panel(tab) => self.show_panel(Some(tab)),
            Does::Recap => self.desk.ask_recap(),
            Does::SumUp => self.ask_to_sum(SummaryPart::Older),
            Does::GoOn => {
                if let Some(chat) = self.desk.open() {
                    self.desk.continue_chat(chat);
                }
            }
            Does::Aside => self.open_aside(None),
            Does::Export => {
                if let Some(chat) = self.desk.open() {
                    self.export(chat);
                }
            }
            Does::Report => self.report_issue(),
            Does::Folder => self.want(&serde_json::json!({ "kind": "folder" })),
            Does::Sidebar => {}
            Does::Market => self.market(None),
            Does::Settings => self.settings_list(),
            Does::Update => {
                self.go(Place::About);
                self.job(Job::CheckUpdate);
            }
        }
    }

    pub(crate) fn report_issue(&self) {
        self.open_address(&argentum_platform::issue_report_url(
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
        ));
    }

    // The side question

    pub(crate) fn open_aside(&mut self, quote: Option<&str>) {
        if !self.desk.open_aside(quote) {
            return;
        }
        self.pages.retain(|page| page.name != "aside");
        self.page("aside", |phone, layer| {
            let talk = phone.desk.aside()?;
            let mut paper = Paper::new("aside", tr!("Side question"));
            for (ix, (turn, _)) in talk.turns().iter().enumerate() {
                paper.section("");
                let row = Row::Words {
                    bad: false,
                    exact: false,
                };
                paper
                    .row(format!("asked:{ix}"), turn.prompt.clone(), row)
                    .tone("strong");
                let said = turn.answer().and_then(|at| match &turn.steps()[at].1 {
                    Step::Said { text, .. } => Some(turn.read(text)),
                    _ => None,
                });
                for block in argentum_view::markdown::blocks(said.unwrap_or_default()) {
                    paper.piece(Piece::from(&block));
                }
                if let Some(problem) = &turn.problem {
                    paper.trouble(problem.text.clone()).press(
                        "again",
                        tr!("Try again"),
                        Tone::Plain,
                        |phone| phone.desk.ask_aside_again(now_ms()),
                    );
                } else if turn.is_live() && said.is_none_or(str::is_empty) {
                    paper.waits();
                }
            }
            let asked = talk.turns().len();
            if let Some(quote) = talk.quote() {
                let line = quote.lines().map(str::trim).find(|line| !line.is_empty());
                paper
                    .section("")
                    .words(line.unwrap_or_default())
                    .icon("text-quote")
                    .press(
                        "drop",
                        tr!("Ask about the whole chat"),
                        Tone::Quiet,
                        |phone| {
                            phone.desk.drop_aside_quote();
                        },
                    )
                    .with_icon("x");
            } else if asked == 0 {
                paper
                    .section("")
                    .words(tr!("It reads this chat but does not become part of it"));
            }
            let hint = match (talk.quote(), asked) {
                (Some(_), _) => say::look(EXPLAIN),
                (None, 0) => tr!("Ask about this chat"),
                (None, _) => tr!("Ask more"),
            };
            paper.writes(
                Write {
                    turned: asked,
                    hint: hint.to_owned(),
                    works: talk.works(),
                    ready: talk.quote().is_some() || !layer.typed("write").is_empty(),
                },
                |phone| {
                    let text = phone.typed("write");
                    match phone.desk.ask_aside(&text, now_ms()) {
                        Ok(()) => {
                            if let Some(layer) = phone.top() {
                                layer.typed.clear();
                            }
                        }
                        Err("") => {}
                        Err(why) => phone.say(why),
                    }
                },
                |phone| phone.desk.stop_aside(now_ms()),
            );
            Some(paper)
        });
    }

    /// Puts a quote of an answer before what is written next.
    pub(crate) fn quote(&mut self, text: &str) {
        self.put_words(&format!("{}\n", quoted(text)));
    }
}
