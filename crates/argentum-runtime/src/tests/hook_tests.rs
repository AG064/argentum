// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Owner hooks through the runtime: only local owner authority can change
//! them, and a hook list is read without touching the policy.

use super::*;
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
        tool: Some("execution.shell".into()),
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
