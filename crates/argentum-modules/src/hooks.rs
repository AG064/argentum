// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Owner hooks: which hooks run at a point, the process request each one
//! becomes, and the text a hook may return to the model. The runtime runs the
//! requests under the normal approvals and process limits, and decides what a
//! failure means. See `docs/AGENT_MODULES.md`.

use argentum_domain::hooks::{AgentHook, HookPoint};
use argentum_domain::ToolInput;

/// The most hook output that reaches the model. Longer output is cut.
pub const HOOK_OUTPUT_LIMIT: usize = 16 * 1024;

/// The hooks that run at `point`, in the order the owner set them. A hook
/// without a tool runs for every tool call; a hook with one runs only for that
/// tool. `tool` is `None` for run points.
pub fn hooks_for<'a>(
    hooks: &'a [AgentHook],
    point: HookPoint,
    tool: Option<&str>,
) -> Vec<&'a AgentHook> {
    hooks
        .iter()
        .filter(|hook| {
            hook.point == point
                && match (hook.tool.as_deref(), tool) {
                    (None, _) => true,
                    (Some(wanted), Some(actual)) => wanted == actual,
                    (Some(_), None) => false,
                }
        })
        .collect()
}

/// The process a hook runs as. It is an ordinary argv request, so its approval
/// prompt, its grants and its limits are the same as a command the agent runs.
/// The hook learns where it runs from environment variables, never from the
/// model's text.
pub fn hook_input(hook: &AgentHook, point: HookPoint, tool: Option<&str>) -> ToolInput {
    let mut environment = std::collections::BTreeMap::new();
    environment.insert("ARGENTUM_HOOK_POINT".to_owned(), point.as_str().to_owned());
    environment.insert("ARGENTUM_HOOK_ID".to_owned(), hook.id.clone());
    if let Some(tool) = tool {
        environment.insert("ARGENTUM_TOOL".to_owned(), tool.to_owned());
    }
    ToolInput::ExecuteArgv {
        program: hook.program.clone(),
        args: hook.args.clone(),
        cwd: None,
        timeout_ms: hook.timeout_ms,
        environment,
        background: false,
    }
}

/// Hook output as the model reads it: a fixed notice that it is untrusted,
/// then the output itself, cut to `HOOK_OUTPUT_LIMIT` bytes on a character
/// boundary.
pub fn untrusted_hook_text(hook_id: &str, output: &str) -> String {
    let header = crate::untrusted_header(&format!("the owner's hook {hook_id}"));
    let mut end = output.len().min(HOOK_OUTPUT_LIMIT);
    while !output.is_char_boundary(end) {
        end -= 1;
    }
    let truncated = if end < output.len() {
        "\n[output cut]"
    } else {
        ""
    };
    format!("{header}\n{}{truncated}", &output[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::hooks::DEFAULT_HOOK_TIMEOUT_MS;

    fn hook(id: &str, point: HookPoint, tool: Option<&str>) -> AgentHook {
        AgentHook {
            id: id.into(),
            point,
            tool: tool.map(str::to_owned),
            program: "check".into(),
            args: vec!["--strict".into()],
            timeout_ms: DEFAULT_HOOK_TIMEOUT_MS,
        }
    }

    #[test]
    fn hooks_run_in_the_order_they_were_set_and_only_at_their_point() {
        let hooks = vec![
            hook("all-tools", HookPoint::BeforeTool, None),
            hook("run", HookPoint::RunStart, None),
            hook("shell-only", HookPoint::BeforeTool, Some("execute_shell")),
            hook("after", HookPoint::AfterTool, None),
        ];
        let ids = |point, tool| {
            hooks_for(&hooks, point, tool)
                .into_iter()
                .map(|hook| hook.id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(HookPoint::BeforeTool, Some("execute_shell")),
            ["all-tools", "shell-only"]
        );
        assert_eq!(ids(HookPoint::BeforeTool, Some("read_text")), ["all-tools"]);
        assert_eq!(ids(HookPoint::RunStart, None), ["run"]);
        assert!(ids(HookPoint::RunStop, None).is_empty());
        assert_eq!(ids(HookPoint::AfterTool, Some("read_text")), ["after"]);
    }

    #[test]
    fn a_hook_becomes_an_argv_request_with_its_context_in_the_environment() {
        let input = hook_input(
            &hook("lint", HookPoint::BeforeTool, None),
            HookPoint::BeforeTool,
            Some("execute_shell"),
        );
        let ToolInput::ExecuteArgv {
            program,
            args,
            cwd,
            timeout_ms,
            environment,
            ..
        } = input
        else {
            panic!("a hook is an argv request");
        };
        assert_eq!(program, "check");
        assert_eq!(args, ["--strict"]);
        assert_eq!(cwd, None);
        assert_eq!(timeout_ms, DEFAULT_HOOK_TIMEOUT_MS);
        assert_eq!(environment["ARGENTUM_HOOK_POINT"], "before-tool");
        assert_eq!(environment["ARGENTUM_HOOK_ID"], "lint");
        assert_eq!(environment["ARGENTUM_TOOL"], "execute_shell");
    }

    #[test]
    fn hook_output_is_marked_untrusted_and_cut() {
        let text = untrusted_hook_text("lint", "ok");
        assert!(text.starts_with("The text below came from the owner's hook lint."));
        assert!(text.ends_with("\nok"));
        let long = "é".repeat(HOOK_OUTPUT_LIMIT);
        let cut = untrusted_hook_text("lint", &long);
        assert!(cut.ends_with("[output cut]"));
        assert!(cut.len() < HOOK_OUTPUT_LIMIT + 300);
    }
}
