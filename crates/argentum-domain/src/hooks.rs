// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Owner hooks: commands the owner writes to run before or after a tool call,
//! and at the start and end of a run. A hook is data kept only in the owner's
//! settings for one project. It is never read from the repository, prompt
//! text, model output, tool arguments, remote clients or paired devices. It
//! runs as an ordinary contained process, and adding it is the owner's yes to
//! exactly that command. See `docs/AGENT_MODULES.md`.

use serde::{Deserialize, Serialize};

pub const HOOKS_MODULE_ID: &str = "hooks";
/// The policy key that turns hooks on. It starts disabled.
pub const HOOKS_CAPABILITY: &str = "module.hooks";
pub const MAX_HOOKS: usize = 16;
pub const MAX_HOOK_ARGS: usize = 32;
pub const DEFAULT_HOOK_TIMEOUT_MS: u64 = 30_000;
pub const MAX_HOOK_TIMEOUT_MS: u64 = 300_000;
const MAX_ID_BYTES: usize = 64;
const MAX_PROGRAM_BYTES: usize = 512;
const MAX_ARG_BYTES: usize = 1024;
const MAX_TOOL_NAME_BYTES: usize = 64;

/// When a hook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HookPoint {
    /// Before a tool call. A failing hook stops that call.
    BeforeTool,
    /// After a tool call has finished, whatever its outcome.
    AfterTool,
    /// When a run starts. A failing hook stops the run before the model is called.
    RunStart,
    /// When a run ends, whatever its outcome. Its failure changes nothing.
    RunStop,
}

impl HookPoint {
    /// In the order in which they come.
    pub const ALL: [Self; 4] = [
        Self::RunStart,
        Self::BeforeTool,
        Self::AfterTool,
        Self::RunStop,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeTool => "before-tool",
            Self::AfterTool => "after-tool",
            Self::RunStart => "run-start",
            Self::RunStop => "run-stop",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|point| point.as_str() == text)
    }

    /// Whether the hook is about one tool call and may name a tool.
    pub const fn is_tool_point(self) -> bool {
        matches!(self, Self::BeforeTool | Self::AfterTool)
    }
}

/// One owner hook. `tool` limits a tool point to one model-facing tool name;
/// without it the hook runs for every tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentHook {
    pub id: String,
    pub point: HookPoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    pub program: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
}

const fn default_timeout_ms() -> u64 {
    DEFAULT_HOOK_TIMEOUT_MS
}

impl AgentHook {
    /// A hook for a command as it was typed, under a name that is still free. A tool
    /// counts only where there is one.
    pub fn typed(
        line: &str,
        point: HookPoint,
        tool: Option<&str>,
        timeout_ms: u64,
        taken: impl Fn(&str) -> bool,
    ) -> Result<Self, String> {
        let mut words = split_command(line).into_iter();
        let program = words.next().unwrap_or_default();
        let stem = program.rsplit(['/', '\\']).next().unwrap_or_default();
        let stem = stem.split('.').next().unwrap_or_default().to_lowercase();
        let mut name = String::new();
        for letter in stem.chars().take(40) {
            if letter.is_ascii_alphanumeric() {
                name.push(letter);
            } else if !name.is_empty() && !name.ends_with('-') {
                name.push('-');
            }
        }
        let name = match name.trim_end_matches('-') {
            "" => "command",
            name => name,
        };
        let free = (1..=MAX_HOOKS + 1)
            .map(|number| match number {
                1 => name.to_owned(),
                number => format!("{name}-{number}"),
            })
            .find(|id| !taken(id));
        let hook = Self {
            id: free.ok_or_else(|| format!("at most {MAX_HOOKS} hooks are allowed"))?,
            point,
            tool: tool.filter(|_| point.is_tool_point()).map(str::to_owned),
            program,
            args: words.collect(),
            timeout_ms,
        };
        hook.validate()?;
        Ok(hook)
    }

    /// The command on one line, as a person reads it.
    pub fn line(&self) -> String {
        let words = std::iter::once(&self.program).chain(&self.args);
        let words = words.map(|word| crate::widgets::quoted(word));
        words.collect::<Vec<_>>().join(" ")
    }

    /// Check one hook. Returns a reason a person can read.
    pub fn validate(&self) -> Result<(), String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= MAX_ID_BYTES
            && self
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if !id_ok {
            return Err("a hook id is 1 to 64 characters of a-z, 0-9 and dashes".into());
        }
        if self.program.trim().is_empty()
            || self.program.len() > MAX_PROGRAM_BYTES
            || self.program.chars().any(char::is_control)
        {
            return Err(format!(
                "hook {} needs a program of at most {MAX_PROGRAM_BYTES} characters",
                self.id
            ));
        }
        if self.args.len() > MAX_HOOK_ARGS
            || self
                .args
                .iter()
                .any(|arg| arg.len() > MAX_ARG_BYTES || arg.chars().any(char::is_control))
        {
            return Err(format!(
                "hook {} takes at most {MAX_HOOK_ARGS} arguments, each without control characters",
                self.id
            ));
        }
        match (&self.tool, self.point.is_tool_point()) {
            (Some(tool), true) => {
                let tool_ok = !tool.is_empty()
                    && tool.len() <= MAX_TOOL_NAME_BYTES
                    && tool.bytes().all(|byte| {
                        byte.is_ascii_lowercase()
                            || byte.is_ascii_digit()
                            || matches!(byte, b'_' | b'.' | b'-')
                    });
                if !tool_ok {
                    return Err(format!("hook {} names a tool that cannot exist", self.id));
                }
            }
            (Some(_), false) => {
                return Err(format!(
                    "hook {} names a tool, which only a tool hook can do",
                    self.id
                ))
            }
            (None, _) => {}
        }
        if self.timeout_ms == 0 || self.timeout_ms > MAX_HOOK_TIMEOUT_MS {
            return Err(format!(
                "hook {} needs a timeout from 1 to {MAX_HOOK_TIMEOUT_MS} milliseconds",
                self.id
            ));
        }
        Ok(())
    }
}

/// Splits a command as it was typed into words. Quotes hold a word with spaces together.
/// Nothing else is special: no shell reads it.
pub fn split_command(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let (mut word, mut quoted, mut open) = (String::new(), false, false);
    for letter in line.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                open = true;
            }
            letter if letter.is_whitespace() && !quoted => {
                if open || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                open = false;
            }
            letter => word.push(letter),
        }
    }
    if open || !word.is_empty() {
        words.push(word);
    }
    words
}

/// Check a whole list: at most `MAX_HOOKS`, unique ids, each hook valid.
pub fn validate_hooks(hooks: &[AgentHook]) -> Result<(), String> {
    if hooks.len() > MAX_HOOKS {
        return Err(format!("at most {MAX_HOOKS} hooks are allowed"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for hook in hooks {
        hook.validate()?;
        if !seen.insert(hook.id.as_str()) {
            return Err(format!("a hook named {} already exists", hook.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(id: &str, point: HookPoint) -> AgentHook {
        AgentHook {
            id: id.into(),
            point,
            tool: None,
            program: "check".into(),
            args: vec!["--quiet".into()],
            timeout_ms: DEFAULT_HOOK_TIMEOUT_MS,
        }
    }

    #[test]
    fn points_round_trip_through_their_names() {
        for point in [
            HookPoint::BeforeTool,
            HookPoint::AfterTool,
            HookPoint::RunStart,
            HookPoint::RunStop,
        ] {
            assert_eq!(HookPoint::parse(point.as_str()), Some(point));
        }
        assert_eq!(HookPoint::parse("before_tool"), None);
    }

    #[test]
    fn a_typed_command_becomes_a_hook_with_a_name_of_its_own() {
        let typed = |line: &str, point, taken: &[&str]| {
            AgentHook::typed(line, point, Some("edit_text"), 1_000, |id| {
                taken.contains(&id)
            })
        };
        let format = typed("cargo fmt --check", HookPoint::AfterTool, &[]).unwrap();
        assert_eq!((format.id.as_str(), format.args.len()), ("cargo", 2));
        assert_eq!(format.tool.as_deref(), Some("edit_text"));
        assert_eq!(format.line(), "cargo fmt --check");
        let line = "\"C:\\Program Files\\My Tool.exe\" \"two words\" \"\"";
        let tool = typed(line, HookPoint::RunStop, &["my-tool", "my-tool-2"]).unwrap();
        assert_eq!(tool.id, "my-tool-3");
        assert_eq!(tool.args, ["two words", ""]);
        // A run has no tool.
        assert_eq!(tool.tool, None);
        assert_eq!(tool.line(), line);
        assert_eq!(typed("?", HookPoint::RunStop, &[]).unwrap().id, "command");
        assert!(typed("  ", HookPoint::RunStop, &[]).is_err());
    }

    #[test]
    fn tool_names_only_on_tool_points() {
        let mut tool = hook("lint", HookPoint::BeforeTool);
        tool.tool = Some("execution.shell".into());
        assert!(tool.validate().is_ok());
        let mut run = hook("start", HookPoint::RunStart);
        run.tool = Some("read_text".into());
        assert!(run.validate().is_err());
        tool.tool = Some("Read Text".into());
        assert!(tool.validate().is_err());
    }

    #[test]
    fn rejects_bad_ids_programs_arguments_and_timeouts() {
        assert!(hook("Bad Id", HookPoint::RunStart).validate().is_err());
        assert!(hook("", HookPoint::RunStart).validate().is_err());
        let mut empty = hook("ok", HookPoint::RunStart);
        empty.program = "  ".into();
        assert!(empty.validate().is_err());
        let mut newline = hook("ok", HookPoint::RunStart);
        newline.args = vec!["a\nb".into()];
        assert!(newline.validate().is_err());
        let mut zero = hook("ok", HookPoint::RunStart);
        zero.timeout_ms = 0;
        assert!(zero.validate().is_err());
        zero.timeout_ms = MAX_HOOK_TIMEOUT_MS + 1;
        assert!(zero.validate().is_err());
    }

    #[test]
    fn lists_have_unique_ids_and_a_size_limit() {
        let hooks = vec![
            hook("one", HookPoint::RunStart),
            hook("one", HookPoint::RunStop),
        ];
        assert!(validate_hooks(&hooks).is_err());
        let many = (0..=MAX_HOOKS)
            .map(|index| hook(&format!("h{index}"), HookPoint::RunStart))
            .collect::<Vec<_>>();
        assert!(validate_hooks(&many).is_err());
        assert!(validate_hooks(&hooks[..1]).is_ok());
    }
}
