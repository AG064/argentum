// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Going back to an earlier message, and keeping messages from the model. Only the owner
//! does this, and only while nothing in the session works. Files are not touched here.

use argentum_domain::{RunId, SessionId};
use argentum_store::{Store, StoreError};

use super::{RuntimeError, RuntimeService};

impl RuntimeService {
    /// Changes what a session consists of, and shows the result.
    pub(super) fn change_session<T>(
        &self,
        session: SessionId,
        change: impl FnOnce(&Store) -> Result<T, StoreError>,
    ) -> Result<T, RuntimeError> {
        let _organization_guard = self
            .session_organization_admission
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        self.ensure_session_is_settled(session)?;
        let changed = change(&self.store)?;
        self.publish_conversation_snapshot(session)?;
        Ok(changed)
    }

    /// Takes the message that started `run` back, and everything after it. Returns how
    /// many messages that were. [`Self::bring_back`] returns them.
    pub fn go_back(&self, session: SessionId, run: RunId) -> Result<u32, RuntimeError> {
        self.change_session(session, |store| {
            store.go_back(self.project_id, session, run)
        })
    }

    /// Returns what the last step back took, in place of what was written since.
    pub fn bring_back(&self, session: SessionId) -> Result<u32, RuntimeError> {
        self.change_session(session, |store| store.bring_back(self.project_id, session))
    }

    /// Keeps a message and everything done for it from the model, or no longer.
    pub fn keep_from_model(
        &self,
        session: SessionId,
        run: RunId,
        left_out: bool,
    ) -> Result<(), RuntimeError> {
        self.change_session(session, |store| {
            store.keep_from_model(self.project_id, session, run, left_out)
        })
    }
}
