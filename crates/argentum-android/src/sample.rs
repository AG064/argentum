// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Samples in place of a project: for pictures and tests of the screens. The app that is
//! released is built without them.

use std::time::Duration;

use argentum_sample::{Script, Stage};
use argentum_view::desk::{News, Order};
use argentum_view::domain::{AppCommand, UiPreferences};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::AbortHandle;

async fn play(script: Script, news: UnboundedSender<News>) {
    for (pause, one) in script {
        tokio::time::sleep(Duration::from_millis(pause)).await;
        if news.send(one).is_err() {
            return;
        }
    }
}

async fn answers(
    mut stage: Stage,
    mut orders: UnboundedReceiver<Order>,
    news: UnboundedSender<News>,
) {
    tokio::spawn(play(stage.start(), news.clone()));
    let mut last: Option<AbortHandle> = None;
    while let Some(order) = orders.recv().await {
        if Stage::stops(&order) {
            if let Some(last) = last.take() {
                last.abort();
            }
        }
        let runs = stage.run_of(&order).is_some();
        let played = tokio::spawn(play(stage.order(order), news.clone()));
        if runs {
            last = Some(played.abort_handle());
        }
    }
}

/// Plays the samples on a thread of its own, as the host would answer.
pub fn start() -> (UnboundedSender<Order>, UnboundedReceiver<News>) {
    let (orders, asked) = unbounded_channel();
    let (news, told) = unbounded_channel();
    let plays = move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build();
        if let Ok(runtime) = runtime {
            let mut stage = Stage::new(UiPreferences::default());
            for kept in argentum_sample::widgets::examples() {
                let kept = Box::new(kept);
                stage.order(Order::App(AppCommand::SaveWidget { kept }));
            }
            runtime.block_on(answers(stage, asked, news));
        }
    };
    if let Err(error) = std::thread::Builder::new().stack_size(8 << 20).spawn(plays) {
        eprintln!("The samples cannot start: {error}");
    }
    (orders, told)
}
