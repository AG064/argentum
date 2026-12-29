// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What each permission mode lets happen, in words for people. The runtime decides;
//! a test compares every cell here with its decision.

use crate::say::Said;

/// What happens when the agent wants to do something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Off,
    Asks,
    Runs,
}

impl Access {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => tr!("Off"),
            Self::Asks => tr!("Asks"),
            Self::Runs => tr!(in "access", "Runs"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Read,
    Change,
    Commands,
    Network,
    Computer,
}

impl Area {
    pub const ALL: [Self; 5] = [
        Self::Read,
        Self::Change,
        Self::Commands,
        Self::Network,
        Self::Computer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Read => tr!("Read files"),
            Self::Change => tr!("Change files"),
            Self::Commands => tr!("Run commands"),
            Self::Network => tr!("Use the network"),
            Self::Computer => tr!("Use other apps"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Conversation,
    Observe,
    Guided,
    Supervised,
    Automatic,
    Verification,
    Developer,
    FullAccess,
    /// Tools were switched one by one.
    Custom,
}

impl Mode {
    /// From careful to free.
    pub const SCALE: [Self; 4] = [
        Self::Observe,
        Self::Guided,
        Self::Automatic,
        Self::FullAccess,
    ];
    pub const MORE: [Self; 4] = [
        Self::Conversation,
        Self::Supervised,
        Self::Verification,
        Self::Developer,
    ];

    /// The stored name.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Observe => "observe",
            Self::Guided => "guided",
            Self::Supervised => "supervised",
            Self::Automatic => "automatic",
            Self::Verification => "verification",
            Self::Developer => "developer",
            Self::FullAccess => "full-access",
            Self::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Conversation => tr!("Conversation"),
            Self::Observe => tr!("Observe"),
            Self::Guided => tr!("Guided"),
            Self::Supervised => tr!("Supervised"),
            Self::Automatic => tr!("Automatic"),
            Self::Verification => tr!("Verification"),
            Self::Developer => tr!("Developer"),
            Self::FullAccess => tr!("Full access"),
            Self::Custom => tr!("Custom"),
        }
    }

    /// What it lets happen without asking. Empty for the careful ones.
    pub fn warning(self) -> &'static str {
        match self {
            Self::Developer => {
                tr!("Commands, network and other apps run without asking. Files stay in the project.")
            }
            Self::FullAccess => {
                tr!("Commands, network and other apps run without asking, on the whole computer.")
            }
            _ => "",
        }
    }

    /// One line for the modes that are not in the table.
    pub fn line(self) -> &'static str {
        match self {
            Self::Conversation => tr!("Chat only, no tools"),
            Self::Observe => tr!("Reads, changes nothing"),
            Self::Guided => tr!("Asks before each change"),
            Self::Supervised => tr!("Asks when something is risky"),
            Self::Automatic => tr!("Changes files, asks for the rest"),
            Self::Verification => tr!("Edits and runs approved checks"),
            Self::Developer => tr!("Asks nothing, files stay in the project"),
            Self::FullAccess => tr!("Asks nothing, reaches everything"),
            Self::Custom => tr!("Chosen tool by tool"),
        }
    }

    /// For an area whose tools are on.
    pub const fn access(self, area: Area) -> Access {
        match (self, area) {
            (Self::Conversation, _) => Access::Off,
            (_, Area::Read) => Access::Runs,
            (Self::Observe, _) => Access::Off,
            (Self::FullAccess | Self::Developer, _) => Access::Runs,
            (Self::Automatic | Self::Verification, Area::Change) => Access::Runs,
            (Self::Verification, Area::Commands) => Access::Off,
            _ => Access::Asks,
        }
    }
}

/// Tools the Verification mode can take on and stay what it is.
const VERIFIES: [&str; 11] = [
    "tool.list-directory",
    "tool.file-metadata",
    "tool.read-text",
    "tool.read-binary-metadata",
    "tool.search-text",
    "tool.search-filenames",
    "tool.read-output",
    "tool.ui-inspect",
    "tool.app-inspect",
    "tool.edit-text",
    "verification.runner",
];

impl Mode {
    /// Whether turning this tool on by hand makes a mode of its own, in which what is on
    /// runs without asking.
    pub fn frees(self, tool: &Tool) -> bool {
        !matches!(self, Self::FullAccess | Self::Developer | Self::Custom)
            && !tool.module
            && tool.id != "verification.supplemental-rust"
            && !(self == Self::Verification && VERIFIES.contains(&tool.id))
    }
}

/// A tool with its own switch.
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub id: &'static str,
    pub label: Said,
    pub group: Said,
    pub area: Area,
    /// A module: off until it is turned on.
    pub module: bool,
}

const fn tool(id: &'static str, label: &'static str, group: &'static str, area: Area) -> Tool {
    Tool {
        id,
        label: Said::new(label),
        group: Said::new(group),
        area,
        module: false,
    }
}

const fn module(id: &'static str, label: &'static str, group: &'static str, area: Area) -> Tool {
    Tool {
        id,
        label: Said::new(label),
        group: Said::new(group),
        area,
        module: true,
    }
}

const FILES: &str = "Files";
const COMMANDS: &str = "Commands";
const GIT: &str = "Git";
const WEB: &str = "Network";
const ITSELF: &str = "Argentum itself";
const APPS: &str = "Other apps";

pub const TOOLS: &[Tool] = &[
    tool("tool.list-directory", "List folders", FILES, Area::Read),
    tool("tool.read-text", "Read text", FILES, Area::Read),
    tool("tool.file-metadata", "See size and date", FILES, Area::Read),
    tool(
        "tool.read-binary-metadata",
        "Inspect other files",
        FILES,
        Area::Read,
    ),
    tool("tool.search-text", "Search in files", FILES, Area::Read),
    tool("tool.search-filenames", "Find by name", FILES, Area::Read),
    tool("tool.edit-text", "Edit", FILES, Area::Change),
    tool("tool.write-text", "Write", FILES, Area::Change),
    tool(
        "tool.apply-patch",
        "Edit several at once",
        FILES,
        Area::Change,
    ),
    tool(
        "tool.create-directory",
        "Create folders",
        FILES,
        Area::Change,
    ),
    tool("tool.copy-file", "Copy", FILES, Area::Change),
    tool("tool.move-file", "Move and rename", FILES, Area::Change),
    tool("tool.delete-file", "Delete", FILES, Area::Change),
    tool("execution.argv", "Run programs", COMMANDS, Area::Commands),
    tool("execution.shell", "Use the shell", COMMANDS, Area::Commands),
    tool("tool.read-output", "Read long output", COMMANDS, Area::Read),
    tool(
        "verification.runner",
        "Run checks",
        COMMANDS,
        Area::Commands,
    ),
    tool(
        "verification.supplemental-rust",
        "Write its own Rust checks",
        COMMANDS,
        Area::Commands,
    ),
    module(
        "module.code-checks",
        "Use language servers",
        COMMANDS,
        Area::Commands,
    ),
    module("module.hooks", "Hooks", COMMANDS, Area::Commands),
    tool("git.read", "See history and changes", GIT, Area::Read),
    tool(
        "git.write",
        "Commit and switch branches",
        GIT,
        Area::Commands,
    ),
    module("module.web-search", "Search the web", WEB, Area::Network),
    module("module.web-fetch", "Read web pages", WEB, Area::Network),
    module("module.web-request", "Send requests", WEB, Area::Network),
    tool(
        "tool.app-inspect",
        "See chats and models",
        ITSELF,
        Area::Read,
    ),
    tool(
        "tool.app-update",
        "Change chats and models",
        ITSELF,
        Area::Change,
    ),
    tool("tool.ui-inspect", "See the interface", ITSELF, Area::Read),
    tool(
        "tool.ui-update",
        "Change the interface",
        ITSELF,
        Area::Change,
    ),
    module(
        "desktop.control",
        "Windows and controls",
        APPS,
        Area::Computer,
    ),
    module(
        "extension.external",
        "MCP servers and skills",
        APPS,
        Area::Computer,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::{
        Capability, HarnessExecutionPolicy, LayoutProfile, Sha256Digest, ToolRisk,
    };
    use argentum_harness::{HarnessFacts, HarnessRegistry};
    use argentum_security::{AuthorizationDecision, AuthorizationRequest, ExecutionAuthorizer};

    fn decide(policy: &HarnessExecutionPolicy, area: Area, git: bool) -> Access {
        let (capability, risk, switch) = match area {
            Area::Read => (Capability::ReadFiles, ToolRisk::ReadOnly, "tool.read-text"),
            Area::Change => (Capability::WriteFiles, ToolRisk::Mutation, "tool.edit-text"),
            Area::Commands if git => (
                Capability::ExternalProcess,
                ToolRisk::GitMutation,
                "git.write",
            ),
            Area::Commands => (
                Capability::ExternalProcess,
                ToolRisk::Process,
                "execution.argv",
            ),
            // These are modules. The table shows what happens once they are on.
            Area::Network => (Capability::Network, ToolRisk::ReadOnly, ""),
            Area::Computer => (Capability::ControlDesktop, ToolRisk::Mutation, ""),
        };
        let off = match switch {
            "" => policy.capability_enabled.is_empty(),
            switch => policy.capability_enabled.get(switch) != Some(&true),
        };
        if off {
            return Access::Off;
        }
        let id = Default::default;
        let request = AuthorizationRequest {
            policy: policy.clone(),
            capability,
            risk,
            tool_id: "tool".into(),
            target: "target".into(),
            binding: Sha256Digest("1".repeat(64)),
            tool_call_id: id(),
            run_id: id(),
            session_id: id(),
            project_id: id(),
            at: time::OffsetDateTime::UNIX_EPOCH,
            desktop_started: true,
        };
        match ExecutionAuthorizer::authorize(&request, &[]) {
            Err(_) => Access::Off,
            Ok(AuthorizationDecision::Prompt) => Access::Asks,
            Ok(_) => Access::Runs,
        }
    }

    #[test]
    fn the_table_says_what_the_runtime_does() {
        let registry = HarnessRegistry::built_in().expect("registry");
        for mode in Mode::SCALE.into_iter().chain(Mode::MORE) {
            let policy = registry
                .apply_execution_profile(&HarnessExecutionPolicy::default(), mode.id())
                .unwrap_or_else(|_| panic!("{}", mode.id()));
            for area in Area::ALL {
                for git in [false, true] {
                    assert_eq!(
                        mode.access(area),
                        decide(&policy, area, git),
                        "{mode:?} {area:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_switch_that_ends_the_questions_is_known_as_one() {
        let registry = HarnessRegistry::built_in().expect("registry");
        for mode in Mode::SCALE.into_iter().chain(Mode::MORE) {
            let policy = registry
                .apply_execution_profile(&HarnessExecutionPolicy::default(), mode.id())
                .unwrap_or_else(|_| panic!("{}", mode.id()));
            for tool in TOOLS {
                if registry.capability_is_enabled(&policy, tool.id) {
                    continue;
                }
                let Ok(next) = registry.owner_set_capability_enabled(&policy, tool.id, true) else {
                    // It needs another one first.
                    continue;
                };
                let freed = next.runs_without_asking() && !policy.runs_without_asking();
                assert_eq!(freed, mode.frees(tool), "{mode:?} {}", tool.id);
                if tool.module && mode.access(Area::Commands) != Access::Off {
                    assert_eq!(next.profile_id, policy.profile_id, "{mode:?} {}", tool.id);
                }
            }
        }
    }

    #[test]
    fn every_switch_of_the_runtime_is_in_the_list() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let snapshot = registry.snapshot(
            &LayoutProfile::default(),
            &HarnessExecutionPolicy::default(),
            &HarnessFacts::default(),
        );
        for (ix, tool) in TOOLS.iter().enumerate() {
            assert!(TOOLS[..ix].iter().all(|other| other.id != tool.id));
            assert!(
                snapshot
                    .capabilities
                    .iter()
                    .any(|known| known.id == tool.id),
                "{}",
                tool.id
            );
        }
        // These belong to a page of their own.
        let elsewhere = [
            "browser.reader",
            "module.images",
            "module.voice-input",
            "module.read-aloud",
            "module.learn-corrections",
            "module.widgets",
            "module.helpers",
        ];
        for known in snapshot.capabilities.iter().filter(|c| c.configurable) {
            assert!(
                elsewhere.contains(&known.id.as_str())
                    || TOOLS.iter().any(|tool| tool.id == known.id),
                "{} has no switch",
                known.id
            );
        }
    }
}
