// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The jobs of the Marketplace. What they do is in `argentum_cli::market`, which the
//! command line uses too.

use std::sync::Arc;

use argentum_cli::{
    local_hub::hub_token,
    local_setup,
    market::{self, Market, Wanted},
};
use argentum_providers::MemoryFacts;
use argentum_update::{addon::Layout, hub::HubToken};
use argentum_view::{
    jobs::{Job, Report, Step},
    market::ENGINE,
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::Desk;
use super::jobs::{Tools, apart, plain};

/// The item a job is about, if there is one.
fn item_of(job: &Job) -> Option<&str> {
    match job {
        Job::GetEngine | Job::RemoveEngine => Some(ENGINE),
        Job::PutItem { item, .. } => Some(&item.id),
        Job::GetModel { item, .. }
        | Job::LeavePictures { item, .. }
        | Job::SaveItemKey { item, .. }
        | Job::RemoveItemKey { item }
        | Job::SetTools { item, .. }
        | Job::TurnOff { item }
        | Job::RemoveItem { item } => Some(item),
        _ => None,
    }
}

/// The place of a job among those about the same item. They run one after the other.
pub(super) struct Turn {
    stop: CancellationToken,
    /// Ends when the job before this one does.
    before: Option<oneshot::Receiver<()>>,
    /// Tells the job after this one, also when this one ends early.
    _after: oneshot::Sender<()>,
}

/// The last job about an item.
pub(super) struct Last {
    stop: CancellationToken,
    ended: oneshot::Receiver<()>,
}

impl Tools {
    /// Notes in the order of the window what starts and what is stopped, before any of
    /// it runs.
    pub(super) fn expect(&self, job: &Job) -> Option<Turn> {
        let mut state = self.state();
        state.sounds.expect(job);
        match job {
            Job::Ask { chat, id, .. } => {
                let asked = (*id, self.closing.child_token());
                if let Some((_, before)) = state.asked.insert(*chat, asked) {
                    before.cancel();
                }
            }
            Job::LeaveAsk { chat } => {
                if let Some((_, asked)) = state.asked.remove(chat) {
                    asked.cancel();
                }
            }
            _ => {}
        }
        if let Job::LeaveItem { item } = job {
            state.items.get(item)?.stop.cancel();
            return None;
        }
        let item = item_of(job)?;
        let stop = self.closing.child_token();
        let (after, ended) = oneshot::channel();
        let last = Last {
            stop: stop.clone(),
            ended,
        };
        let before = state.items.insert(item.to_owned(), last);
        Some(Turn {
            stop,
            before: before.map(|last| last.ended),
            _after: after,
        })
    }

    fn market(&self) -> Result<Market, String> {
        let market = self.market.clone();
        market.ok_or(tr!("There is no place for it.").to_owned())
    }

    fn models(&self) -> Result<Layout, String> {
        let layout = self.layout();
        layout.ok_or(tr!("Models on this computer need Windows.").to_owned())
    }
}

async fn memory() -> Result<MemoryFacts, String> {
    apart(|| {
        Ok(local_setup::memory_facts(
            &argentum_platform::detect_hardware(),
        ))
    })
    .await
}

impl Desk {
    /// Does one job of the Marketplace. What is true afterwards is told before the job
    /// is called done or failed, so nothing shows an older state in between.
    pub(super) async fn market_job(
        self: &Arc<Self>,
        job: Job,
        mut turn: Option<Turn>,
    ) -> Result<(), String> {
        let item = item_of(&job).map(str::to_owned);
        if let Some(before) = turn.as_mut().and_then(|turn| turn.before.take()) {
            let _ = before.await;
        }
        let stop = turn
            .as_ref()
            .map_or_else(CancellationToken::new, |turn| turn.stop.clone());
        let tell = |step: Step, done: u64, total: u64| {
            if let Some(item) = &item {
                self.report(Report::Coming {
                    item: item.clone(),
                    step,
                    done,
                    total,
                });
            }
        };
        match job {
            Job::GetEngine => {
                let layout = self.tools.models()?;
                let worked = market::get_engine(&layout, &tell, &stop).await;
                self.tell_engine().await;
                worked
            }
            Job::RemoveEngine => {
                let layout = self.tools.models()?;
                let worked = match self.local.unload_local_model().await {
                    Ok(()) => apart(move || market::remove_engine(&layout)).await,
                    Err(error) => Err(plain(error)),
                };
                self.tell_engine().await;
                worked
            }
            Job::LeavePictures { file, .. } => {
                let layout = self.tools.models()?;
                let worked = self.leave_pictures(layout, file).await;
                self.tell_engine().await;
                worked
            }
            Job::GetModel {
                repo,
                file,
                sha256,
                pictures,
                ..
            } => {
                let layout = self.tools.models()?;
                let token = self.token().await;
                let model = Wanted {
                    repo: &repo,
                    file: &file,
                    sha256: &sha256,
                    pictures: pictures.as_deref(),
                };
                let worked = market::get_model(&layout, token, model, &tell, &stop).await;
                self.tell_engine().await;
                worked
            }
            Job::PutItem { .. }
            | Job::TurnOff { .. }
            | Job::RemoveItem { .. }
            | Job::SaveItemKey { .. }
            | Job::RemoveItemKey { .. }
            | Job::SetTools { .. } => {
                let worked = self.tools.market()?.work(&job, &tell, &stop).await;
                self.tell_added().await?;
                self.note(worked)
            }
            Job::SaveSearchKey { .. } | Job::RemoveSearchKey { .. } => {
                let worked = self.tools.market()?.work(&job, &tell, &stop).await;
                self.tell_search_keys().await;
                self.note(worked)
            }
            Job::LoadAdded => {
                self.tell_search_keys().await;
                self.tell_added().await
            }
            Job::FindModels { text } => {
                let models = market::find_models(self.token().await, &text).await?;
                self.report(Report::Found { text, models });
                Ok(())
            }
            Job::LookAtModel { repo } => {
                let memory = memory().await?;
                let found = market::look_at_model(self.token().await, &repo, &memory).await?;
                self.report(Report::Model(found));
                Ok(())
            }
            // It was stopped when it was asked for.
            Job::LeaveItem { .. } => Ok(()),
            _ => Err(tr!("That is not known.").to_owned()),
        }
    }

    fn note(&self, worked: Result<Option<String>, String>) -> Result<(), String> {
        if let Some(note) = worked? {
            self.report(Report::Note(note));
        }
        Ok(())
    }

    async fn token(&self) -> Option<HubToken> {
        let secrets = self.tools.secrets.clone();
        let token = apart(move || Ok(hub_token(secrets.as_ref())));
        token.await.unwrap_or_default()
    }

    async fn tell_added(&self) -> Result<(), String> {
        let Some(market) = self.tools.market.clone() else {
            return Ok(());
        };
        let _telling = self.tools.telling.lock().await;
        let added = apart(move || market.added()).await?;
        self.report(Report::Added(added));
        Ok(())
    }

    async fn tell_search_keys(&self) {
        let Some(market) = self.tools.market.clone() else {
            return;
        };
        let _telling = self.tools.telling.lock().await;
        let keys = apart(move || Ok(market.search_keys())).await;
        self.report(Report::SearchKeys(keys.unwrap_or_default()));
    }
}
