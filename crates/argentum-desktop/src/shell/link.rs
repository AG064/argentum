// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The way to the runtime and back.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argentum_view::{
    desk::{News, Order},
    domain::{AppCommand, AppEvent, RunId},
    settings::look_change,
};
use gpui::{Context, SharedString};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::sample::{Script, Stage};

use super::Shell;

pub enum Link {
    Host(UnboundedSender<Order>),
    /// Shows samples. Nothing leaves the window.
    Stage(Box<Stage>),
}

/// Changes of the look are sent when the hand rests, not at every step of a slider.
const REST: Duration = Duration::from_millis(250);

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

    pub(super) fn hear(&mut self, news: Vec<News>, cx: &mut Context<Self>) {
        for one in news {
            self.take(one);
        }
        self.settle(cx);
    }

    fn take(&mut self, news: News) {
        match &news {
            News::Names { .. } => self.renamed = true,
            News::Event(event) => match **event {
                AppEvent::ProviderModelsSnapshot { .. }
                | AppEvent::ProviderProfilesSnapshot { .. } => self.renamed = true,
                AppEvent::UiPreferencesLoaded { .. } => self.restyled = true,
                _ => {}
            },
            // What is on screen is what is stored.
            News::Failed { order, .. }
                if matches!(**order, AppCommand::UpdateUiPreferences { .. }) =>
            {
                self.restyled = true;
            }
            _ => {}
        }
        self.desk.news(news, now_ms());
    }

    /// Hands over what is to be done, and draws what changed.
    pub(super) fn settle(&mut self, cx: &mut Context<Self>) {
        loop {
            self.show_changes(cx);
            let orders = std::mem::take(&mut self.desk.out);
            if orders.is_empty() {
                break;
            }
            for order in orders {
                self.pass(order, cx);
            }
        }
        if std::mem::take(&mut self.restyled) && self.resting.is_none() {
            let look = self.desk.preferences().clone();
            self.settings
                .update(cx, |settings, cx| settings.wear_stored(look, cx));
        }
    }

    fn pass(&mut self, order: Order, cx: &mut Context<Self>) {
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
            self.take(news);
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
        let run = run.unwrap_or_default();
        self.playing.retain(|(playing, _)| *playing != run);
        self.playing.push((run, task));
    }

    fn show_changes(&mut self, cx: &mut Context<Self>) {
        let dirty = self.desk.take_dirty();
        let renamed = std::mem::take(&mut self.renamed);
        let count = self.desk.entries().len();
        let same = self.shown == self.desk.open() && self.chat.read(cx).len() == count;
        let desk = &self.desk;
        let one = |ix: usize| {
            let entry = desk.entries().get(ix)?;
            let name = SharedString::from(desk.name(&entry.profile, &entry.model));
            Some((desk.turn(ix)?, name))
        };
        self.chat.update(cx, |chat, cx| {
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
        if dirty.list {
            self.sort_chats();
        }
        if dirty.list || dirty.head || dirty.all || renamed {
            cx.notify();
        }
    }

    /// The look was changed here. It is stored a moment after the last change.
    pub(super) fn keep_look(&mut self, cx: &mut Context<Self>) {
        self.resting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            this.update(cx, |this, cx| this.store_look(cx)).ok();
        }));
    }

    pub(super) fn store_look(&mut self, cx: &mut Context<Self>) {
        if self.resting.take().is_none() {
            return;
        }
        let book = self.settings.read(cx).book();
        if let Some(patch) = look_change(self.desk.preferences(), book.look()) {
            self.desk
                .out
                .push(Order::App(AppCommand::UpdateUiPreferences {
                    patch: Box::new(patch),
                }));
            self.settle(cx);
        }
    }
}
