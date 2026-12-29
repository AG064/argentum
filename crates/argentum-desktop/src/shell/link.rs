// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The way to the runtime and back.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argentum_view::{
    desk::{News, Order, problem},
    domain::{AppEvent, RunId},
    first::Folder,
    jobs::{Report, Update},
};
use gpui::{Context, SharedString};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    chat::{Mark, ModelName},
    sample::{Script, Stage},
};

use super::{Shell, Undo};

pub enum Link {
    Host(UnboundedSender<Order>),
    /// Shows samples. Nothing leaves the window.
    Stage(Box<Stage>),
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

impl Shell {
    /// Takes the reports as they come. Those that wait are drawn together.
    pub(super) fn listen(&mut self, mut news: UnboundedReceiver<News>, cx: &mut Context<Self>) {
        self.hears = Some(cx.spawn(async move |this, cx| {
            while let Some(first) = news.recv().await {
                let mut all = vec![first];
                while let Ok(more) = news.try_recv() {
                    all.push(more);
                }
                if this.update(cx, |this, cx| this.hear(all, cx)).is_err() {
                    return;
                }
            }
        }));
    }

    pub fn hear(&mut self, news: Vec<News>, cx: &mut Context<Self>) {
        for one in news {
            self.take(one, cx);
        }
        self.settle(cx);
    }

    fn take(&mut self, news: News, cx: &mut Context<Self>) {
        match &news {
            News::Names { .. } => self.renamed = true,
            News::Report(Report::Note(text)) => self.say(text.clone().into(), None, cx),
            News::Report(
                report @ (Report::Dictated { .. }
                | Report::Phrase { .. }
                | Report::TalkEnded { .. }
                | Report::ReadOut { .. }),
            ) => self.hear_voice(report, cx),
            News::Report(Report::Exported { path, trouble }) => match trouble {
                Some(why) => self.say(why.clone().into(), None, cx),
                None => {
                    self.exported = Some(path.clone());
                    self.say(tr!("Exported").into(), Some(Undo::Exported), cx);
                }
            },
            News::Report(Report::Update(Update::Installed)) => self.leave_for_newer(cx),
            News::Event(event) => {
                self.renamed |= matches!(
                    **event,
                    AppEvent::ProviderModelsSnapshot { .. }
                        | AppEvent::ProviderProfilesSnapshot { .. }
                );
            }
            _ => {}
        }
        if let News::File {
            message,
            ordinal,
            seen,
        } = &news
        {
            let small = seen.as_ref().and_then(|seen| seen.small.clone());
            self.chat
                .update(cx, |chat, _| chat.saw(*message, *ordinal, small));
        }
        // A change that failed is said where it was made.
        let said = self.settings.update(cx, |settings, cx| {
            settings.hear(&news, cx);
            match &news {
                News::Failed { order, error } => settings.not_done(order, error, cx),
                _ => false,
            }
        });
        self.tell_shelf(&news, cx);
        match &news {
            News::Failed { .. } if said && self.in_settings => {}
            News::Failed { error, .. } if said && self.in_market => {
                self.say(problem(error).text.into(), None, cx);
            }
            _ => self.desk.news(news, now_ms()),
        }
    }

    /// The Marketplace shows what is here and what works on it.
    fn tell_shelf(&mut self, news: &News, cx: &mut Context<Self>) {
        let turned = match news {
            News::Failed { .. } => true,
            News::Event(event) => matches!(
                **event,
                AppEvent::HarnessSnapshotLoaded(_)
                    | AppEvent::ModuleSettingsSnapshot { .. }
                    | AppEvent::CodeServersLoaded { .. }
            ),
            _ => false,
        };
        let report = match news {
            News::Report(report) => Some(report),
            _ => None,
        };
        if !turned && report.is_none() {
            return;
        }
        let known = turned.then(|| self.settings.read(cx).known().clone());
        let (said, orders) = self.shelf.update(cx, |shelf, cx| {
            cx.notify();
            if let News::Failed { order, .. } = news {
                shelf.forget(&Order::App((**order).clone()));
            }
            let said = report.and_then(|report| shelf.hear(report));
            (said, known.map(|known| shelf.see(&known)))
        });
        if let Some(said) = said {
            self.say(said.into(), None, cx);
        }
        for order in orders.unwrap_or_default() {
            self.pass(order, cx);
        }
    }

    /// Hands over what is to be done, and draws what changed.
    pub(super) fn settle(&mut self, cx: &mut Context<Self>) {
        let goals = self.is_shown("shown.goal", cx);
        self.desk.count_goals(goals);
        self.follow_numbers(cx);
        self.follow_widgets(cx);
        if let Some(planner) = self.planner(cx) {
            self.desk.want_names(&planner.profile_id);
        }
        loop {
            self.follow_voice(cx);
            self.show_changes(cx);
            let mut orders = std::mem::take(&mut self.desk.out);
            orders.append(&mut self.voice.out);
            if orders.is_empty() {
                break;
            }
            for order in orders {
                self.pass(order, cx);
            }
        }
        self.turn_field(cx);
        self.fill_viewed();
        self.fill_panel(cx);
        self.fill_diffs();
        self.tell_brought(cx);
        let chat = self.desk.open();
        let folder = self.folder();
        self.settings.update(cx, |settings, cx| {
            settings.set_chat(chat);
            settings.first_folder(folder, cx);
        });
    }

    /// How the choice of the folder stands.
    fn folder(&self) -> Folder {
        if let Some(project) = self.desk.project() {
            let path = project.workspace_root.display().to_string();
            Folder::Here {
                name: project.name.clone(),
                path: path.trim_start_matches(r"\\?\").to_owned(),
            }
        } else if let Some(why) = self.desk.not_started() {
            Folder::Not(why.to_owned())
        } else if self.desk.needs_project() {
            Folder::Wanted
        } else {
            Folder::Opening
        }
    }

    pub(super) fn pass(&mut self, order: Order, cx: &mut Context<Self>) {
        #[cfg(test)]
        self.sent.push(order.clone());
        match &mut self.link {
            // Without a runtime the window is closing.
            Link::Host(orders) => drop(orders.send(order)),
            Link::Stage(stage) => {
                let run = stage.run_of(&order);
                if Stage::stops(&order) {
                    self.playing.retain(|(playing, _)| Some(*playing) != run);
                }
                let script = stage.order(order);
                self.play(run, script, cx);
            }
        }
    }

    /// Reports what a sample does, with the pauses a model has.
    pub(super) fn play(&mut self, run: Option<RunId>, script: Script, cx: &mut Context<Self>) {
        let mut rest = script.into_iter().peekable();
        while let Some((_, news)) = rest.next_if(|(pause, _)| *pause == 0 || self.rush) {
            self.take(news, cx);
        }
        if rest.peek().is_none() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            for (pause, news) in rest {
                cx.background_executor()
                    .timer(Duration::from_millis(pause))
                    .await;
                if this
                    .update(cx, |this, cx| this.hear(vec![news], cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        // What has no name of its own takes nobody's place.
        let run = run.unwrap_or_else(RunId::new_v4);
        self.playing.retain(|(playing, _)| *playing != run);
        self.playing.push((run, task));
    }

    fn show_changes(&mut self, cx: &mut Context<Self>) {
        let dirty = self.desk.take_dirty();
        if dirty.folder {
            self.beside.git.clear();
        }
        let renamed = std::mem::take(&mut self.renamed);
        let count = self.desk.entries().len();
        let there = self.shown == self.desk.open();
        let same = there && self.chat.read(cx).len() == count;
        let desk = &self.desk;
        let one = |ix: usize| {
            let entry = desk.entries().get(ix)?;
            let name = ModelName {
                short: desk.short_name(&entry.profile, &entry.model, false).into(),
                full: desk.name(&entry.profile, &entry.model).into(),
            };
            Some((desk.turn(ix)?, name))
        };
        self.chat.update(cx, |chat, cx| {
            if !there {
                chat.forget_pictures();
            }
            if (dirty.all || renamed) && same {
                chat.replace((0..count).filter_map(one).collect(), cx);
            } else if dirty.all {
                chat.show((0..count).filter_map(one).collect(), cx);
            } else {
                if dirty.older > 0 {
                    chat.older((0..dirty.older).filter_map(one).collect(), cx);
                }
                for &ix in &dirty.changed {
                    if let Some((turn, name)) = one(ix) {
                        chat.set(ix, turn, name, cx);
                    }
                }
            }
        });
        self.shown = self.desk.open();
        self.show_marks(cx);
        self.show_aside(cx);
        self.show_sheet(cx);
        if renamed {
            let providers = self.desk.providers();
            self.settings
                .update(cx, |settings, cx| settings.set_providers(providers, cx));
        }
        if dirty.list {
            self.sort_chats();
        }
        if dirty.list || dirty.head || dirty.all || renamed {
            cx.notify();
        }
    }

    /// Draws where older messages were summed up, and what can be put back.
    fn show_marks(&mut self, cx: &mut Context<Self>) {
        let marks = self.desk.marks().into_iter().map(|(row, mark)| {
            let words = |lines: &[String]| -> Vec<SharedString> {
                lines.iter().map(|line| line.clone().into()).collect()
            };
            let summary = &mark.summary;
            let about = Some(summary.objective.clone()).filter(|about| !about.is_empty());
            let parts = [
                (tr!(in "a recap", "About"), words(about.as_slice())),
                (tr!("Decided"), words(&summary.decisions)),
                (tr!("Done"), words(&summary.done)),
                (tr!("Still open"), words(&summary.open)),
            ];
            Mark {
                id: mark.id,
                row,
                line: argentum_view::panel::summed_up(mark).into(),
                parts: parts
                    .into_iter()
                    .filter(|(_, lines)| !lines.is_empty())
                    .collect(),
            }
        });
        let marks = marks.collect();
        let stands = self.stands();
        let (sums, restores) = (self.desk.is_summing(), self.desk.can_put_back());
        let asks = self.desk.can_ask_aside();
        self.chat.update(cx, |chat, cx| {
            chat.set_marks(marks, sums, cx);
            chat.set_stands(stands, cx);
            chat.set_restores(restores, cx);
            chat.set_asks(asks, cx);
        });
    }

    /// Another version is in place. It starts once this window is closed.
    fn leave_for_newer(&mut self, cx: &mut Context<Self>) {
        if !self.may_close(cx) {
            return;
        }
        let window = self.window;
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        });
    }

    /// Stores the settings now, because nothing waits for them any more.
    pub(super) fn store_settings(&mut self, cx: &mut Context<Self>) {
        let orders = self.settings.update(cx, |settings, _| settings.unsaved());
        for order in orders {
            self.pass(order, cx);
        }
    }
}
