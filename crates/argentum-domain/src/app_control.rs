// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent may change in Argentum itself, after the owner approves it.
//!
//! There is no field here for credentials, permission profiles, approvals, module
//! settings or hooks. Those stay with the owner.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Most changes in one request, so an approval stays readable.
pub const MAX_APP_CHANGES: usize = 8;
pub const MAX_APP_SESSION_TITLE_CHARS: usize = 120;

/// A partial change. A missing field leaves things as they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppPatch {
    /// Capability ids mapped to on or off.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub capabilities: BTreeMap<String, bool>,
    /// The model of this session only. `default` goes back to the selected one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_model: Option<String>,
    /// The provider new requests go to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The selected model of `provider`, or of the selected provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<AppSessionPatch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppSessionPatch {
    /// `None` is the session the agent works in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

impl AppPatch {
    /// Whether part of it waits until no run is active.
    pub fn waits_for_the_turn(&self) -> bool {
        !self.capabilities.is_empty()
            || self.session_model.is_some()
            || self.provider.is_some()
            || self.model.is_some()
    }

    /// Checks the shape. Whether names exist is for the runtime.
    pub fn validate(&self) -> Result<(), &'static str> {
        let changes = self.capabilities.len()
            + self.sessions.len()
            + [&self.session_model, &self.provider, &self.model]
                .into_iter()
                .flatten()
                .count();
        if changes == 0 {
            return Err("the request does not change anything");
        }
        if changes > MAX_APP_CHANGES {
            return Err("ask for at most 8 changes at a time");
        }
        if self.session_model.is_some() && (self.provider.is_some() || self.model.is_some()) {
            return Err(
                "a new provider or default model ends session models, so ask for one of them",
            );
        }
        let bad = |text: &str, limit: usize| {
            text.trim().is_empty()
                || text.chars().count() > limit
                || text.chars().any(char::is_control)
        };
        if self
            .capabilities
            .keys()
            .chain(
                [&self.session_model, &self.provider, &self.model]
                    .into_iter()
                    .flatten(),
            )
            .any(|name| bad(name, 256))
        {
            return Err("a name is empty, too long or has control characters");
        }
        for (index, session) in self.sessions.iter().enumerate() {
            if session.title.is_none() && session.pinned.is_none() && session.archived.is_none() {
                return Err("a session change names nothing to change");
            }
            if session
                .title
                .as_deref()
                .is_some_and(|title| bad(title, MAX_APP_SESSION_TITLE_CHARS))
            {
                return Err("a session title needs 1 to 120 characters on one line");
            }
            if self.sessions[..index]
                .iter()
                .any(|earlier| earlier.id == session.id)
            {
                return Err("name each session once");
            }
        }
        Ok(())
    }

    /// One line for each change.
    pub fn describe(&self) -> String {
        let mut lines = Vec::new();
        for (id, on) in &self.capabilities {
            lines.push(format!("Turn {} {id}", if *on { "on" } else { "off" }));
        }
        match self.session_model.as_deref() {
            Some("default") => lines.push("Use the selected model in this session".into()),
            Some(model) => lines.push(format!("Use the model {model:?} in this session only")),
            None => {}
        }
        if let Some(provider) = &self.provider {
            lines.push(format!("Send new requests to the provider {provider:?}"));
        }
        if let Some(model) = &self.model {
            lines.push(format!("Select the model {model:?}"));
        }
        for session in &self.sessions {
            let name = session
                .id
                .map_or_else(|| "this session".to_owned(), |id| format!("session {id}"));
            if let Some(title) = &session.title {
                lines.push(format!("Rename {name} to {title:?}"));
            }
            if let Some(pinned) = session.pinned {
                lines.push(format!("{} {name}", if pinned { "Pin" } else { "Unpin" }));
            }
            if let Some(archived) = session.archived {
                lines.push(if archived {
                    format!("Archive {name}")
                } else {
                    format!("Take {name} out of the archive")
                });
            }
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(json: &str) -> AppPatch {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_change_is_bounded_and_says_what_it_does() {
        let good = patch(
            r#"{"capabilities":{"module.web-search":true},"session_model":"small","sessions":[{"title":"Plans","pinned":true}]}"#,
        );
        assert_eq!(good.validate(), Ok(()));
        assert!(good.waits_for_the_turn());
        assert_eq!(
            good.describe(),
            "Turn on module.web-search\nUse the model \"small\" in this session only\nRename this session to \"Plans\"\nPin this session"
        );
        for bad in [
            "{}",
            r#"{"sessions":[{}]}"#,
            r#"{"sessions":[{"title":"a\nb"}]}"#,
            r#"{"sessions":[{"pinned":true},{"archived":true}]}"#,
            r#"{"session_model":"a","model":"b"}"#,
            r#"{"model":" "}"#,
        ] {
            assert!(patch(bad).validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn nothing_that_belongs_to_the_owner_alone_can_be_named() {
        for field in [
            "api_key",
            "credentials",
            "execution_profile",
            "approval_mode",
            "module_settings",
            "hooks",
            "workspace",
        ] {
            let json = format!(r#"{{"{field}":"x"}}"#);
            assert!(serde_json::from_str::<AppPatch>(&json).is_err(), "{field}");
        }
    }
}
