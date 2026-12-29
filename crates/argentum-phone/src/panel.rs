// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What stands beside a chat on a computer: its work, its files, its context, a web page
//! and widgets. On a phone it is a page of its own, with a tab for each.

use argentum_view::{
    compose::Raw,
    desk::{Back, Earlier, READER, Taken},
    domain::{
        AppCommand, FileChangeKind, GitFileStatus, RunId, session_work::PutBack,
        widgets::WidgetPlace,
    },
    panel::{
        Bar, Changed, Filled, Pace, Part, Sort, Tab, bars, only_lines, pace, short, status_word,
        time, total,
    },
    say,
    settings::Place,
    turn::{Outcome, Problem, Step},
};

use crate::{
    Layer, Phone, look, name_of,
    page::{Column, Last, Paper, Row, Share, Tone},
    words::{Piece, code_piece},
};

/// The page that holds the tabs.
pub const PANEL: &str = "panel";
/// So many steps of a run are shown before the earlier ones are asked for.
const STEPS: usize = 60;
/// So many messages are listed by their size before the rest is asked for.
const FEW: usize = 5;
/// Longer texts open on a page of their own.
const LINES: usize = 240;

const fn color_of(sort: Sort) -> &'static str {
    match sort {
        Sort::Model => "silver",
        Sort::Reading => look::PARTS[0],
        Sort::Editing => look::PARTS[1],
        Sort::Commands => look::PARTS[2],
        Sort::Other => "text-3",
        Sort::Waiting => look::PARTS[3],
    }
}

const fn color_in(part: Part) -> &'static str {
    match part {
        Part::Summary => "silver",
        Part::Chat => look::PARTS[0],
        Part::Tools => look::PARTS[2],
        Part::Instructions => look::PARTS[3],
    }
}

fn thousandths(part: u64, whole: u64) -> u32 {
    let part = part.saturating_mul(1000) / whole.max(1);
    u32::try_from(part.min(1000)).unwrap_or(1000)
}

/// How many lines a change added and took away.
fn counts(added: u32, removed: u32) -> String {
    match (added, removed) {
        (0, 0) => String::new(),
        (added, 0) => format!("+{added}"),
        (0, removed) => format!("-{removed}"),
        (added, removed) => format!("+{added} -{removed}"),
    }
}

/// The question whether files go back to what they were: its title, the yes and the no.
pub fn asks_back(files: &[Earlier]) -> (String, &'static str, &'static str) {
    let title = match files {
        [file] => tr!(
            "Restore {name} to before these changes?",
            name = name_of(&file.path)
        ),
        files => count!(
            files.len(),
            "Restore {n} file to before these changes?",
            "Restore {n} files to before these changes?"
        ),
    };
    match files {
        [_] => (title, tr!("Restore file"), tr!("Keep it")),
        _ => (title, tr!("Restore files"), tr!("Keep them")),
    }
}

/// What a file loses when it goes back.
pub fn loses(file: &Earlier) -> &'static str {
    match (&file.what, file.removes, file.later) {
        (_, true, _) => tr!("Will be removed"),
        (PutBack::Interrupted(_), ..) | (_, _, true) => tr!("Later edits go too"),
        _ => "",
    }
}

impl Phone {
    pub(crate) fn tabs(&self) -> Vec<Tab> {
        let home = self.desk.is_home();
        let there = |tab: &Tab| match tab {
            Tab::Work | Tab::Context if home => false,
            Tab::Reader => self.book.has_module(READER),
            Tab::Widgets => self.has_widgets_in_panel(),
            tab => tab.shown_by().iter().any(|id| self.is_shown(id)),
        };
        Tab::ALL.into_iter().filter(there).collect()
    }

    /// The tab that is open, or the first one there is.
    fn tab(&self, tabs: &[Tab]) -> Option<Tab> {
        let open = self.desk.side().tab().filter(|tab| tabs.contains(tab));
        open.or_else(|| tabs.first().copied())
    }

    pub(crate) fn show_panel(&mut self, tab: Option<Tab>) {
        let tabs = self.tabs();
        let tab = tab.unwrap_or_else(|| self.desk.last_tab());
        let tab = if tabs.contains(&tab) {
            Some(tab)
        } else {
            tabs.first().copied()
        };
        let Some(tab) = tab else {
            // Every tab is off. This is where they are turned on.
            return self.go(Place::Shown);
        };
        self.desk.show_side(Some(tab));
        if self.pages.last().is_some_and(|page| page.name == PANEL) {
            if let Some(page) = self.pages.last_mut() {
                page.find.clear();
            }
            return;
        }
        self.pages.retain(|page| page.name != PANEL);
        self.page(PANEL, Self::panel);
    }

    fn panel(&self, layer: &Layer) -> Option<Paper> {
        let tabs = self.tabs();
        let tab = self.tab(&tabs)?;
        let title = if self.desk.is_home() {
            self.desk.project().map_or("", |project| &project.name)
        } else {
            self.desk.title()
        };
        let mut paper = Paper::new(PANEL, title);
        if tabs.len() > 1 {
            let row = Row::Choice {
                chosen: tabs.iter().position(|one| *one == tab),
                options: tabs.iter().map(|tab| tab.label().to_owned()).collect(),
            };
            paper.section("").acts("tab", "", row, move |phone, input| {
                let ix = usize::try_from(input.number()).unwrap_or(usize::MAX);
                if let Some(tab) = tabs.get(ix) {
                    phone.show_panel(Some(*tab));
                }
            });
        }
        match tab {
            Tab::Work => self.work(&mut paper, layer),
            Tab::Changes => self.changes(&mut paper, layer),
            Tab::Files => self.files(&mut paper),
            Tab::Context => self.context(&mut paper, layer),
            Tab::Reader => self.reader(&mut paper, layer),
            Tab::Widgets => self.panel_widgets(&mut paper),
        }
        Some(paper)
    }

    fn problem(&self, paper: &mut Paper, problem: &Problem) {
        let row = paper.trouble(&problem.text);
        if let Some(act) = problem.act {
            row.press("help", act.label(), Tone::Plain, move |phone| {
                phone.help(act, None);
            });
        }
    }

    // The work of a run

    fn work(&self, paper: &mut Paper, layer: &Layer) {
        let plan = self.is_shown("shown.plan") && !self.desk.plan().is_empty();
        if plan {
            paper.section(tr!("Plan"));
            self.plan_steps(paper);
        }
        let work = match self.desk.side().work() {
            None => return paper.section("").waits(),
            Some(Err(problem)) => {
                paper.section("");
                return self.problem(paper, problem);
            }
            Some(Ok(work)) => work,
        };
        let Some(pace) = pace(work, self.desk.side().run()) else {
            if !plan {
                paper.section("").words(tr!("No work in this chat yet"));
            }
            return;
        };
        let near = |at: usize| work.runs.get(at).map(|run| run.run_id);
        let before = pace.place.checked_sub(2).and_then(near);
        let after = near(pace.place);
        run_time(paper, &pace, before, after);
        if pace.pieces.is_empty() {
            return;
        }
        paper.section(tr!("Steps"));
        let more = pace.pieces.len().saturating_sub(STEPS);
        let hidden = if layer.is_open("steps") { 0 } else { more };
        if hidden > 0 {
            let label = tr!("Show {hidden} earlier", hidden);
            paper.open("steps", label, "", |phone| phone.unfold("steps"));
        }
        for (ix, piece) in pace.pieces.iter().enumerate().skip(hidden) {
            let (shown, tone) = match piece.outcome {
                Outcome::Running => (tr!("Working").to_owned(), "strong"),
                Outcome::Failed => (tr!("Failed, {time}", time = time(piece.ms)), "danger"),
                _ => (time(piece.ms), ""),
            };
            let row = Row::Step {
                shown,
                from: (piece.from * 1000.) as u32,
                width: (piece.width * 1000.) as u32,
                color: color_of(piece.sort),
            };
            paper
                .row(format!("piece:{ix}"), &piece.name, row)
                .tone(tone);
        }
    }

    // The files that were changed

    fn changes(&self, paper: &mut Paper, layer: &Layer) {
        self.cut_off(paper);
        let files = self.desk.changed_files();
        let own = self.is_shown("shown.changes") && !self.desk.is_home();
        if own && !files.is_empty() {
            paper.section(tr!("This chat"));
            for file in &files {
                self.changed_file(paper, layer, file);
            }
            if files.len() > 1 && self.desk.can_put_back() {
                paper.open("restore all", tr!("Restore all"), "", |phone| {
                    let files = phone.desk.changed_files();
                    let files = files.iter().map(|file| phone.desk.earlier(file));
                    let files = files.collect();
                    phone.desk.put_back(files);
                });
            }
        } else if own {
            paper.section("").words(tr!("This chat changed no files"));
        }
        if self.is_shown("shown.git") {
            self.git(paper, layer);
        }
    }

    fn changed_file(&self, paper: &mut Paper, layer: &Layer, file: &Changed) {
        let group = format!("changed {}", file.path);
        let open = layer.is_open(&group);
        let word = match file.kind {
            FileChangeKind::Added => tr!("New"),
            FileChangeKind::Deleted => tr!("Removed"),
            FileChangeKind::Modified => "",
        };
        let opens = file.clone();
        let shown = counts(file.added, file.removed);
        file_row(paper, &group, &file.path, shown, move |phone, group| {
            phone.unfold(group);
            phone.desk.want_changed(&opens);
        })
        .state(word)
        .folds(open);
        if !open {
            return;
        }
        let lines = self.desk.side().lines(file);
        self.lines(paper, &file.path, lines);
        let gone = file.kind == FileChangeKind::Deleted;
        let shows = !gone && self.is_shown("shown.files");
        let can = self.desk.can_put_back();
        if !can && !shows {
            return;
        }
        let name = name_of(&file.path).to_owned();
        let mut row = paper.row(
            format!("{group}:acts"),
            "",
            Row::Buttons { all: Vec::new() },
        );
        if can {
            let back = file.clone();
            row = row
                .press(
                    format!("{group}:back"),
                    tr!("Restore"),
                    Tone::Plain,
                    move |phone| {
                        let earlier = phone.desk.earlier(&back);
                        phone.desk.put_back(vec![earlier]);
                    },
                )
                .about(tr!("Restore {name}", name));
        }
        if shows {
            let path = file.path.clone();
            row.press(
                format!("{group}:show"),
                tr!("Show file"),
                Tone::Plain,
                move |phone| phone.view_file(&path),
            )
            .about(tr!("Show {name}", name));
        }
    }

    /// The lines of a difference. A long one opens on a page of its own.
    fn lines(&self, paper: &mut Paper, path: &str, lines: Option<&Result<String, String>>) {
        match lines {
            None => paper.waits(),
            Some(Err(why)) => drop(paper.trouble(why)),
            Some(Ok(lines)) => {
                let text = only_lines(lines);
                let count = text.lines().count();
                let start: usize = text.split_inclusive('\n').take(LINES).map(str::len).sum();
                paper.piece(bare(code_piece("diff", &text[..start])));
                if count > LINES {
                    let (name, text) = (name_of(path).to_owned(), text.to_owned());
                    let id = format!("all of {path}");
                    paper.open(id, tr!("Show all {count} lines", count), "", move |phone| {
                        phone.view_text(&name, "diff", &text);
                    });
                }
            }
        }
    }

    /// Changes the app was in the middle of when it was stopped.
    fn cut_off(&self, paper: &mut Paper) {
        let all = self.desk.side().cut_off();
        if all.is_empty() {
            return;
        }
        paper.section(tr!("Interrupted changes"));
        for one in all {
            let id = one.operation_id;
            let name = name_of(&one.relative_path).to_owned();
            let mut row = paper
                .row(format!("cut {id}"), &name, Row::Buttons { all: Vec::new() })
                .note(folder_of(&one.relative_path))
                .press(
                    format!("cut {id}:check"),
                    tr!("Check again"),
                    Tone::Quiet,
                    move |phone| phone.desk.check_cut_off(id),
                )
                .with_icon("refresh");
            if self.desk.can_put_back() {
                let earlier = Earlier::from(one);
                row = row.press(
                    format!("cut {id}:back"),
                    tr!("Restore"),
                    Tone::Plain,
                    move |phone| phone.desk.put_back(vec![earlier.clone()]),
                );
                row.about(tr!("Restore {name}", name));
            }
        }
    }

    fn git(&self, paper: &mut Paper, layer: &Layer) {
        let files: &[GitFileStatus] = match self.desk.git_files() {
            Ok(files) => files,
            Err(None) => return,
            Err(Some(why)) => {
                paper.section(tr!("Git")).trouble(why);
                return;
            }
        };
        paper.section(tr!("Not committed"));
        if files.is_empty() {
            paper.words(tr!("Everything is committed"));
        }
        for file in files {
            let group = format!("git {}", file.path);
            let open = layer.is_open(&group);
            let path = file.path.clone();
            let word = status_word(&file.status).unwrap_or_default();
            file_row(
                paper,
                &group,
                &file.path,
                word.into(),
                move |phone, group| {
                    phone.unfold(group);
                    phone.desk.want_git(&path);
                },
            )
            .folds(open);
            if open {
                self.lines(paper, &file.path, self.desk.side().git_lines(&file.path));
            }
        }
        paper
            .open("git again", tr!("Read again"), "", |phone| {
                phone.desk.look(AppCommand::RefreshGitStatus);
            })
            .icon("refresh");
    }

    /// Shows the files a run changed, with their lines.
    pub(crate) fn review(&mut self, run: RunId) {
        let of_run: Vec<String> = self
            .desk
            .changed_by(run)
            .into_iter()
            .map(|file| file.path)
            .collect();
        if !self.is_shown("shown.changes") {
            self.turn_on("shown.changes");
        }
        self.show_panel(Some(Tab::Changes));
        for file in self.desk.changed_files() {
            if of_run.contains(&file.path) {
                self.desk.want_changed(&file);
            }
        }
        if let Some(page) = self.pages.last_mut() {
            page.unfolded = of_run
                .iter()
                .map(|path| format!("changed {path}"))
                .collect();
        }
    }

    /// A question about files that go back would lie under an open page, so it comes to
    /// the front there.
    pub(crate) fn follow_back(&mut self) {
        let asked = self.asks.is_some() || self.pages.is_empty();
        let Some(Back::Asks(files)) = self.desk.side().back().filter(|_| !asked) else {
            return;
        };
        let (title, yes, no) = asks_back(files);
        let facts = files
            .iter()
            .map(|file| (file.path.clone(), loses(file).to_owned()));
        let facts = facts.collect();
        self.ask(title, "", yes, |phone| phone.desk.answer_back(true));
        self.with_facts(facts);
        self.leave_with(|phone| phone.desk.answer_back(false));
        if let Some(asked) = &mut self.asks {
            no.clone_into(&mut asked.no);
        }
    }

    // The files of the project

    fn files(&self, paper: &mut Paper) {
        paper.finds(tr!("Find a file"));
        let side = self.desk.side();
        match side.found() {
            Some(found) => {
                paper.section("");
                if found.files.is_empty() {
                    paper.words(tr!("No file has this in its name"));
                }
                for path in &found.files {
                    let opens = path.clone();
                    file_row(
                        paper,
                        &format!("file {path}"),
                        path,
                        String::new(),
                        move |phone, _| {
                            phone.view_file(&opens);
                        },
                    );
                }
                if found.more {
                    paper.words(tr!("More files match")).tone("quiet");
                }
            }
            None if self.desk.folder().is_none() && self.desk.project().is_some() => {
                let gone = tr!("The folder was removed. The next message makes it again");
                paper.section("").words(gone);
            }
            None if side.folder("").is_none() => paper.section("").waits(),
            None => {
                paper.section("");
                let leaves = self.desk.leaves();
                if leaves.is_empty() {
                    paper.words(tr!("This folder is empty"));
                }
                for leaf in leaves {
                    if leaf.more {
                        paper.words(leaf.name).tone("quiet").deep(leaf.depth);
                        continue;
                    }
                    let (path, folder, open) = (leaf.path.clone(), leaf.folder, leaf.open);
                    let row = paper.open(format!("file {path}"), &leaf.name, "", move |phone| {
                        if folder {
                            phone.desk.unfold(&path, !open);
                        } else {
                            phone.view_file(&path);
                        }
                    });
                    let row = row
                        .icon(if folder { "folder" } else { "file" })
                        .state(if leaf.changed { tr!("Changed") } else { "" })
                        .tone(if leaf.changed { "strong" } else { "" })
                        .deep(leaf.depth);
                    if folder {
                        row.folds(open);
                    }
                }
            }
        }
    }

    /// Opens a file of the project on a page of its own.
    pub(crate) fn view_file(&mut self, path: &str) {
        self.desk.look_into(Some(path));
        let path = path.to_owned();
        self.page("viewed", move |phone, _| {
            let file = phone.desk.side().file().filter(|file| file.path == path)?;
            let mut paper = Paper::new(format!("viewed:{path}"), name_of(&path));
            folder_of(&path).clone_into(&mut paper.page.about);
            match &file.text {
                None => paper.waits(),
                Some(Err(why)) => drop(paper.trouble(why)),
                Some(Ok(text)) if text.is_empty() => {
                    paper.words(tr!("This file is empty"));
                }
                Some(Ok(text)) => {
                    paper.piece(numbered(code_piece(ending(&path), text)));
                    let text = text.to_string();
                    paper.foot("copy", tr!("Copy text"), Tone::Quiet, move |phone| {
                        phone.copy(&text);
                    });
                }
            }
            if let Some(whole) = phone.desk.folder().map(|folder| folder.join(&path)) {
                paper.foot("add", tr!("Add to message"), Tone::Plain, move |phone| {
                    phone.close_all();
                    phone.attach(vec![Raw::File(whole.clone())]);
                });
            }
            Some(paper)
        });
    }

    fn view_text(&mut self, name: &str, lang: &'static str, text: &str) {
        let (name, text) = (name.to_owned(), text.to_owned());
        self.page("text", move |_, _| {
            let mut paper = Paper::new("text", &name);
            paper.piece(code_piece(lang, &text));
            let copied = text.clone();
            paper.foot("copy", tr!("Copy text"), Tone::Quiet, move |phone| {
                phone.copy(&copied);
            });
            Some(paper)
        });
    }

    // What the model has to read

    fn context(&self, paper: &mut Paper, layer: &Layer) {
        paper.section("");
        match self.desk.filled() {
            None => paper.waits(),
            Some(Err(problem)) => self.problem(paper, problem),
            Some(Ok(filled)) => self.filled(paper, &filled),
        }
        self.messages(paper, layer);
        if self.is_shown("shown.requests") {
            let work = self.desk.side().work().and_then(|work| work.as_ref().ok());
            let bars = work.map(|work| bars(&work.requests)).unwrap_or_default();
            self.requests(paper, &bars);
        }
        if self.is_shown("shown.usage") {
            self.used_here(paper);
        }
    }

    fn filled(&self, paper: &mut Paper, filled: &Filled) {
        let words = tr!(
            "{used} of {most} tokens",
            used = short(filled.used),
            most = short(filled.window)
        );
        let figure = Row::Figure {
            value: format!("{}%", filled.percent()),
        };
        paper.row("context", tr!("Context"), figure).note(words);
        let parts = filled.parts.iter().map(|(part, tokens)| Share {
            label: part.label().to_owned(),
            shown: short(*tokens),
            part: thousandths(*tokens, filled.window),
            color: color_in(*part),
        });
        let all = parts.collect();
        paper.row("context parts", "", Row::Shares { all });
        if filled.left_out > 0 {
            paper.words(count!(
                filled.left_out,
                "{n} older message no longer fits",
                "{n} older messages no longer fit"
            ));
        }
        if self.desk.is_summing() {
            paper.words(tr!("Summarizing"));
        } else if !self.live() {
            paper.open("sum up", tr!("Summarize now"), "", |phone| {
                phone.desk.sum_up();
            });
        }
    }

    /// What each message takes. One that is left out is not read by the model.
    fn messages(&self, paper: &mut Paper, layer: &Layer) {
        let all = self.desk.sizes();
        let read = all.iter().filter(|one| !one.left_out).count();
        let shows = if layer.is_open("messages") { read } else { FEW };
        paper.section(tr!("Messages"));
        for (_, one) in all
            .iter()
            .enumerate()
            .filter(|(at, one)| one.left_out || *at < shows)
        {
            self.message(paper, one);
        }
        let hidden = read.saturating_sub(shows);
        if hidden > 0 {
            let label = tr!("Show {hidden} more", hidden);
            paper.open("messages", label, "", |phone| phone.unfold("messages"));
        }
    }

    fn message(&self, paper: &mut Paper, one: &Taken) {
        let (ix, left_out) = (one.ix, one.left_out);
        let (Some(turn), Some(entry)) = (self.desk.turn(ix), self.desk.entries().get(ix)) else {
            return;
        };
        let text = match turn.own {
            Some(own) => own.label().to_owned(),
            None => turn.prompt.lines().next().unwrap_or_default().to_owned(),
        };
        let shown = if left_out {
            tr!("Left out").to_owned()
        } else {
            short(one.tokens)
        };
        let run = entry.run;
        let row = paper
            .open(format!("takes {run}"), &text, shown, move |phone| {
                phone.close_all();
                phone.want(&serde_json::json!({ "kind": "message", "run": run }));
            })
            .tone(if left_out { "quiet" } else { "" });
        if self.desk.can_leave_out(ix) {
            let (icon, label) = if left_out {
                ("eye-off", tr!("Include {text}", text))
            } else {
                ("eye", tr!("Leave out {text}", text))
            };
            row.press(format!("reads {run}"), label, Tone::Quiet, move |phone| {
                phone.desk.leave_out(ix, !left_out);
            })
            .with_icon(icon);
        }
    }

    fn requests(&self, paper: &mut Paper, bars: &[Bar]) {
        if bars.is_empty() {
            return;
        }
        let profile = self.desk.profile().map(|profile| profile.id.clone());
        let profile = profile.unwrap_or_default();
        let columns = bars.iter().enumerate().map(|(ix, one)| {
            let who = match one.purpose() {
                Some(purpose) => purpose.to_owned(),
                None => self.desk.name(&profile, &one.model),
            };
            let mut facts = vec![
                format!("{} {}", tr!("New"), short(one.new)),
                format!("{} {}", tr!("From cache"), short(one.cached)),
                format!("{} {}", tr!("Written"), short(one.written)),
            ];
            facts.extend(one.ms.map(time));
            facts.extend(one.speed().map(|speed| tr!("{speed} tokens/s", speed)));
            let cached = (one.cached_height * 1000.) as u32;
            Column {
                label: tr!(
                    "{at} of {count}, {who}",
                    at = ix + 1,
                    count = bars.len(),
                    who
                ),
                about: facts.join(", "),
                height: ((one.new_height * 1000.) as u32)
                    .saturating_add(cached)
                    .min(1000),
                second: cached,
            }
        });
        let row = Row::Chart {
            columns: columns.collect(),
            line: false,
        };
        paper.section(tr!("Requests")).row("requests", "", row);
    }

    fn used_here(&self, paper: &mut Paper) {
        let used = self.desk.side().used();
        let settings = self.known.usage_settings();
        let all = total(used, settings);
        if all.tokens == 0 {
            return;
        }
        paper.section(tr!("This chat"));
        paper.fact(tr!("Tokens"), short(all.tokens));
        if let Some(cost) = all.cost {
            let currency = settings.map_or("$", |settings| settings.currency.as_str());
            let cost = say::cost(currency, cost);
            paper.fact(
                tr!("Cost"),
                if all.partly {
                    tr!("{cost} or more", cost)
                } else {
                    cost
                },
            );
        }
        paper.fact(tr!("From cache"), format!("{}%", all.cached));
        if used.len() > 1 {
            let profile = self.desk.profile().map(|profile| profile.id.clone());
            let profile = profile.unwrap_or_default();
            for one in used.iter().filter(|one| one.total_tokens > 0) {
                let name = self.desk.name(&profile, &one.model);
                paper.fact(name, short(one.total_tokens));
            }
        }
    }

    // Web pages

    fn reader(&self, paper: &mut Paper, layer: &Layer) {
        let reader = self.desk.reader();
        let (loads, sheet) = (reader.loads(), reader.sheet().cloned());
        paper.section("");
        // The field follows the page until something else is typed.
        let typed = layer.typed.get("address").map(String::as_str);
        let address = typed.unwrap_or(reader.address());
        paper
            .field("address", tr!("Address"), address, "example.com")
            .press("load", tr!("Open"), Tone::Main, |phone| {
                let address = phone.typed("address");
                if !address.is_empty() {
                    phone.read_page(&address);
                }
            });
        if sheet.is_some() || loads {
            let row = Row::Buttons { all: Vec::new() };
            let mut row = paper.row("page acts", "", row);
            for (back, id, label, icon) in [
                (true, "page before", tr!("Page before"), "chevron-left"),
                (false, "page after", tr!("Next page"), "chevron-right"),
            ] {
                if reader.can_go(back) {
                    row = row
                        .press(id, label, Tone::Quiet, move |phone| {
                            phone.forget_address();
                            phone.desk.turn_page(back);
                        })
                        .with_icon(icon);
                }
            }
            row = if loads {
                row.press("stop page", tr!("Stop loading"), Tone::Quiet, |phone| {
                    phone.desk.stop_page();
                })
                .with_icon("x")
            } else {
                row.press("page again", tr!("Load again"), Tone::Quiet, |phone| {
                    phone.desk.read_page_again();
                })
                .with_icon("refresh")
            };
            if let Some(sheet) = &sheet {
                let address = sheet.address.clone();
                row.press(
                    "in browser",
                    tr!("Open in the browser"),
                    Tone::Quiet,
                    move |phone| {
                        phone.want(&serde_json::json!({ "kind": "open", "address": address }));
                    },
                )
                .with_icon("external-link");
            }
        }
        paper.section("");
        if loads {
            paper.waits();
        }
        match sheet {
            Some(sheet) => {
                if let Some(why) = &sheet.trouble {
                    paper.trouble(why);
                }
                let steps = sheet.parts().iter().flat_map(|part| part.steps());
                for (_, step) in steps {
                    let Step::Said { text, .. } = step else {
                        continue;
                    };
                    for block in argentum_view::markdown::blocks(text) {
                        paper.piece(Piece::from(&block));
                    }
                }
            }
            None if loads => {}
            None => {
                paper.words(tr!(
                    "Pages open as text, without pictures, scripts or cookies"
                ));
            }
        }
    }

    fn forget_address(&mut self) {
        if let Some(page) = self.pages.last_mut() {
            page.typed.remove("address");
        }
    }

    /// Reads a page in the panel.
    pub(crate) fn read_page(&mut self, address: &str) {
        self.show_panel(Some(Tab::Reader));
        self.forget_address();
        self.desk.read_page(address);
    }

    fn panel_widgets(&self, paper: &mut Paper) {
        let cards = self.cards(WidgetPlace::SidePanel, &mut paper.deeds);
        paper.page.cards.extend(cards);
    }
}

/// How long a run took and what the time went to.
fn run_time(paper: &mut Paper, pace: &Pace, before: Option<RunId>, after: Option<RunId>) {
    paper.section(tr!("Time"));
    let whole = Row::Figure {
        value: time(pace.ms),
    };
    let state = if pace.live { tr!("Working") } else { "" };
    let row = paper.row("time", "", whole).state(state);
    if pace.of > 1 {
        row.note(tr!("Run {place} of {of}", place = pace.place, of = pace.of));
        let mut row = paper.row("runs", "", Row::Buttons { all: Vec::new() });
        for (id, label, run) in [
            ("run before", tr!("Earlier run"), before),
            ("run after", tr!("Later run"), after),
        ] {
            if let Some(run) = run {
                row = row.press(id, label, Tone::Plain, move |phone| {
                    phone.desk.look_at_run(Some(run));
                });
            }
        }
    }
    let all = pace.shares.iter().map(|(sort, ms)| Share {
        label: sort.label().to_owned(),
        shown: time(*ms),
        part: thousandths(*ms, pace.ms),
        color: color_of(*sort),
    });
    let all = all.collect();
    paper.row("time parts", "", Row::Shares { all });
}

/// A file with the folder it is in.
fn file_row<'a>(
    paper: &'a mut Paper,
    id: &str,
    path: &str,
    shown: String,
    deed: impl Fn(&mut Phone, &str) + 'static,
) -> Last<'a> {
    let group = id.to_owned();
    paper
        .open(id, name_of(path), shown, move |phone| deed(phone, &group))
        .note(folder_of(path))
}

fn folder_of(path: &str) -> &str {
    path.rfind(['/', '\\']).map_or("", |at| &path[..at])
}

/// The language of a file, as its name says.
fn ending(path: &str) -> &str {
    name_of(path).rsplit_once('.').map_or("", |(_, end)| end)
}

/// Code whose name stands above it already.
fn bare(mut piece: Piece) -> Piece {
    if let Piece::Code { title, .. } = &mut piece {
        title.clear();
    }
    piece
}

/// Code with the numbers of its lines.
fn numbered(piece: Piece) -> Piece {
    let mut piece = bare(piece);
    if let Piece::Code { numbers, .. } = &mut piece {
        *numbers = true;
    }
    piece
}
