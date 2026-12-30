// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Which local model takes memory, and how much. The window and the terminal both show it,
//! so that nobody has to look for where the memory of the computer went.

use std::time::Duration;

use argentum_providers::LocalModelInMemory;
use argentum_view::jobs::InMemory;
use tokio::{sync::watch, time::Instant};

use crate::LocalCommandHandle;

/// How often it is looked how much memory a loaded model takes.
const LOOKS: Duration = Duration::from_secs(3);

/// Memory is shown in tenths of a gigabyte. A smaller change is none.
const STEP: u64 = 100_000_000;

pub struct MemoryWatch {
    local: LocalCommandHandle,
    changes: Option<watch::Receiver<LocalModelInMemory>>,
    told: Option<Option<InMemory>>,
    next: Instant,
}

impl MemoryWatch {
    pub fn new(local: LocalCommandHandle) -> Self {
        Self {
            changes: local.local_model_in_memory(),
            local,
            told: None,
            next: Instant::now(),
        }
    }

    /// The next thing to show. The first answer comes at once, the others when something
    /// changed. It can be dropped while it waits, and loses nothing.
    pub async fn next(&mut self) -> Option<InMemory> {
        loop {
            let now = self.now().await;
            if self.told.as_ref() != Some(&now) {
                self.told = Some(now.clone());
                return now;
            }
            let looks = now.is_some_and(|now| !now.loading);
            let Some(changes) = &mut self.changes else {
                return std::future::pending().await;
            };
            tokio::select! {
                changed = changes.changed() => if changed.is_err() {
                    self.changes = None;
                },
                () = tokio::time::sleep_until(self.next), if looks => {}
            }
        }
    }

    async fn now(&mut self) -> Option<InMemory> {
        let changes = self.changes.as_mut()?;
        let now = changes.borrow_and_update().clone();
        match now {
            LocalModelInMemory::Nothing => None,
            LocalModelInMemory::Loading(model) => Some(InMemory {
                model,
                loading: true,
                bytes: None,
            }),
            LocalModelInMemory::Loaded(model) => {
                let known = self.told.iter().flatten();
                let known = known
                    .filter(|told| told.model == model && !told.loading)
                    .find_map(|told| told.bytes);
                let bytes = if known.is_some() && Instant::now() < self.next {
                    known
                } else {
                    let bytes = self.local.local_model_memory().await;
                    self.next = Instant::now() + LOOKS;
                    bytes.map(|bytes| bytes / STEP * STEP)
                };
                // Looking may have shown that it ended by itself. Then a change waits.
                Some(InMemory {
                    model,
                    loading: false,
                    bytes: bytes.or(known),
                })
            }
        }
    }
}
