// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Every action of the window before this one, by the place it has here. An action that
//! is added to the old window while both exist fails this until somebody gives it a
//! place, so none is lost on the way. The file goes together with the old window.

use std::collections::BTreeSet;

const OLD: &str = include_str!("../../../../ui/workbench/state.slint");

const MOVED: [(&str, &str); 21] = [
    (
        "First start",
        "first_run_choose first_run_finish first_run_save_server",
    ),
    (
        "Sidebar and search",
        "new_session search_sessions select_session set_session_filter rename_session \
         set_session_pinned set_session_archived export_session fork_session toggle_drawer \
         palette_query palette_run search_modules open_settings",
    ),
    (
        "Projects",
        "open_workspace choose_workspace_folder open_default_workspace use_app_workspace \
         refresh_workspace_access",
    ),
    (
        "Message box",
        "submit_task cancel_run draft_edited restore_draft forget_drafts attach_files \
         paste_attachments remove_attachment open_attachment close_attachment_preview \
         set_session_model select_provider_model ensure_provider_models cycle_thinking_mode \
         set_thinking_mode select_execution_profile toggle_voice toggle_live \
         refresh_skill_catalog inspect_skill",
    ),
    (
        "Above the message box",
        "queue_prompt queue_preview edit_queued remove_queued clear_queue send_next_queued \
         steer_run limit_continue limit_dismiss limit_wait approve_tool reject_tool",
    ),
    (
        "Goal",
        "set_goal clear_goal pause_goal resume_goal configure_goal_criteria \
         configure_goal_limits attest_goal supervise_goal deliver_goal confirm_goal_report \
         dismiss_goal_report",
    ),
    (
        "Conversation",
        "copy_text selection_text reply_with_quote new_chat_with_quote clarify_quote \
         reuse_text read_aloud load_earlier_messages load_later_messages \
         show_latest_messages open_link row_open set_row_open wide_table_at \
         report_wide_table",
    ),
    (
        "Panel, Work",
        "set_panel_visible set_inspector_surface refresh_trajectory load_run_diagnostics \
         load_run_result load_accounting",
    ),
    (
        "Panel, Changes",
        "load_change_diff request_restore load_change_recovery request_recovery_restore \
         retry_change_recovery git_refresh git_select",
    ),
    ("Panel, Files", "files_open_dir files_preview files_up"),
    (
        "Panel, Context",
        "load_context compact_context drop_newest_messages drop_oldest_messages",
    ),
    (
        "Panel, Reader",
        "browser_back browser_forward browser_go browser_reload refresh_browser_status",
    ),
    (
        "General",
        "update_check update_download update_install report_problem scan_imports \
         toggle_import import_ticked undo_ui_change toast_undo ui_reset",
    ),
    (
        "Appearance",
        "ui_set_density ui_set_panel_side ui_set_preset ui_set_user_bubbles ui_step_font \
         ui_step_radius set_status_item persist_layout set_harness_surface_visibility \
         select_harness_profile",
    ),
    (
        "Models",
        "add_provider_preset refresh_provider_presets select_provider_preset \
         select_provider_profile save_provider_profile save_provider_credential \
         clear_provider_credential probe_provider refresh_provider_models \
         validate_provider_endpoint validate_provider_label validate_provider_model \
         save_provider_budget reset_provider_budget set_provider_context load_model_tiers \
         set_step_model set_session_titles",
    ),
    (
        "Models, Local models",
        "local_run_choose local_run_start local_run_stop local_run_cancel local_run_refresh \
         install_and_load_local_model unload_local_model set_local_preset \
         set_local_backend_enabled market_set_token market_clear_token market_measure \
         market_open_report market_close_report",
    ),
    (
        "Agent",
        "load_instructions memory_refresh memory_save memory_delete learning_add \
         learning_approve learning_compare learning_draft learning_refresh learning_remove \
         learning_roll_back learning_stop refresh_verification review_verification_runner \
         approve_verification_runner cancel_verification_review voice_list voice_sample \
         voice_set own_voice_remove",
    ),
    (
        "Permissions",
        "refresh_harness set_harness_capability_enabled set_harness_module \
         refresh_tool_catalog refresh_approval_grants revoke_approval_grant",
    ),
    (
        "Usage and limits",
        "load_limits save_limits limits_use_defaults set_spend_limit set_usage_currency \
         set_usage_refresh usage_refresh load_balance add_usage_source remove_usage_source \
         save_model_price",
    ),
    (
        "Devices",
        "device_confirm device_connect device_forget device_listen device_refresh \
         device_set_remote",
    ),
    (
        "Marketplace",
        "market_open market_back market_search market_choose market_download market_cancel \
         market_discard addon_choose addon_install addon_cancel addon_remove \
         list_extensions refresh_desktop_status",
    ),
];

/// Left out on purpose, with the reason.
const LEFT_OUT: [(&str, &str); 4] = [
    ("open_all_files_settings", "opens a page of Android"),
    ("open_phone_use_settings", "opens a page of Android"),
    ("refresh_phone_use", "asks Android"),
    // Reported speeds come with each version. The list had no entry yet.
    ("market_refresh_speeds", "a list without entries"),
];

#[test]
fn every_action_of_the_window_before_has_a_place() {
    let old: BTreeSet<&str> = OLD
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("pure ").unwrap_or(line);
            let name = line.strip_prefix("callback ")?;
            name.split(['(', ';', ' ']).next()
        })
        .collect();
    assert!(old.len() > 200, "{}", old.len());
    let mut new = BTreeSet::new();
    let moved = MOVED.iter().flat_map(|(_, names)| names.split_whitespace());
    for name in moved.chain(LEFT_OUT.iter().map(|(name, _)| *name)) {
        assert!(new.insert(name), "{name} is there twice");
    }
    let without: Vec<_> = old.difference(&new).collect();
    assert!(without.is_empty(), "no place yet: {without:?}");
    let gone: Vec<_> = new.difference(&old).collect();
    assert!(gone.is_empty(), "not in the old window: {gone:?}");
}
