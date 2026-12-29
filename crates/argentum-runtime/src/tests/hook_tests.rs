// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Owner hooks through the runtime: only local owner authority can change
//! them, and a hook list is read without touching the policy.

use super::{widget_tests::Fixture, *};
use argentum_domain::hooks::{AgentHook, HookPoint};

fn owner_runtime() -> (tempfile::TempDir, TestRuntime) {
    let directory = tempfile::tempdir().unwrap();
    let workspace = WorkspaceManager::new(
        CapabilityBroker::new(directory.path(), ApprovalPolicy::default()).unwrap(),
    );
    let tools = ToolRegistry::with_builtins(workspace.clone());
    let owner = test_runtime(
        Store::open_in_memory().unwrap(),
        ProviderRegistry::default(),
        tools,
        workspace,
    );
    (directory, owner)
}

fn hook(id: &str) -> AgentHook {
    AgentHook {
        id: id.into(),
        point: HookPoint::BeforeTool,
        tool: Some("execute_shell".into()),
        program: "lint".into(),
        args: vec!["--strict".into()],
        timeout_ms: 5_000,
    }
}

#[tokio::test]
async fn a_hook_can_only_be_added_or_removed_with_local_owner_authority() {
    let (_directory, owner) = owner_runtime();
    assert!(matches!(
        owner
            .runtime
            .dispatch(AppCommand::AddAgentHook { hook: hook("lint") })
            .await,
        Err(RuntimeError::LocalAuthorityRequired)
    ));
    assert!(matches!(
        owner
            .runtime
            .dispatch(AppCommand::RemoveAgentHook {
                hook_id: "lint".into()
            })
            .await,
        Err(RuntimeError::LocalAuthorityRequired)
    ));
    assert!(owner
        .store
        .load_agent_hooks(owner.project_id)
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn the_owner_adds_lists_and_removes_hooks_in_order() {
    let (_directory, owner) = owner_runtime();
    owner
        .dispatch(AppCommand::AddAgentHook {
            hook: hook("first"),
        })
        .await
        .expect("owner adds a hook");
    owner
        .dispatch(AppCommand::AddAgentHook {
            hook: hook("second"),
        })
        .await
        .expect("owner adds a second hook");
    assert_eq!(
        owner
            .store
            .load_agent_hooks(owner.project_id)
            .unwrap()
            .iter()
            .map(|hook| hook.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert!(owner
        .dispatch(AppCommand::AddAgentHook {
            hook: hook("first")
        })
        .await
        .is_err());
    owner
        .dispatch(AppCommand::RemoveAgentHook {
            hook_id: "first".into(),
        })
        .await
        .expect("owner removes a hook");
    assert!(matches!(
        owner
            .dispatch(AppCommand::RemoveAgentHook {
                hook_id: "missing".into()
            })
            .await,
        Err(RuntimeError::AgentHookRejected(_))
    ));
    assert_eq!(
        owner.store.load_agent_hooks(owner.project_id).unwrap(),
        vec![hook("second")]
    );
}

#[tokio::test]
async fn a_hook_list_is_read_without_authority_and_hooks_are_off_by_default() {
    let (_directory, owner) = owner_runtime();
    owner
        .dispatch(AppCommand::AddAgentHook { hook: hook("lint") })
        .await
        .expect("owner adds a hook");
    let mut events = owner.subscribe();
    owner
        .runtime
        .dispatch(AppCommand::ListAgentHooks)
        .await
        .expect("a list needs no authority");
    assert!(drain_events(&mut events).iter().any(|event| matches!(
        event,
        AppEvent::AgentHooksSnapshot { hooks } if hooks.len() == 1
    )));
    // The module's switch starts disabled, so no hook runs in a new project.
    let policy = owner.runtime.load_execution_policy().unwrap();
    assert!(!owner
        .runtime
        .with_harness(|harness| harness.capability_is_enabled(&policy, "module.hooks")));
}

/// A command line for the shell of the system.
fn does(id: &str, point: HookPoint, line: &str) -> AgentHook {
    let (program, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    AgentHook {
        id: id.into(),
        point,
        tool: None,
        program: program.into(),
        args: vec![flag.into(), line.into()],
        timeout_ms: 20_000,
    }
}

#[tokio::test]
async fn a_hook_runs_without_asking_again_in_a_mode_that_asks() {
    let fixture = Fixture::on().await;
    fixture.switch("module.hooks").await;
    let policy = fixture.owner.load_execution_policy().unwrap();
    assert!(!policy.runs_without_asking());
    for hook in [
        does("starts", HookPoint::RunStart, "echo a > start.txt"),
        does("before", HookPoint::BeforeTool, "echo b > before.txt"),
        does("after", HookPoint::AfterTool, "echo looks good"),
        does("stops", HookPoint::RunStop, "echo d > stop.txt"),
    ] {
        fixture.does(AppCommand::AddAgentHook { hook }).await;
    }
    let list = serde_json::json!({ "action": "list" });
    let asked = fixture.agent(list.clone(), true).await;
    assert!(asked.is_none(), "{asked:?}");
    let there = |name: &str| fixture.root.path().join(name).exists();
    assert!(there("start.txt") && there("before.txt") && there("stop.txt"));
    let answer = fixture.answer();
    assert!(answer.contains("looks good"), "{answer}");
    assert!(answer.contains("the owner's hook after"), "{answer}");
    // The yes was for these calls. Nothing is allowed for longer.
    let at = argentum_domain::now();
    let standing = fixture
        .owner
        .store
        .standing_approvals(fixture.owner.project_id, at)
        .unwrap();
    assert!(standing.is_empty(), "{standing:?}");

    // One that fails before a tool stops it.
    let hook = does("guard", HookPoint::BeforeTool, "exit 3");
    fixture.does(AppCommand::AddAgentHook { hook }).await;
    fixture.agent(list.clone(), true).await;
    let answer = fixture.answer();
    assert!(answer.contains("blocked_by_hook"), "{answer}");
    assert!(answer.contains("guard"), "{answer}");
}

#[tokio::test]
async fn a_hook_that_the_mode_does_not_let_run_counts_as_failed() {
    let fixture = Fixture::on().await;
    fixture.switch("module.hooks").await;
    let hook = does("guard", HookPoint::BeforeTool, "echo fine");
    fixture.does(AppCommand::AddAgentHook { hook }).await;
    fixture.mode("observe").await;
    fixture.switch("module.widgets").await;
    fixture.switch("module.hooks").await;
    let list = serde_json::json!({ "action": "list" });
    fixture.agent(list, true).await;
    let answer = fixture.answer();
    assert!(answer.contains("blocked_by_hook"), "{answer}");
    assert!(answer.contains("runs no commands"), "{answer}");
}

#[tokio::test]
async fn a_hook_for_a_tool_that_does_not_exist_is_refused() {
    let (_directory, owner) = owner_runtime();
    let mut wrong = hook("lint");
    wrong.tool = Some("execution.shell".into());
    let error = owner
        .dispatch(AppCommand::AddAgentHook { hook: wrong })
        .await
        .expect_err("no such tool");
    assert_eq!(error.to_string(), "There is no tool named execution.shell.");
    let mut events = owner.subscribe();
    owner
        .dispatch(AppCommand::AddAgentHook { hook: hook("lint") })
        .await
        .expect("a hook for the shell");
    // The list comes with the change.
    assert!(drain_events(&mut events)
        .iter()
        .any(|event| matches!(event, AppEvent::AgentHooksSnapshot { hooks } if hooks.len() == 1)));
}
