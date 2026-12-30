// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Pictures of the window without showing it. Only in builds with the `pictures`
//! feature: `argentum-desktop --pictures FOLDER [NAME]`.
//!
//! The window is real, so the pictures come from the same drawing code people see.
//! It is never shown, never takes the keyboard and never touches the clipboard.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use argentum_view::{
    access::Mode,
    desk::{News, Order},
    domain::{
        AppEvent, ApprovalRequest, ApprovalScope, Capability, Goal, GoalCompletionReport,
        GoalReportStatus, Sha256Digest, TaskLifecycle, UiPreferences, VerificationRunnerId,
        code::{CODE_TOOL, IDLE_MINUTES, RUST},
        questions::{AskedChoice, AskedQuestion},
    },
    goal::Aim,
    jobs::{FoundModel, Report, Step, Update},
    market::{By, Kind},
    panel::Tab,
    say::Language,
    settings::Place,
};
use gpui::{
    AppContext, AsyncApp, Bounds, Context, Pixels, Size, Window, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};

use uuid::Uuid;

use crate::{
    icons,
    market::{At, Market},
    prepare,
    shell::{Open, Shell},
    theme::Theme,
};

type Set = fn(&mut Shell, &mut Window, &mut Context<Shell>);

struct Scene {
    name: &'static str,
    preset: &'static str,
    scale: f32,
    size: (f32, f32),
    set: Set,
}

const fn scene(
    name: &'static str,
    preset: &'static str,
    scale: f32,
    size: (f32, f32),
    set: Set,
) -> Scene {
    Scene {
        name,
        preset,
        scale,
        size,
        set,
    }
}

const WIDE: (f32, f32) = (1280., 840.);

fn home(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
}

fn chat(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
}

fn first(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(0, cx);
    shell.chat().update(cx, |chat, _| {
        chat.list().scroll_to(gpui::ListOffset::default());
    });
}

/// The window as it is where the system draws no frame.
fn framed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    crate::frame::pretend(true);
    first(shell, window, cx);
}

fn framed_goal(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    crate::frame::pretend(true);
    goal_dialog(shell, window, cx);
}

/// The chat stands in its middle, so it runs under the title and the message box.
fn middle(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(0, cx);
    shell.chat().update(cx, |chat, _| {
        chat.list().scroll_to(gpui::ListOffset {
            item_ix: 0,
            offset_in_item: px(150.),
        });
    });
}

/// A run that three helpers worked for.
fn helpers(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(4, cx);
    shell.chat().update(cx, |chat, cx| chat.open_work(1, cx));
}

fn helpers_open(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(4, cx);
    shell.chat().update(cx, |chat, cx| {
        chat.open_all(1, cx);
        chat.list().scroll_to(gpui::ListOffset {
            item_ix: 1,
            offset_in_item: px(0.),
        });
    });
}

fn helpers_live(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_helpers(cx);
}

fn question(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_question(cx);
}

/// A command that is longer than its box.
fn long_question(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    use argentum_view::domain::{ApprovalRequest, ApprovalScope, Capability, Sha256Digest};
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let lines = (1..=24).map(|ix| format!("Copy-Item logs\\day-{ix}.txt backup\\day-{ix}.txt\n"));
    let lines: String = lines.collect();
    let request = ApprovalRequest {
        id: Default::default(),
        run_id,
        tool_id: "execute_shell".into(),
        action: "Execute explicit shell command".into(),
        target: format!(
            "{lines}\n[512 more bytes not shown]\ncwd tools; timeout 120000 ms; environment RUST_LOG"
        ),
        binding: Sha256Digest(String::new()),
        reason: "Argentum requested permission to execute explicit shell command.".into(),
        capabilities: vec![Capability::ExecuteShell],
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    event(shell, AppEvent::ApprovalRequested(request), cx);
    shell.wait_to_answer();
}

fn scope(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_question(cx);
    shell.open = Some(Open::Wider);
}

fn models(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.show_open(Open::Models, window, cx);
}

fn live(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
}

fn beside(shell: &mut Shell, tab: Tab, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_panel(Some(tab), cx);
}

fn panel_work(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    beside(shell, Tab::Work, cx);
}

fn panel_live(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    shell.show_panel(Some(Tab::Work), cx);
}

fn panel_changes(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.review(1, cx);
}

fn an_aim() -> Aim {
    let mut aim = Aim {
        text: "Import 100,000 rows in under 3 seconds and keep the order".into(),
        checks: vec![VerificationRunnerId::CargoTestLocked],
        ..Aim::default()
    };
    aim.limit(0, Some(60));
    aim
}

fn goal_works(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    shell.give_goal(&an_aim(), 12, |_| {}, cx);
    shell.unfold_goal(cx);
}

/// Four chats at once: one works, one has a goal, one asks, and one was just started.
fn at_work(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    shell.show_session(0, cx);
    shell.give_goal(&an_aim(), 12, |_| {}, cx);
    shell.start_for_picture("Go through the checklist", cx);
    shell.show_session(3, cx);
    shell.start_for_picture("Which lint is it, and is it right?", cx);
    shell.show_session(2, cx);
    shell.start_for_picture("Try the provider check three times", cx);
    let run_id = shell.desk().working().expect("a run that works");
    let question = ApprovalRequest {
        id: Uuid::new_v4(),
        run_id,
        tool_id: "execute_shell".into(),
        action: "Run a command".into(),
        target: "cargo test -p argentum-providers".into(),
        binding: Sha256Digest(String::new()),
        reason: String::new(),
        capabilities: vec![Capability::ExecuteShell],
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    let lifecycle = TaskLifecycle::WaitingForApproval;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    event(shell, AppEvent::ApprovalRequested(question), cx);
    shell.show_session(1, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

/// The same with the list folded away.
fn folded(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    at_work(shell, window, cx);
    shell.show_sidebar(false, window);
}

fn folded_home(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    at_work(shell, window, cx);
    shell.show_home(cx);
    shell.show_sidebar(false, window);
}

fn drawer_at_work(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    at_work(shell, window, cx);
    shell.show_sidebar(true, window);
}

fn list_and_panel(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    at_work(shell, window, cx);
    shell.show_panel(Some(Tab::Work), cx);
}

fn app_menu(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    at_work(shell, window, cx);
    shell.show_open(Open::App, window, cx);
}

fn folder_menu(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    at_work(shell, window, cx);
    shell.show_open(Open::Projects, window, cx);
}

/// All chats by day, those of other folders with the folder's name.
fn list_by_day(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let settings = shell.settings().clone();
    settings.update(cx, |settings, cx| {
        settings.choose_word("look.chats", "day", cx);
    });
    at_work(shell, window, cx);
}

fn list_apart(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let settings = shell.settings().clone();
    settings.update(cx, |settings, cx| {
        settings.choose_word("look.panes", "separate", cx);
    });
    list_and_panel(shell, window, cx);
}

fn panel_at_left(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let settings = shell.settings().clone();
    settings.update(cx, |settings, cx| {
        settings.choose_word("look.side-panel", "left", cx);
    });
    list_and_panel(shell, window, cx);
}

fn goal_waits(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.give_goal(&an_aim(), 12, |_| {}, cx);
}

fn goal_done(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let aim = Aim {
        checks: Vec::new(),
        ..an_aim()
    };
    let report = |goal: &mut Goal| {
        goal.completion_report = Some(GoalCompletionReport {
            run_id: Uuid::new_v4(),
            status: GoalReportStatus::Complete,
            summary: "100,000 rows take 2.1 seconds now, and the order stays as it was. A test \
                      covers both."
                .into(),
            reported_at: time::OffsetDateTime::now_utc(),
        });
    };
    shell.give_goal(&aim, 41, report, cx);
}

fn goal_dialog(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let aim = an_aim();
    shell.aim_for_picture(&aim.text, aim.checks, false, window, cx);
}

fn goal_limits(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let aim = an_aim();
    shell.aim_for_picture(&aim.text, aim.checks, true, window, cx);
}

/// A goal that works by itself, in the chat where it was set.
fn goal_run(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.set_goal_for_picture(an_aim(), cx);
}

fn panel_restore(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.restore_run(0, cx);
}

fn panel_files(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    beside(shell, Tab::Files, cx);
    shell.unfold_for_picture(
        &[
            "crates",
            "crates/argentum-store",
            "crates/argentum-store/src",
        ],
        cx,
    );
}

fn panel_file(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    beside(shell, Tab::Files, cx);
    shell.look_for_picture("crates/argentum-store/src/import.rs", cx);
}

/// The bar under the message box with everything it can show.
fn status(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    let settings = shell.settings().clone();
    for item in [
        "shown.status-bar",
        "bar.cost",
        "bar.limits",
        "bar.cache_hits",
    ] {
        settings.update(cx, |settings, cx| settings.turn_on(item, cx));
    }
    shell.show_session(1, cx);
}

/// The mark of a local model in memory, pressed.
fn in_memory(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_open(crate::shell::Open::Memory, window, cx);
}

/// A plan with allowances: its limits are in the bar and in the sidebar.
fn allowances(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    status(shell, window, cx);
    let AppEvent::UsageLoaded { report, .. } = argentum_sample::left("opencode-go") else {
        return;
    };
    let event = AppEvent::UsageLoaded {
        profile_id: "deepseek".into(),
        report,
        error: String::new(),
    };
    shell.hear(vec![News::Event(Box::new(event))], cx);
}

fn reads_page(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    let command = argentum_view::domain::AppCommand::SetHarnessCapabilityEnabled {
        capability_id: argentum_view::desk::READER.into(),
        enabled: true,
    };
    shell.show_session(1, cx);
    shell.pass_for_picture(Order::App(command), cx);
    beside(shell, Tab::Reader, cx);
}

fn page_there(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    reads_page(shell, window, cx);
    shell.open_link("https://example.com/transactions", cx);
}

fn page_gone(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    page_there(shell, window, cx);
    shell.open_link("https://nowhere.example/", cx);
}

/// Puts sample widgets where they belong. `allowed` may run or read what they want.
fn show_widgets(shell: &mut Shell, ids: &[&str], allowed: &[&str], cx: &mut Context<Shell>) {
    use argentum_view::domain::AppCommand;
    shell.carry_for_picture(None, cx);
    let kept = argentum_sample::widgets::examples().into_iter();
    for kept in kept.filter(|kept| ids.contains(&kept.widget.id.as_str())) {
        let (id, source) = (kept.widget.id.clone(), kept.widget.source.clone());
        let kept = Box::new(kept);
        shell.pass_for_picture(Order::App(AppCommand::SaveWidget { kept }), cx);
        if let Some(source) = source.filter(|_| allowed.contains(&id.as_str())) {
            shell.pass_for_picture(Order::App(AppCommand::AllowWidget { id, source }), cx);
        }
    }
}

const AROUND: [&str; 7] = [
    "tests", "release", "import", "size", "review", "commit", "build",
];

fn widgets(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &AROUND[..6], &["commit"], cx);
    shell.show_session(1, cx);
    shell.show_panel(Some(Tab::Widgets), cx);
    shell.open_row("review", cx);
}

fn widgets_home(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &["tests", "week", "issues"], &["issues"], cx);
}

fn widgets_ask(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &["week", "issues", "commit", "build"], &[], cx);
    shell.peek_at("commit", cx);
}

fn widgets_menu(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &["tests", "release", "build"], &[], cx);
    shell.show_session(1, cx);
    shell.show_widget_menu("build", false, cx);
}

fn widgets_places(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &["tests", "release", "build"], &[], cx);
    shell.show_session(1, cx);
    shell.show_widget_menu("tests", true, cx);
}

/// One is carried, so the places show where it can go.
fn widgets_carried(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &["tests", "release", "review"], &[], cx);
    shell.show_session(1, cx);
    shell.carry_for_picture(Some("tests"), cx);
}

fn provider_left(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_settings(Some(Place::Models), window, cx);
    let settings = shell.settings().clone();
    settings.update(cx, |settings, cx| {
        settings.show_provider("deepseek", window, cx)
    });
}

fn panel_context(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    beside(shell, Tab::Context, cx);
}

/// A sent message is in the message box to be sent anew.
fn edits(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.rewrite(1, window, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

/// The first of two messages is written anew, so the second one goes.
fn edits_first(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.rewrite(0, window, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to(1, cx));
}

/// Buttons beside a message that took the place of another.
fn sent_anew(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.sample().change_the_past(1, true);
    shell.show_session(1, cx);
    shell.chat().update(cx, |chat, cx| {
        chat.shows_beside = true;
        chat.go_to(1, cx);
    });
}

/// Three messages were taken back, and nothing was sent instead.
fn taken_back(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.sample().change_the_past(1, false);
    shell.show_session(1, cx);
}

/// The model does not read the first message.
fn left_out(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.sample().leave_first_out(1);
    beside(shell, Tab::Context, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to(0, cx));
}

/// A plan that waits for the word to start.
fn planned(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    let chat = shell.sample().plan_a_chat();
    shell.plan_with_for_picture(cx);
    shell.show_chat(chat, cx);
}

/// Where the chat stands, above the message box.
fn place(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.show_open(Open::Place, window, cx);
}

fn worktree(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(2, cx);
    shell.show_open(Open::Place, window, cx);
}

fn worktree_goes(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    worktree(shell, window, cx);
    shell.removes = true;
}

fn worktree_away(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    worktree(shell, window, cx);
    shell.with_worktree(argentum_view::desk::Desk::remove_worktree, cx);
    shell.show_panel(Some(Tab::Files), cx);
    shell.show_open(Open::Place, window, cx);
}

fn worktree_brought(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    worktree(shell, window, cx);
    shell.with_worktree(argentum_view::desk::Desk::bring_changes, cx);
}

fn recap(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.recap_for_picture(cx);
}

/// The end of a run that committed its work, before and after the commit is taken back.
fn committed(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
}

fn undone(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.undo_for_picture(cx);
}

/// The message box with nothing in it, with a message, and while the agent works.
fn box_empty(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
}

fn box_written(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    cx.defer_in(window, |shell, window, cx| {
        let field = shell.field().clone();
        field.update(cx, |field, cx| {
            field.write("Show progress while the import runs", window, cx);
        });
    });
}

fn box_works(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    cx.defer_in(window, |shell, window, cx| {
        let field = shell.field().clone();
        field.update(cx, |field, cx| field.write("And add a test", window, cx));
    });
}

/// The models, for the chat or for the plans.
fn box_models(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_open(Open::Models, window, cx);
}

fn box_models_big(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let settings = shell.settings().clone();
    settings.update(cx, |settings, cx| {
        settings.choose_amount("look.text-size", 140, cx)
    });
    box_models(shell, window, cx);
}

fn box_plan_models(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    planned(shell, window, cx);
    shell.show_open(Open::Models, window, cx);
}

/// The permissions, with the switch for a plan first.
fn plan_switch(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    planned(shell, window, cx);
    shell.show_open(Open::Modes, window, cx);
}

/// A chat that goes on from another.
fn goes_on(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    let chat = shell.sample().make_later_chat(1);
    shell.show_chat(chat, cx);
}

/// A part of an answer is selected, and the bar for it is open.
fn picks(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(0, cx);
    shell.chat().update(cx, |chat, cx| {
        chat.list().scroll_to(gpui::ListOffset::default());
        chat.pick_for_picture(window, cx);
    });
}

fn asks_aside(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let part = "The insert loop is the only place that knows the count.";
    shell.open_aside(Some(part), window, cx);
}

/// Two questions beside the chat, the first one about a part of it.
fn answers_aside(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    asks_aside(shell, window, cx);
    shell.aside_for_picture(&["", "Does it cost memory?"], cx);
}

fn quoted_text(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let part = "> The insert loop is the only place that knows the count.\n\nThen show it there.";
    shell.send_for_picture(part, cx);
}

/// Older messages were summed up in this chat.
fn marks(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.sum_up_for_picture(cx);
    shell.chat().update(cx, |chat, cx| {
        chat.read_marks(cx);
        chat.go_to_end(cx);
    });
}

/// The menu of a sent message.
fn message_menu(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.chat().update(cx, |chat, cx| {
        chat.go_to_end(cx);
        chat.open_more(1, cx);
    });
}

fn asks_to_sum(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.ask_to_sum_at(1, true, window, cx);
}

fn asks_to_sum_with_note(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    asks_to_sum(shell, window, cx);
    let note = "The numbers of the measurements, and why the loop was not split.";
    shell.note_for_test(note, window, cx);
}

/// A summary of the last messages, which can be undone.
fn part_summed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.sum_part_for_picture(1, window, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn selected(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    first(shell, window, cx);
    shell.chat().update(cx, |chat, cx| chat.select_all(cx));
}

fn opened(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(0, cx);
    shell.chat().update(cx, |chat, cx| {
        chat.open_all(0, cx);
        chat.list().scroll_to(gpui::ListOffset::default());
    });
}

fn drawer(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_sidebar(true, window);
}

fn typed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.field().update(cx, |field, cx| {
        field.write(
            "Проверь импорт и покажи ход работы.\nTäna õhtul on vaja uus versioon välja anda.\n\nKeep the old format readable, and tell me if a row is skipped.",
            window,
            cx,
        )
    });
}

fn modes(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.show_open(Open::Modes, window, cx);
}

/// One provider gave no list, and says why.
fn models_trouble(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    models(shell, window, cx);
    let order = Box::new(argentum_view::domain::AppCommand::ListProviderModels {
        provider_id: "anthropic".into(),
    });
    let error = "provider returned HTTP 401".into();
    shell.hear_one(News::Failed { order, error }, cx);
}

fn full_mode(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.show_wanted(Mode::FullAccess);
}

fn projects_menu(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.show_open(Open::Projects, window, cx);
}

fn chat_menu(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let chat = shell.desk().open().expect("an open chat");
    shell.show_open(Open::Chat(chat), window, cx);
}

fn title_menu(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let chat = shell.desk().open().expect("an open chat");
    shell.show_open(Open::Title(chat), window, cx);
}

fn rename(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_rename(1, window, cx);
}

fn event(shell: &mut Shell, event: AppEvent, cx: &mut Context<Shell>) {
    shell.hear_one(News::Event(Box::new(event)), cx);
}

/// A run with a plan, and messages that wait for it.
fn waits(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let titles = [
        ("Find where the rows are written", true),
        ("Report progress from the loop", true),
        ("Add a test for uneven batches", false),
        ("Run the tests of the store", false),
    ];
    let steps =
        titles
            .iter()
            .enumerate()
            .map(|(ix, (title, complete))| argentum_view::domain::PlanStep {
                id: format!("stage-{ix}"),
                title: (*title).into(),
                detail: String::new(),
                complete: *complete,
                blocked: false,
            });
    let steps = steps.collect();
    event(shell, AppEvent::PlanUpdated { run_id, steps }, cx);
    let now = crate::shell::now_ms();
    shell
        .desk()
        .send("Use rows, not percent, for small files", now);
    shell
        .desk()
        .send_after("Then write the release note for this", now);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn plan(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    waits(shell, window, cx);
    shell.show_plan();
}

fn asks_back(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let ask = |text: &str, choices: &[&str], several| AskedQuestion {
        text: text.into(),
        choices: choices
            .iter()
            .map(|choice| AskedChoice::read(choice))
            .collect(),
        several,
    };
    let questions = vec![
        ask(
            "Two tables hold old sessions. Which one should the import read?",
            &[
                "(Recommended) sessions_v1, which has every session since March",
                "archive, which is smaller and has no attachments",
                "Both, and keep the newer row where they differ",
            ],
            false,
        ),
        ask(
            "What should happen to rows that cannot be read?",
            &[
                "(Recommended) Skip them and list them at the end of the import",
                "Stop at the first one",
                "Write them to a file of their own, so nothing is lost and they can be repaired by hand later",
            ],
            false,
        ),
        ask(
            "Which columns can go?",
            &["legacy_id", "imported_by", "checksum"],
            true,
        ),
    ];
    let question = AppEvent::QuestionAsked {
        run_id,
        question: questions[0].text.clone(),
        choices: Vec::new(),
        questions,
    };
    event(shell, question, cx);
    let lifecycle = TaskLifecycle::Complete;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn asks_second(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    asks_back(shell, window, cx);
    shell.desk().choose_answer(0);
    shell.desk().answer_question(crate::shell::now_ms());
    shell.desk().choose_answer(2);
}

/// With more than one answer, and one of one's own.
fn asks_third(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    asks_second(shell, window, cx);
    shell.desk().answer_question(crate::shell::now_ms());
    shell.desk().choose_answer(0);
    shell.desk().choose_answer(1);
    shell
        .desk()
        .write_answer("source, once the new one is filled");
}

fn asks_folded(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    asks_second(shell, window, cx);
    shell.desk().fold_question();
}

/// Only words can answer this one.
fn asks_words(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let question = AppEvent::QuestionAsked {
        run_id,
        question: "What should the new command be called?".into(),
        choices: Vec::new(),
        questions: Vec::new(),
    };
    event(shell, question, cx);
    let lifecycle = TaskLifecycle::Complete;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn answered(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    asks_third(shell, window, cx);
    shell.desk().answer_question(crate::shell::now_ms());
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn asks_for_code(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let question = ApprovalRequest {
        id: Uuid::new_v4(),
        run_id,
        tool_id: CODE_TOOL.into(),
        action: "Check code".into(),
        target: RUST.server.into(),
        binding: Sha256Digest(String::new()),
        reason: format!(
            "Argentum requested permission to check code. {}. It has the access of your account and ends after {IDLE_MINUTES} minutes without a question. A longer approval allows {} only, for this tool.",
            RUST.does, RUST.server
        ),
        capabilities: vec![Capability::ExternalProcess],
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    let lifecycle = TaskLifecycle::WaitingForApproval;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    event(shell, AppEvent::ApprovalRequested(question), cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

/// The steps in another app that wait for a yes.
fn asks_for_app(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let steps = [
        "window \"Kite\"",
        "set Host: \"127.0.0.1\"",
        "check TLS: \"on\"",
        "press Save",
        "wait Kite",
    ];
    let question = ApprovalRequest {
        id: Uuid::new_v4(),
        run_id,
        tool_id: "desktop_run".into(),
        action: "Use an application".into(),
        target: steps.join("\n"),
        binding: Sha256Digest(String::new()),
        reason: "Argentum requested permission to use an application. The window is \"Kite\" (kite.exe).".into(),
        capabilities: vec![Capability::ControlDesktop],
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    let lifecycle = TaskLifecycle::WaitingForApproval;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    event(shell, AppEvent::ApprovalRequested(question), cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn asks_for_tool(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let input = r#"{"repo":"kite/argentum","title":"Import writes one session at a time","labels":["performance"]}"#;
    let question = ApprovalRequest {
        id: Uuid::new_v4(),
        run_id,
        tool_id: "extension".into(),
        action: "Use a connected server".into(),
        target: "GitHub: create_issue".into(),
        binding: Sha256Digest(String::new()),
        reason: format!("Argentum requested permission to use a connected server.\nInput: {input}"),
        capabilities: vec![Capability::UseExtensions],
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    let lifecycle = TaskLifecycle::WaitingForApproval;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    event(shell, AppEvent::ApprovalRequested(question), cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

/// Two files that would change, one of them new.
fn asks_for_files(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    use argentum_view::domain::{ChangePreview, FileChangeKind};
    shell.show_live(cx);
    let run_id = shell.desk().working().expect("a run that works");
    let id = Uuid::new_v4();
    let question = ApprovalRequest {
        id,
        run_id,
        tool_id: "apply_patch".into(),
        action: "Apply a patch".into(),
        target: "src/import.rs, docs/import.md".into(),
        binding: Sha256Digest(String::new()),
        reason: "Argentum requested permission to apply a patch.".into(),
        capabilities: vec![Capability::WriteFiles],
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    let lifecycle = TaskLifecycle::WaitingForApproval;
    event(shell, AppEvent::RunStatusChanged { run_id, lifecycle }, cx);
    event(shell, AppEvent::ApprovalRequested(question), cx);
    let change = |path: &str, kind, additions, removals, diff: &str| ChangePreview {
        relative_path: path.into(),
        kind,
        additions,
        removals,
        diff: Some(diff.into()),
        truncated: false,
    };
    let changes = vec![
        change(
            "src/import.rs",
            FileChangeKind::Modified,
            3,
            2,
            "@@ -41,6 +41,7 @@\n let mut batch = Vec::with_capacity(200);\n for session in sessions {\n-    store.write(&session)?;\n+    batch.push(session);\n+    if batch.len() == 200 {\n+        store.write_all(batch.drain(..).map(|session| session.with_the_messages_that_belong_to_it()))?;\n     }\n-}\n",
        ),
        change(
            "docs/import.md",
            FileChangeKind::Added,
            2,
            0,
            "@@ -0,0 +1,2 @@\n+# Import\n+Sessions are written 200 at a time.\n",
        ),
    ];
    let preview = AppEvent::ApprovalPreview {
        approval_id: id,
        run_id,
        changes,
    };
    event(shell, preview, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn failed(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
    let run = shell.desk().working().expect("a run that works");
    let error = Some("provider returned retryable HTTP 429".into());
    let taken = true;
    shell.hear_one(News::Sent { run, taken, error }, cx);
    shell.chat().update(cx, |chat, cx| chat.go_to_end(cx));
}

fn notice(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    let chat = shell.desk().open().expect("an open chat");
    shell.desk().choose_model("anthropic", "claude-sonnet-5-6");
    let order = Box::new(argentum_view::domain::AppCommand::SetSessionModel {
        session_id: chat,
        model: Some("claude-sonnet-5-6".into()),
    });
    let error = "that model has no known context window as large as the selected model's limits";
    let error = error.into();
    shell.hear_one(News::Failed { order, error }, cx);
}

fn starts(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_start(cx);
}

/// A window that was never used, after so many steps of the first start.
fn first_start(shell: &mut Shell, steps: usize, window: &mut Window, cx: &mut Context<Shell>) {
    let look = shell.settings().read(cx).book().look().clone();
    shell.never_used(look, cx);
    if steps == 0 {
        return;
    }
    shell.show_project_for_picture("C:\\Users\\Sam\\projects\\garden", cx);
    // What other apps have is known a moment later.
    cx.defer_in(window, move |shell, window, cx| {
        for _ in 1..steps {
            let settings = shell.settings().clone();
            settings.update(cx, |settings, cx| settings.first_on(window, cx));
        }
    });
}

macro_rules! first_start {
    ($name:ident, $steps:expr) => {
        fn $name(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
            first_start(shell, $steps, window, cx);
        }
    };
}

first_start!(no_project, 0);
first_start!(first_model, 1);
first_start!(first_freedom, 2);
first_start!(first_bring, 3);
first_start!(first_look, 4);

fn first_order(shell: &mut Shell, job: argentum_view::jobs::Job, cx: &mut Context<Shell>) {
    shell.pass_for_picture(argentum_view::desk::Order::Job(job), cx);
}

fn first_ready(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    first_start(shell, 1, window, cx);
    let key = Some(argentum_view::jobs::Secret::new("sample"));
    let preset = "deepseek".into();
    first_order(
        shell,
        argentum_view::jobs::Job::AddProvider { preset, key },
        cx,
    );
}

/// The model of this computer is on its way.
fn first_here(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    use argentum_view::{first::for_this_computer, jobs::Report, market::By};
    first_start(shell, 1, window, cx);
    let shelf = shell.shelf().clone();
    let id = shelf.update(cx, |shelf, _| {
        let (item, variant) = for_this_computer(shelf).expect("a model");
        let (id, variant) = (item.id.clone(), variant.id.clone());
        shelf.get(&id, &variant, By::Owner).expect("it can be had");
        id
    });
    let total = shelf.read(cx).loading(&id).map_or(0, |one| one.total);
    let news = News::Report(Report::Coming {
        item: id.to_string(),
        step: argentum_view::jobs::Step::Downloading,
        done: total / 5 * 2,
        total,
    });
    shell.hear_one(news, cx);
}

fn first_home(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    first_start(shell, 6, window, cx);
}

fn first_full(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    first_start(shell, 2, window, cx);
    cx.defer_in(window, |shell, _, cx| {
        let settings = shell.settings().clone();
        settings.update(cx, |settings, cx| settings.ask_for_picture(cx));
    });
}

fn not_started(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_start(cx);
    shell.hear_one(
        News::NotStarted("Argentum is already open. Close it and try again.".into()),
        cx,
    );
}

/// Opens a page of the settings.
macro_rules! page {
    ($name:ident, $place:ident) => {
        fn $name(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
            shell.show_settings(Some(Place::$place), window, cx);
        }
    };
    ($name:ident, $place:ident, $settings:ident, $window:ident, $cx:ident, $act:expr) => {
        fn $name(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
            shell.show_settings(Some(Place::$place), window, cx);
            shell.settings().clone().update(cx, |$settings, $cx| {
                let $window = window;
                $act
            });
        }
    };
}

page!(general, General);
page!(projects, Projects);

/// There is a newer version.
fn newer(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let found = Update::Found {
        version: "0.2.1".into(),
        page: "https://github.com/AG064/argentum/releases".into(),
        by_hand: None,
    };
    shell.hear_one(News::Report(Report::Update(found)), cx);
    shell.show_settings(Some(Place::General), window, cx);
}
page!(bring_in, BringIn);
page!(changes, Changes);
page!(diagnostics, Diagnostics);
page!(about, About);
page!(appearance, Appearance);
page!(your_theme, YourTheme);
page!(shown, Shown);

fn widget_list(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    show_widgets(shell, &[&AROUND[..], &["week", "issues"]].concat(), &[], cx);
    shell.show_settings(Some(Place::Widgets), window, cx);
}
page!(models_page, Models);
page!(add_provider, AddProvider);
page!(local_models, LocalModels);
page!(model_speed, LocalModels, settings, _window, cx, {
    settings.speed_for_picture(cx)
});
page!(agent, Agent);
page!(instructions, Instructions);
page!(memory, Memory);
page!(corrections, Corrections);
page!(checks, Checks);
page!(hooks, Hooks);
page!(hooks_form, Hooks, settings, window, cx, {
    settings.add_hook_for_picture("cargo clippy --quiet", window, cx)
});
page!(voice, Voice);

fn dictates(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.field().update(cx, |field, cx| {
        field.write("Look at the import once more.", window, cx)
    });
    shell.show_dictation(7, cx);
}

fn talks(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_talk(cx);
}

fn reads(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_reading(cx);
}

fn no_microphone(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_dictation(0, cx);
    let words = Err(argentum_view::voice::Trouble {
        text: "The microphone could not be opened".into(),
        fix: Some(argentum_view::voice::Fix::Microphone),
    });
    shell.hear_one(News::Report(Report::Dictated { id: 1, words }), cx);
}

/// The voice page while a voice is on its way.
fn voice_comes(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    voice(shell, window, cx);
    let own = |stage| {
        News::Report(Report::OwnVoice(Some(argentum_view::voice::OwnVoice {
            name: "Warden Titan".into(),
            bytes: 496_800_000,
            from: argentum_update::voice::SOURCE.into(),
            license: argentum_update::voice::LICENSE.into(),
            stage,
        })))
    };
    // After the page has asked for what is here.
    cx.defer_in(window, move |shell, _, cx| {
        shell.hear_one(own(argentum_view::voice::Stage::Coming(212_000_000)), cx);
    });
}
page!(permissions, Permissions);
page!(tools, Tools);
page!(approvals, Approvals);
page!(usage, Usage);
page!(sources, Sources);
page!(prices, Prices);
page!(tool_limits, ToolLimits);
page!(devices, Devices);
page!(provider, Models, settings, window, cx, {
    settings.show_provider("deepseek", window, cx)
});
page!(fonts, Appearance, settings, window, cx, {
    settings.open_for_picture("look.font", window, cx)
});
page!(model_list, Models, settings, window, cx, {
    settings.open_for_picture("models.planning", window, cx)
});
page!(compact_at, Models, settings, _window, cx, {
    settings.compact_for_picture(cx)
});
page!(picker, YourTheme, settings, window, cx, {
    settings.pick_for_picture(window, cx)
});
page!(full_access, Permissions, settings, _window, cx, {
    settings.ask_for_picture(cx)
});
page!(found, General, settings, window, cx, {
    let find = settings.find_field().clone();
    find.update(cx, |field, cx| field.write("voice", window, cx));
});
page!(typing, Usage, settings, window, cx, {
    settings.type_for_picture("usage.run-tokens", "2", window, cx)
});

page!(undo, Memory, settings, _window, cx, {
    settings.forget_for_picture(cx)
});
page!(program, Approvals, settings, _window, cx, {
    settings.unfold_for_picture("program argentum cargo", cx)
});
page!(more_modes, Permissions, settings, _window, cx, {
    settings.unfold_for_picture("more modes", cx)
});
page!(every_colour, YourTheme, settings, _window, cx, {
    settings.unfold_for_picture("colors", cx)
});

fn pages(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_settings(None, window, cx);
}

const TALL: (f32, f32) = (1280., 1100.);

fn market(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_market(At::Home, window, cx);
}

/// Opens a place in the Marketplace and does something there.
fn at(
    shell: &mut Shell,
    at: At,
    window: &mut Window,
    cx: &mut Context<Shell>,
    act: impl FnOnce(&mut Market, &mut Window, &mut Context<Market>),
) {
    shell.show_market(at, window, cx);
    shell
        .market()
        .clone()
        .update(cx, |market, cx| act(market, window, cx));
}

macro_rules! place {
    ($name:ident, $at:expr) => {
        place!($name, $at, |_, _, _| {});
    };
    ($name:ident, $at:expr, $act:expr) => {
        fn $name(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
            at(shell, $at, window, cx, $act);
        }
    };
}

place!(get_models, At::Kind(Kind::Model));
place!(get_themes, At::Kind(Kind::Theme));
place!(get_servers, At::Kind(Kind::Server));
place!(installed, At::Home, |market, _, cx| market
    .show_installed(cx));
place!(web_search, At::Item("module.web-search".into()));
place!(github, At::Item("server.github".into()));
place!(code, At::Item("module.code-checks".into()));
place!(get_skills, At::Kind(Kind::Skill));
place!(a_skill, At::Item("skill.webapp-testing".into()));
place!(our_skill, At::Item("skill.review-changes".into()));
place!(a_model, At::Item("model.qwen3.5-9b".into()));
place!(a_glass, At::Item("theme.liquid-glass".into()));
place!(a_theme, At::Item("theme.rose-pine".into()));
place!(engine, At::Item("local-models".into()));
place!(
    turn_on,
    At::Item("server.github".into()),
    |market, window, cx| { market.turn_on("server.github", "remote", window, cx) }
);
place!(
    turn_on_control,
    At::Item("desktop.control".into()),
    |market, window, cx| { market.turn_on("desktop.control", "built-in", window, cx) }
);
place!(new_access, At::Home, |market, window, cx| {
    market.show_installed(cx);
    market.update(&"skill.webapp-testing".into(), window, cx)
});
place!(add_own, At::Home, |market, window, cx| market
    .add_own(window, cx));

/// A model that is a third of the way here.
fn loading(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_market(At::Kind(Kind::Model), window, cx);
    shell.shelf().update(cx, |shelf, cx| {
        let id = "model.qwen3.5-9b";
        let _ = shelf.get(id, "Q4_K_M", By::Owner);
        let total = shelf.loading(id).map_or(0, |loading| loading.total);
        shelf.hear(&Report::Coming {
            item: id.into(),
            step: Step::Downloading,
            done: total / 3,
            total,
        });
        cx.notify();
    });
}

/// What Hugging Face found.
fn finds_models(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_market(At::Search("oss".into()), window, cx);
    shell.shelf().update(cx, |shelf, cx| {
        shelf.ask_hub("oss");
        let model = |repo: &str, gated| FoundModel {
            repo: repo.into(),
            license: "Apache-2.0".into(),
            gated,
            pictures: repo.contains("20b").then_some(false),
        };
        shelf.hear(&Report::Found {
            text: "oss".into(),
            models: vec![
                model("unsloth/gpt-oss-20b-GGUF", false),
                model("unsloth/gpt-oss-120b-GGUF", false),
            ],
        });
        cx.notify();
    });
}
place!(finds, At::Search("web".into()));
place!(server_tools, At::Item("server.context7".into()));
place!(
    ask_removal,
    At::Item("server.context7".into()),
    |market, window, cx| market.ask_removal("server.context7", window, cx)
);
place!(own_program, At::Home, |market, window, cx| market
    .add_own_program(window, cx));

/// A server that did not start.
fn trouble(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_market(At::Home, window, cx);
    shell.shelf().update(cx, |shelf, cx| {
        let review = shelf.review("server.deepwiki", "remote");
        let orders = review.and_then(|review| shelf.turn_on(&review, None, By::Owner).ok());
        for order in orders.into_iter().flatten() {
            let Order::Job(job) = order else { continue };
            let why = "The server answered with 503 Service Unavailable.".into();
            shelf.hear(&Report::Failed { job, why });
        }
        cx.notify();
    });
    shell.show_market(At::Item("server.deepwiki".into()), window, cx);
}

/// A window with a chart, as a bitmap.
fn screen() -> Vec<u8> {
    const SIZE: (u32, u32) = (1280, 800);
    let bytes = SIZE.0 * SIZE.1 * 3;
    let mut picture = b"BM".to_vec();
    for part in [54 + bytes, 0, 54, 40, SIZE.0, SIZE.1, 1 | 24 << 16, 0] {
        picture.extend(part.to_le_bytes());
    }
    picture.extend([0; 20]);
    // From the lowest row up, blue first.
    for y in (0..SIZE.1).rev() {
        for x in 0..SIZE.0 {
            let bar = [320, 260, 410, 180, 90, 60, 40].get((x.max(300) as usize - 300) / 130);
            let is_bar = x >= 300 && (x - 300) % 130 > 40;
            picture.extend(match (x, y) {
                (_, 0..48) => [46, 40, 38],
                (0..220, _) => [35, 30, 28],
                _ if is_bar && y < 700 && bar.is_some_and(|high| y > 700 - high) => [247, 162, 122],
                (260..1240, 700..703) => [94, 84, 80],
                _ => [25, 21, 20],
            });
        }
    }
    picture
}

fn some_files() -> Vec<std::sync::Arc<argentum_view::compose::Loaded>> {
    use argentum_view::compose::{Loaded, Seen};
    let text = |name: &str, text: &str| Loaded {
        file: argentum_view::domain::attachments::FileAttachment {
            name: name.into(),
            data_base64: String::new(),
            pdf_text: None,
            pdf_pages: None,
        },
        meta: argentum_view::domain::attachments::describe(name, text.as_bytes(), None, None),
        seen: Seen {
            text: Some(text.into()),
            ..Seen::default()
        },
    };
    let code = include_str!("files.rs");
    [
        argentum_cli::attach_input::load_picture(&screen(), "timings.png").expect("a picture"),
        text("import.rs", code),
        text("measurements.csv", "step,seconds\nread,1.2\nwrite,92.8\n"),
    ]
    .into_iter()
    .map(std::sync::Arc::new)
    .collect()
}

fn with_files(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    use argentum_view::compose::Raw;
    shell.show_session(1, cx);
    shell.attach(
        vec![
            Raw::Picture(std::sync::Arc::new(screen())),
            Raw::File("A:/argentum/crates/argentum-store/src/import.rs".into()),
        ],
        cx,
    );
}

/// Writes after the text of the chat that was opened is in the field.
fn write_later(text: &'static str, window: &mut Window, cx: &mut Context<Shell>) {
    cx.defer_in(window, move |shell, window, cx| {
        let field = shell.field().clone();
        field.update(cx, |field, cx| field.write(text, window, cx));
    });
}

fn chips(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_files(some_files(), cx);
    shell.pick_skill("webapp-testing", cx);
    write_later("Why does writing take so long?", window, cx);
}

fn sent_files(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_sent_files(some_files(), cx);
}

fn add_menu(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_adding(crate::shell::Adding::Start, cx);
}

fn add_skill(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_adding(crate::shell::Adding::Skills, cx);
}

fn slash(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    write_later("/", window, cx);
}

fn search_start(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_search("", window, cx);
}

fn search_word(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_search("mod", window, cx);
}

fn search_talk(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_search("progress", window, cx);
}

fn search_none(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_search("zebra", window, cx);
}

fn view_picture(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    sent_files(shell, window, cx);
    shell.show_file(0, window, cx);
}

fn view_code(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    sent_files(shell, window, cx);
    shell.show_file(1, window, cx);
}

const SCENES: &[Scene] = &[
    scene("code", "argentum", 1., TALL, code),
    scene("code-light", "silver", 1.5, (1100., 900.), code),
    scene("code-small", "argentum", 1., (520., 900.), code),
    scene("helpers", "argentum", 1., WIDE, helpers),
    scene("helpers-light", "silver", 1., WIDE, helpers),
    scene("helpers-open", "argentum", 1., TALL, helpers_open),
    scene("helpers-open-light", "silver", 1., TALL, helpers_open),
    scene("helpers-live", "argentum", 1., WIDE, helpers_live),
    scene("helpers-live-light", "silver", 1.25, WIDE, helpers_live),
    scene("helpers-large", "argentum", 2., (940., 500.), helpers_live),
    scene("helpers-small", "argentum", 1.5, (520., 760.), helpers),
    scene("add-menu", "argentum", 1., WIDE, add_menu),
    scene("add-skill", "argentum", 1., WIDE, add_skill),
    scene("add-skill-light", "silver", 1., WIDE, add_skill),
    scene("add-slash", "argentum", 1., WIDE, slash),
    scene("add-chips", "argentum", 1., WIDE, chips),
    scene("add-chips-light", "silver", 1., WIDE, chips),
    scene("add-chips-large", "argentum", 2., (940., 500.), chips),
    scene("add-reading", "argentum", 1., WIDE, with_files),
    scene("add-sent", "argentum", 1., WIDE, sent_files),
    scene("add-sent-light", "silver", 1., WIDE, sent_files),
    scene("add-small", "argentum", 1., (520., 760.), chips),
    scene("find-start", "argentum", 1., WIDE, search_start),
    scene("widgets", "argentum", 1., WIDE, widgets),
    scene("widgets-light", "silver", 1., WIDE, widgets),
    scene("widgets-large", "argentum", 2., (1280., 800.), widgets),
    scene("widgets-home", "argentum", 1., WIDE, widgets_home),
    scene("widgets-home-light", "silver", 1., WIDE, widgets_home),
    scene("widgets-ask", "argentum", 1., WIDE, widgets_ask),
    scene("widgets-ask-light", "silver", 1., WIDE, widgets_ask),
    scene("widgets-menu", "argentum", 1.5, (1100., 660.), widgets_menu),
    scene(
        "widgets-places",
        "silver",
        1.5,
        (1100., 660.),
        widgets_places,
    ),
    scene("widgets-carried", "argentum", 1., WIDE, widgets_carried),
    scene("widgets-small", "argentum", 1., (520., 760.), widgets_menu),
    scene("find-word", "argentum", 1., WIDE, search_word),
    scene("find-word-light", "silver", 1., WIDE, search_word),
    scene("find-talk", "argentum", 1.5, (1100., 660.), search_talk),
    scene("find-none", "argentum", 1., (520., 760.), search_none),
    scene("view-picture", "argentum", 1., WIDE, view_picture),
    scene("view-code", "argentum", 1., WIDE, view_code),
    scene("view-code-light", "silver", 1., WIDE, view_code),
    scene("get-home", "argentum", 1., TALL, market),
    scene("get-home-light", "silver", 1., TALL, market),
    scene("get-models", "argentum", 1., WIDE, get_models),
    scene("get-models-large", "silver", 1.5, WIDE, get_models),
    scene("get-themes", "argentum", 1., WIDE, get_themes),
    scene("get-servers", "argentum", 1., WIDE, get_servers),
    scene("get-here", "argentum", 1., TALL, installed),
    scene("get-here-light", "silver", 1., TALL, installed),
    scene("get-web", "argentum", 1., TALL, web_search),
    scene("get-github", "argentum", 1., TALL, github),
    scene("get-github-light", "silver", 1., TALL, github),
    scene("get-skills", "argentum", 1., WIDE, get_skills),
    scene("get-skill", "argentum", 1., WIDE, a_skill),
    scene("get-our-skill", "argentum", 1., WIDE, our_skill),
    scene("get-model", "argentum", 1., WIDE, a_model),
    scene("get-model-large", "silver", 2., WIDE, a_model),
    scene("get-theme", "argentum", 1., WIDE, a_theme),
    scene("get-glass", "argentum", 1., WIDE, a_glass),
    scene("get-engine", "argentum", 1., WIDE, engine),
    scene("get-ask", "argentum", 1., WIDE, turn_on),
    scene("get-ask-light", "silver", 1., WIDE, turn_on),
    scene("get-control", "argentum", 1., WIDE, turn_on_control),
    scene("get-update", "argentum", 1., WIDE, new_access),
    scene("get-own", "argentum", 1., WIDE, add_own),
    scene("get-loading", "argentum", 1., WIDE, loading),
    scene("get-finds", "argentum", 1., WIDE, finds),
    scene("get-hub", "argentum", 1., WIDE, finds_models),
    scene("get-tools", "argentum", 1., WIDE, server_tools),
    scene("get-tools-light", "silver", 1., WIDE, server_tools),
    scene("get-remove", "argentum", 1., WIDE, ask_removal),
    scene("get-program", "argentum", 1., WIDE, own_program),
    scene("get-trouble", "argentum", 1., WIDE, trouble),
    scene("get-trouble-light", "silver", 1., WIDE, trouble),
    scene("get-small-home", "argentum", 1., (520., 900.), market),
    scene("get-small-here", "silver", 1., (520., 900.), installed),
    scene("get-small-item", "argentum", 1., (520., 900.), github),
    scene("get-small-ask", "argentum", 1., (520., 700.), turn_on),
    scene("get-125-home", "argentum", 1.25, (1100., 760.), market),
    scene("get-150-item", "silver", 1.5, (1000., 660.), web_search),
    scene("get-200-ask", "argentum", 2., (940., 500.), turn_on),
    scene("set-general", "argentum", 1., WIDE, general),
    scene("set-newer", "argentum", 1., WIDE, newer),
    scene("set-projects", "argentum", 1., WIDE, projects),
    scene("set-bring", "argentum", 1., WIDE, bring_in),
    scene("set-changes", "argentum", 1., WIDE, changes),
    scene("set-diagnostics", "argentum", 1., WIDE, diagnostics),
    scene("set-about", "argentum", 1., WIDE, about),
    scene("set-look", "argentum", 1., TALL, appearance),
    scene("set-look-light", "silver", 1., TALL, appearance),
    scene("set-fonts", "argentum", 1., TALL, fonts),
    scene("set-theme", "argentum", 1., TALL, your_theme),
    scene("set-picker", "argentum", 1., WIDE, picker),
    scene("set-picker-light", "silver", 1., WIDE, picker),
    scene("set-shown", "argentum", 1., TALL, shown),
    scene("set-shown-light", "silver", 1., TALL, shown),
    scene("set-widgets", "argentum", 1., WIDE, widget_list),
    scene("set-widgets-light", "silver", 1.25, WIDE, widget_list),
    scene("set-models", "argentum", 1., TALL, models_page),
    scene("set-model-list", "argentum", 1., WIDE, model_list),
    scene("set-provider", "argentum", 1., WIDE, provider),
    scene("set-add", "argentum", 1., WIDE, add_provider),
    scene("set-local", "argentum", 1., TALL, local_models),
    scene("set-speed", "argentum", 1., TALL, model_speed),
    scene("set-agent", "argentum", 1., WIDE, agent),
    scene("set-instructions", "argentum", 1., WIDE, instructions),
    scene("set-memory", "argentum", 1., WIDE, memory),
    scene("set-corrections", "argentum", 1., WIDE, corrections),
    scene("set-checks", "argentum", 1., WIDE, checks),
    scene("set-hooks", "argentum", 1., WIDE, hooks),
    scene("set-hooks-light", "silver", 1.25, WIDE, hooks),
    scene("set-hooks-form", "argentum", 1., WIDE, hooks_form),
    scene("set-voice", "argentum", 1., WIDE, voice),
    scene("set-voice-light", "silver", 1., WIDE, voice),
    scene("set-voice-comes", "argentum", 1., WIDE, voice_comes),
    scene("voice-dictates", "argentum", 1., WIDE, dictates),
    scene("voice-dictates-light", "silver", 1., WIDE, dictates),
    scene("voice-talks", "argentum", 1., WIDE, talks),
    scene("voice-reads-light", "silver", 1., WIDE, reads),
    scene("voice-trouble", "argentum", 1., WIDE, no_microphone),
    scene("voice-small", "argentum", 1.25, (520., 700.), dictates),
    scene("set-permissions", "argentum", 1., WIDE, permissions),
    scene("set-permissions-light", "silver", 1., WIDE, permissions),
    scene("set-full", "argentum", 1., WIDE, full_access),
    scene("set-full-light", "silver", 1., WIDE, full_access),
    scene("set-tools", "argentum", 1., TALL, tools),
    scene("set-allowed", "argentum", 1., TALL, approvals),
    scene("set-allowed-light", "silver", 1., TALL, approvals),
    scene("set-usage", "argentum", 1., TALL, usage),
    scene("set-usage-light", "silver", 1., TALL, usage),
    scene("set-typing", "argentum", 1., TALL, typing),
    scene("set-sources", "argentum", 1., WIDE, sources),
    scene("set-prices", "argentum", 1., WIDE, prices),
    scene("set-tool-limits", "argentum", 1., WIDE, tool_limits),
    scene("set-devices", "argentum", 1., WIDE, devices),
    scene("set-found", "argentum", 1., WIDE, found),
    scene("set-undo", "argentum", 1., WIDE, undo),
    scene("set-undo-light", "silver", 1., WIDE, undo),
    scene("set-opened", "argentum", 1., TALL, program),
    scene("set-modes", "argentum", 1., WIDE, more_modes),
    scene(
        "set-every-color",
        "argentum",
        1.,
        (1280., 1900.),
        every_colour,
    ),
    scene("set-small-pages", "argentum", 1., (520., 760.), pages),
    scene("set-small-look", "argentum", 1., (520., 900.), appearance),
    scene("set-small-allowed", "argentum", 1., (520., 900.), approvals),
    scene(
        "set-small-permissions",
        "silver",
        1.,
        (520., 900.),
        permissions,
    ),
    scene("set-small-found", "argentum", 1., (520., 760.), found),
    scene("set-125-look", "argentum", 1.25, (1100., 760.), appearance),
    scene("set-150-usage", "silver", 1.5, (1000., 660.), usage),
    scene("set-200-look", "argentum", 2., (940., 500.), appearance),
    scene(
        "set-200-permissions",
        "argentum",
        2.,
        (940., 500.),
        permissions,
    ),
    scene("menu-modes", "argentum", 1., WIDE, modes),
    scene("menu-modes-light", "silver", 1., WIDE, modes),
    scene("menu-trouble", "argentum", 1., WIDE, models_trouble),
    scene("menu-full", "argentum", 1., WIDE, full_mode),
    scene("menu-full-light", "silver", 1., WIDE, full_mode),
    scene("menu-projects", "argentum", 1., WIDE, projects_menu),
    scene("menu-chat", "argentum", 1., WIDE, chat_menu),
    scene("menu-chat-light", "silver", 1., WIDE, chat_menu),
    scene("menu-title", "argentum", 1., WIDE, title_menu),
    scene("rename-dark", "argentum", 1., WIDE, rename),
    scene("waits-dark", "argentum", 1., WIDE, waits),
    scene("waits-light", "silver", 1., WIDE, waits),
    scene("waits-150", "argentum", 1.5, (1100., 660.), waits),
    scene("waits-small", "silver", 1., (520., 760.), waits),
    scene("plan-dark", "argentum", 1., WIDE, plan),
    scene("plan-light", "silver", 1., WIDE, plan),
    scene("tool-dark", "argentum", 1., WIDE, asks_for_tool),
    scene("tool-light", "silver", 1., WIDE, asks_for_tool),
    scene("files-asks-dark", "argentum", 1., WIDE, asks_for_files),
    scene("files-asks-light", "silver", 1., WIDE, asks_for_files),
    scene("files-asks-medium", "argentum", 1.25, WIDE, asks_for_files),
    scene(
        "files-asks-large",
        "argentum",
        2.,
        (1000., 760.),
        asks_for_files,
    ),
    scene("app-asks", "argentum", 1., WIDE, asks_for_app),
    scene("app-asks-light", "silver", 1., WIDE, asks_for_app),
    scene("code-asks", "argentum", 1., WIDE, asks_for_code),
    scene("code-asks-light", "silver", 1., WIDE, asks_for_code),
    scene("asks-dark", "argentum", 1., WIDE, asks_back),
    scene("asks-light", "silver", 1., WIDE, asks_back),
    scene("asks-second", "argentum", 1.25, WIDE, asks_second),
    scene("asks-third-light", "silver", 1., WIDE, asks_third),
    scene("asks-folded", "argentum", 1., WIDE, asks_folded),
    scene("asks-words", "argentum", 1., WIDE, asks_words),
    scene("asks-small", "argentum", 1.5, (520., 760.), asks_second),
    scene("answered", "argentum", 1., WIDE, answered),
    scene("failed-dark", "argentum", 1., WIDE, failed),
    scene("failed-light", "silver", 1., WIDE, failed),
    scene("notice-dark", "argentum", 1., WIDE, notice),
    scene("notice-light", "silver", 1., WIDE, notice),
    scene("start-dark", "argentum", 1., WIDE, starts),
    scene("first-model", "argentum", 1., WIDE, first_model),
    scene("first-model-light", "silver", 1., WIDE, first_model),
    scene("first-ready", "argentum", 1., WIDE, first_ready),
    scene("first-here", "argentum", 1., WIDE, first_here),
    scene("first-freedom", "argentum", 1., WIDE, first_freedom),
    scene("first-freedom-light", "silver", 1., WIDE, first_freedom),
    scene("first-full", "argentum", 1., WIDE, first_full),
    scene("first-bring", "argentum", 1., WIDE, first_bring),
    scene("first-look", "argentum", 1., WIDE, first_look),
    scene("first-look-light", "silver", 1., WIDE, first_look),
    scene("first-home", "argentum", 1., WIDE, first_home),
    scene("first-small", "argentum", 1.5, (560., 760.), first_freedom),
    scene("start-none-large", "argentum", 2., WIDE, no_project),
    scene("start-none", "argentum", 1., WIDE, no_project),
    scene("start-none-light", "silver", 1., WIDE, no_project),
    scene("start-failed", "argentum", 1., WIDE, not_started),
    scene("glass-home", "liquid-glass", 1., WIDE, home),
    scene("glass-chat", "liquid-glass", 1., WIDE, first),
    scene("glass-title", "liquid-glass", 2., (1000., 600.), middle),
    scene("list-dark", "argentum", 1.5, WIDE, at_work),
    scene("list-light", "silver", 1.5, WIDE, at_work),
    scene("list-glass", "liquid-glass", 1.5, WIDE, at_work),
    scene("list-large", "argentum", 2., (820., 620.), at_work),
    scene("list-folded", "argentum", 1.5, WIDE, folded),
    scene("list-folded-light", "silver", 1.5, WIDE, folded),
    scene("list-folded-glass", "liquid-glass", 1.5, WIDE, folded),
    scene("list-folded-home", "argentum", 1.5, WIDE, folded_home),
    scene("list-folded-small", "argentum", 1.5, (820., 620.), folded),
    scene("list-menu", "argentum", 1.5, (1280., 728.), app_menu),
    scene(
        "list-menu-light",
        "argentum-light",
        1.5,
        (1280., 728.),
        app_menu,
    ),
    scene("list-folders", "argentum", 1.5, (1280., 728.), folder_menu),
    scene("list-day", "argentum", 1.5, (1280., 728.), list_by_day),
    scene("list-drawer", "argentum", 1.5, (520., 760.), drawer_at_work),
    scene("list-panel", "argentum", 1.5, WIDE, list_and_panel),
    scene("list-panel-left", "argentum", 1.5, WIDE, panel_at_left),
    scene("list-apart", "argentum", 1.5, WIDE, list_apart),
    scene("list-apart-light", "silver", 1.5, WIDE, list_apart),
    scene("glass-menu", "liquid-glass", 1., WIDE, models),
    scene("glass-panel", "liquid-glass", 1., WIDE, panel_work),
    scene("glass-settings", "liquid-glass", 1., TALL, appearance),
    scene("glass-market", "liquid-glass", 1., TALL, get_themes),
    scene("glass-ask", "liquid-glass", 1., WIDE, question),
    scene("glass-choices", "liquid-glass", 1., WIDE, asks_back),
    scene("glass-large", "liquid-glass", 2., (1000., 540.), first),
    scene("glass-light-home", "liquid-glass-light", 1., WIDE, home),
    scene("glass-light-chat", "liquid-glass-light", 1., WIDE, first),
    scene("glass-light-menu", "liquid-glass-light", 1., WIDE, models),
    scene(
        "glass-light-panel",
        "liquid-glass-light",
        1.,
        WIDE,
        panel_work,
    ),
    scene(
        "glass-light-large",
        "liquid-glass-light",
        2.,
        (1000., 600.),
        middle,
    ),
    scene("under-dark", "argentum", 2., (1000., 540.), first),
    scene("under-light", "silver", 2., (1000., 540.), first),
    scene("under-solid", "obsidian", 2., (1000., 540.), first),
    scene("theme-mocha", "catppuccin-mocha", 1., WIDE, chat),
    scene("theme-latte", "catppuccin-latte", 1., WIDE, chat),
    scene("theme-tokyo", "tokyo-night", 1., WIDE, chat),
    scene("theme-dracula", "dracula", 1., WIDE, chat),
    scene("theme-nord", "nord", 1., WIDE, chat),
    scene("theme-one", "one-dark", 1., WIDE, chat),
    scene("theme-gruvbox", "gruvbox", 1., WIDE, chat),
    scene("theme-rose", "rose-pine", 1., WIDE, chat),
    scene("theme-dawn", "rose-pine-dawn", 1., WIDE, chat),
    scene("theme-everforest", "everforest", 1., WIDE, chat),
    scene("theme-kanagawa", "kanagawa", 1., WIDE, chat),
    scene("theme-solarized", "solarized-dark", 1., WIDE, chat),
    scene("theme-solarized-light", "solarized-light", 1., WIDE, chat),
    scene("theme-github", "github-light", 1., WIDE, chat),
    scene("theme-obsidian", "obsidian", 1., WIDE, chat),
    scene("theme-graphite", "graphite", 1., WIDE, chat),
    scene("theme-ember", "ember", 1., WIDE, chat),
    scene("theme-mica", "mica", 1., WIDE, chat),
    scene("home-dark", "argentum", 1., WIDE, home),
    scene("home-light", "silver", 1., WIDE, home),
    scene("chat-dark", "argentum", 1., WIDE, chat),
    scene("chat-light", "silver", 1., WIDE, chat),
    scene("panel-work", "argentum", 1., WIDE, panel_work),
    scene("panel-work-light", "silver", 1., WIDE, panel_work),
    scene("panel-live", "argentum", 1., WIDE, panel_live),
    scene("panel-changes", "argentum", 1., WIDE, panel_changes),
    scene("panel-changes-light", "silver", 1., WIDE, panel_changes),
    scene("panel-restore", "argentum", 1., WIDE, panel_restore),
    scene("panel-files", "argentum", 1., WIDE, panel_files),
    scene("panel-file", "argentum", 1., WIDE, panel_file),
    scene("panel-file-light", "silver", 1., WIDE, panel_file),
    scene("panel-context", "argentum", 1., WIDE, panel_context),
    scene("edits", "argentum", 1., WIDE, edits),
    scene("edits-light", "silver", 1., WIDE, edits_first),
    scene("edits-small", "argentum", 1.5, (620., 760.), edits),
    scene("sent-anew", "argentum", 1., WIDE, sent_anew),
    scene("sent-anew-large", "silver", 2., WIDE, sent_anew),
    scene("taken-back", "argentum", 1., WIDE, taken_back),
    scene("box-empty", "argentum", 1.5, (1100., 660.), box_empty),
    scene("box-empty-light", "silver", 1.5, (1100., 660.), box_empty),
    scene("box-glass", "liquid-glass", 1.5, (1100., 660.), box_empty),
    scene("box-written", "argentum", 1.25, (1100., 660.), box_written),
    scene("box-works", "argentum", 1.25, (1100., 660.), box_works),
    scene("box-models", "argentum", 1.25, (1100., 660.), box_models),
    scene(
        "box-models-big-text",
        "silver",
        1.,
        (900., 760.),
        box_models_big,
    ),
    scene(
        "box-models-light",
        "silver",
        1.25,
        (1100., 660.),
        box_models,
    ),
    scene(
        "box-plans",
        "argentum",
        1.25,
        (1100., 660.),
        box_plan_models,
    ),
    scene("box-large", "argentum", 2., (900., 500.), box_empty),
    scene("box-small", "argentum", 1.5, (400., 700.), planned),
    scene("place-dark", "argentum", 1., WIDE, place),
    scene("place-light", "silver", 1.5, WIDE, place),
    scene("place-small", "argentum", 1.5, (400., 700.), place),
    scene("worktree-dark", "argentum", 1.5, WIDE, worktree),
    scene("worktree-light", "silver", 2., WIDE, worktree),
    scene("worktree-goes", "argentum", 1., WIDE, worktree_goes),
    scene("worktree-away", "silver", 1., WIDE, worktree_away),
    scene("worktree-brought", "argentum", 1., WIDE, worktree_brought),
    scene("recap-dark", "argentum", 1., WIDE, recap),
    scene("recap-light", "silver", 1.5, WIDE, recap),
    scene("recap-small", "argentum", 1.5, (400., 700.), recap),
    scene("took-back-dark", "argentum", 1., WIDE, committed),
    scene("took-back-light", "silver", 1.5, WIDE, undone),
    scene("took-back-small", "argentum", 1.5, (400., 700.), undone),
    scene("planned-dark", "argentum", 1., WIDE, planned),
    scene("planned-light", "silver", 1., WIDE, planned),
    scene("planned-switch", "argentum", 1.5, WIDE, plan_switch),
    scene("planned-small", "argentum", 1.5, (520., 760.), planned),
    scene("left-out", "argentum", 1., WIDE, left_out),
    scene("left-out-light", "silver", 1., WIDE, left_out),
    scene("goes-on", "argentum", 1., WIDE, goes_on),
    scene("status", "argentum", 1., WIDE, status),
    scene("status-light", "silver", 1.5, (1100., 760.), status),
    scene("status-small", "argentum", 1.5, (520., 760.), status),
    scene("in-memory", "argentum", 1.5, WIDE, in_memory),
    scene("in-memory-light", "silver", 1.5, WIDE, in_memory),
    scene("in-memory-small", "argentum", 1.5, (520., 760.), in_memory),
    scene("allowances", "argentum", 1., WIDE, allowances),
    scene("provider-left", "argentum", 1., WIDE, provider_left),
    scene("page-none", "argentum", 1., WIDE, reads_page),
    scene("page", "argentum", 1., WIDE, page_there),
    scene("page-light", "silver", 1.5, (1100., 760.), page_there),
    scene("page-gone", "argentum", 1., WIDE, page_gone),
    scene("page-small", "argentum", 1.5, (520., 760.), page_there),
    scene("picks", "argentum", 1., WIDE, picks),
    scene("picks-light", "silver", 1.5, (1100., 660.), picks),
    scene("aside-asks", "argentum", 1., WIDE, asks_aside),
    scene("aside-answers", "argentum", 1., WIDE, answers_aside),
    scene(
        "aside-answers-light",
        "silver",
        1.5,
        (1100., 760.),
        answers_aside,
    ),
    scene("aside-small", "argentum", 1.5, (520., 760.), answers_aside),
    scene("quoted", "argentum", 1., WIDE, quoted_text),
    scene("panel-context-light", "silver", 1., WIDE, panel_context),
    scene("panel-small", "argentum", 1.5, (520., 760.), panel_context),
    scene("goal-works", "argentum", 1., WIDE, goal_works),
    scene("goal-waits-light", "silver", 1., WIDE, goal_waits),
    scene("goal-done", "argentum", 1., WIDE, goal_done),
    scene("goal-done-light", "silver", 1., WIDE, goal_done),
    scene("goal-dialog", "argentum", 1., WIDE, goal_dialog),
    scene("message-menu", "argentum", 1., WIDE, message_menu),
    scene("message-menu-light", "silver", 1.25, WIDE, message_menu),
    scene("sum-dialog", "argentum", 1., WIDE, asks_to_sum),
    scene(
        "sum-dialog-light",
        "silver",
        1.25,
        WIDE,
        asks_to_sum_with_note,
    ),
    scene(
        "sum-dialog-small",
        "argentum",
        2.,
        (520., 760.),
        asks_to_sum_with_note,
    ),
    scene("part-summed", "argentum", 1., WIDE, part_summed),
    scene("part-summed-light", "silver", 1.25, WIDE, part_summed),
    scene("goal-limits-light", "silver", 1., WIDE, goal_limits),
    scene("goal-small", "argentum", 1.5, (520., 760.), goal_limits),
    scene("goal-done-small", "argentum", 1.5, (520., 760.), goal_done),
    scene("goal-run", "argentum", 1., WIDE, goal_run),
    scene("marks-dark", "argentum", 1., WIDE, marks),
    scene("marks-light", "silver", 1., WIDE, marks),
    scene("answer-dark", "argentum", 1., WIDE, first),
    scene("answer-light", "silver", 1., WIDE, first),
    scene("opened-dark", "argentum", 1., (1280., 1000.), opened),
    scene("live-dark", "argentum", 1., WIDE, live),
    scene("live-light", "silver", 1., WIDE, live),
    scene("question-dark", "argentum", 1., WIDE, question),
    scene("question-light", "silver", 1., WIDE, question),
    scene("question-long", "argentum", 1., WIDE, long_question),
    scene(
        "question-long-150",
        "silver",
        1.5,
        (1100., 660.),
        long_question,
    ),
    scene("scope-dark", "argentum", 1., WIDE, scope),
    scene("models-dark", "argentum", 1., WIDE, models),
    scene("models-light", "silver", 1., WIDE, models),
    scene("compact-at", "argentum", 1., WIDE, compact_at),
    scene("compact-at-light", "silver", 1.25, WIDE, compact_at),
    scene("compact-at-small", "argentum", 2., (520., 760.), compact_at),
    scene("typed-dark", "argentum", 1., WIDE, typed),
    scene("selected-dark", "argentum", 1., WIDE, selected),
    scene("narrow-dark", "argentum", 1., (520., 760.), chat),
    scene("drawer-dark", "argentum", 1., (520., 760.), drawer),
    scene("narrow-light", "silver", 1., (520., 760.), question),
    scene("home-125", "argentum", 1.25, (1100., 760.), home),
    scene("answer-150", "argentum", 1.5, (1100., 660.), first),
    scene("question-150", "silver", 1.5, (1100., 660.), question),
    scene("frame-dark", "argentum", 1., (940., 600.), framed),
    scene("frame-goal", "silver", 1.25, (940., 640.), framed_goal),
    scene("answer-200", "argentum", 2., (940., 500.), first),
    scene("live-200", "argentum", 2., (940., 500.), live),
];

/// How many scenes there are, for tests that look at all of them.
#[cfg(test)]
pub const COUNT: usize = SCENES.len();

/// Shows a scene and returns its name.
#[cfg(test)]
pub fn show(
    ix: usize,
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> &'static str {
    let scene = &SCENES[ix];
    start_over(shell, scene.preset, window, cx);
    (scene.set)(shell, window, cx);
    scene.name
}

/// Everything as it is before a scene.
fn start_over(shell: &mut Shell, preset: &str, window: &mut Window, cx: &mut Context<Shell>) {
    crate::frame::pretend(false);
    shell.leave_settings(window, cx);
    shell.start_over(look(preset), cx);
    let settings = shell.settings().clone();
    settings.update(cx, |settings, cx| settings.start_over(preset, window, cx));
}

pub fn asked() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--pictures") {
        return false;
    }
    let folder = PathBuf::from(args.next().expect("a folder for the pictures"));
    let language = std::env::var("ARGENTUM_PICTURES_LANGUAGE").unwrap_or_default();
    crate::language::pretend(Language::of(&language).unwrap_or(Language::English));
    let only = args.next();
    std::fs::create_dir_all(&folder).expect("the folder for the pictures");
    gpui_platform::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            prepare(cx, &UiPreferences::default());
            cx.spawn(async move |cx| {
                if let Err(error) = take(&folder, only.as_deref(), cx).await {
                    eprintln!("{error:#}");
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    true
}

fn look(preset: &str) -> UiPreferences {
    UiPreferences {
        preset: preset.into(),
        ..UiPreferences::default()
    }
}

fn title() -> String {
    format!("Argentum pictures {}", std::process::id())
}

fn hidden(size: Size<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size,
        ))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(title().into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        show: false,
        focus: false,
        ..WindowOptions::default()
    }
}

async fn take(folder: &std::path::Path, only: Option<&str>, cx: &mut AsyncApp) -> gpui::Result<()> {
    let start = Instant::now();
    let window: WindowHandle<Shell> = cx
        .update(|cx| {
            cx.open_window(hidden(size(px(1280.), px(840.))), |window, cx| {
                cx.new(|cx| Shell::new(crate::shell::Source::Sample, window, cx))
            })
        })
        .await?;
    frame(window, cx)?;
    println!("first frame after {:?}", start.elapsed());
    for scene in SCENES {
        // Several names, with commas between them.
        let wanted = |only: &str| only.split(',').any(|part| scene.name.contains(part));
        if only.is_some_and(|only| !wanted(only)) {
            continue;
        }
        cx.update(|cx| {
            cx.set_global(Theme::new(&look(scene.preset)));
        });
        window.update(cx, |shell, window, cx| {
            start_over(shell, scene.preset, window, cx)
        })?;
        // Outside of an update: the window answers this message at once.
        win::scale(&title(), scene.scale, scene.size);
        window.update(cx, |shell, window, cx| {
            shell
                .field()
                .clone()
                .update(cx, |field, cx| field.take(window, cx));
            (scene.set)(shell, window, cx)
        })?;
        // A whole picture is decoded after the frame that asks for it.
        let decodes = (scene.name == "view-picture").then_some(1500);
        for pause in [30, 30, 450].into_iter().chain(decodes) {
            frame(window, cx)?;
            cx.background_executor()
                .timer(Duration::from_millis(pause))
                .await;
        }
        frame(window, cx)?;
        let picture = window.update(cx, |_, window, _| window.render_to_image())??;
        picture.save(folder.join(format!("{}.png", scene.name)))?;
        println!("{} {}x{}", scene.name, picture.width(), picture.height());
    }
    #[cfg(windows)]
    if only.is_none_or(|only| only == "bar") {
        bar(window, cx)?;
    }
    if only.is_none_or(|only| only == "speed") {
        speed(window, cx)?;
    }
    if only.is_none_or(|only| only == "tree") {
        win::ask_for_tree(&title());
        window.update(cx, question)?;
        frame(window, cx)?;
        frame(window, cx)?;
        let tree = window
            .update(cx, |_, window, _| window.debug_a11y_tree_json())?
            .unwrap_or_default();
        std::fs::write(folder.join("tree.json"), &tree)?;
        // What a screen reader must find: messages, steps, controls and the question.
        for name in [
            "Good. Show progress while it runs",
            "The insert loop is the only place",
            "Thought for 4s",
            "Changed crates/argentum-store/src/import.rs",
            "Run this command?",
            "cargo test -p argentum-store import",
            "projects",
            "No network",
            "Always allow",
            "Deny",
            "Stop",
            "Message",
            "Settings",
        ] {
            let found = if tree.contains(name) {
                "found"
            } else {
                "MISSING"
            };
            println!("screen reader: {found} {name}");
        }
        // The same for every page of the settings and the Marketplace, one file each.
        let pages = ["set-", "get-"];
        let is_page = |scene: &&Scene| pages.iter().any(|page| scene.name.starts_with(page));
        for scene in SCENES.iter().filter(is_page) {
            window.update(cx, |shell, window, cx| {
                start_over(shell, "argentum", window, cx);
                (scene.set)(shell, window, cx)
            })?;
            frame(window, cx)?;
            frame(window, cx)?;
            let tree = window
                .update(cx, |_, window, _| window.debug_a11y_tree_json())?
                .unwrap_or_default();
            std::fs::write(folder.join(format!("tree-{}.json", scene.name)), &tree)?;
        }
    }
    println!("window shown: {}", win::shown(&title()));
    Ok(())
}

fn frame(window: WindowHandle<Shell>, cx: &mut AsyncApp) -> gpui::Result<()> {
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
}

/// What Windows is told about the bar at the top: which part of it is a button of the
/// window, and that a press on one of our own buttons reaches it.
#[cfg(windows)]
fn bar(window: WindowHandle<Shell>, cx: &mut AsyncApp) -> gpui::Result<()> {
    window.update(cx, |shell, window, cx| {
        start_over(shell, "argentum", window, cx);
        first(shell, window, cx);
    })?;
    win::scale(&title(), 1., WIDE);
    frame(window, cx)?;
    let sidebar = |cx: &mut AsyncApp| window.update(cx, |shell, _, _| shell.has_sidebar());
    let (right, middle) = (WIDE.0, 26.);
    for (name, x, wanted) in [
        ("close", right - 23., win::CLOSE),
        ("maximize", right - 69., win::MAXIMIZE),
        ("minimize", right - 115., win::MINIMIZE),
        ("bar", right / 2., win::BAR),
    ] {
        let found = win::part(&title(), (x, middle));
        let word = if found == wanted { "right" } else { "WRONG" };
        println!("{name}: {word}, {found}");
    }
    // The button that hides the sidebar.
    let width = window.update(cx, |_, _, cx| crate::theme::theme(cx).sidebar_width)?;
    let before = sidebar(cx)?;
    win::press(&title(), (f32::from(width) - 24., middle));
    let hides = before && !sidebar(cx)?;
    println!(
        "a button in the bar: {}",
        if hides { "right" } else { "WRONG" }
    );
    Ok(())
}

/// Ten thousand messages: the time to open them, to scroll, and to add to the last.
fn speed(window: WindowHandle<Shell>, cx: &mut AsyncApp) -> gpui::Result<()> {
    let before = win::memory();
    let start = Instant::now();
    window.update(cx, |shell, _, cx| {
        shell.show_session(0, cx);
        let first = shell.chat().read(cx).turns()[0].clone();
        let turns: Vec<_> = (0..5000).map(|_| (first.clone(), "Model".into())).collect();
        shell.chat().update(cx, |chat, cx| chat.show(turns, cx));
    })?;
    frame(window, cx)?;
    println!("10,000 messages open in {:?}", start.elapsed());
    let mut times = Vec::new();
    for step in 0..120 {
        window.update(cx, |shell, _, cx| {
            shell.chat().update(cx, |chat, _| {
                let to = if step % 3 == 0 { px(-9000.) } else { px(-120.) };
                chat.list().scroll_by(to);
            });
        })?;
        let start = Instant::now();
        frame(window, cx)?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    println!(
        "a frame while scrolling: middle {:?}, slowest {:?}",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    println!(
        "memory: {} MB before, {} MB with 10,000 messages",
        before / 1_048_576,
        win::memory() / 1_048_576
    );
    Ok(())
}

/// The few system calls a hidden window needs: finding itself by its title, being
/// told another display scale, and being asked for its screen reader tree.
#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use std::{ffi::c_void, iter::once, ptr::null};

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        rest: [usize; 9],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
        fn SendMessageW(window: *mut c_void, message: u32, w: usize, l: isize) -> isize;
        fn IsWindowVisible(window: *mut c_void) -> i32;
        fn ClientToScreen(window: *mut c_void, point: *mut [i32; 2]) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(process: *mut c_void, memory: *mut Memory, size: u32) -> i32;
    }

    fn find(title: &str) -> *mut c_void {
        let title: Vec<u16> = title.encode_utf16().chain(once(0)).collect();
        // SAFETY: the title ends with a zero and lives through the call.
        let window = unsafe { FindWindowW(null(), title.as_ptr()) };
        assert!(!window.is_null(), "the hidden window");
        window
    }

    pub fn scale(title: &str, scale: f32, (width, height): (f32, f32)) {
        const WM_DPICHANGED: u32 = 0x02E0;
        // The invisible frame around a window is part of its rectangle.
        let dpi = (96. * scale) as usize;
        let rect = Rect {
            left: 0,
            top: 0,
            right: (width * scale) as i32 + 18,
            bottom: (height * scale) as i32 + 9,
        };
        // SAFETY: our own window on this thread, with a rectangle that outlives the
        // call, as the message asks.
        unsafe {
            SendMessageW(
                find(title),
                WM_DPICHANGED,
                dpi | dpi << 16,
                &raw const rect as isize,
            );
        }
    }

    pub const BAR: isize = 2;
    pub const MINIMIZE: isize = 8;
    pub const MAXIMIZE: isize = 9;
    pub const CLOSE: isize = 20;

    fn both([x, y]: [i32; 2]) -> isize {
        isize::from(x as i16) & 0xFFFF | isize::from(y as i16) << 16
    }

    /// Our own window, and a place in it as it counts on the screen.
    fn place(title: &str, (x, y): (f32, f32)) -> (*mut c_void, [i32; 2]) {
        const WM_MOUSEMOVE: u32 = 0x0200;
        let window = find(title);
        let mut at = [x as i32, y as i32];
        // SAFETY: our own window on this thread, and a point that outlives the call. The
        // mouse of the person is not touched.
        unsafe {
            SendMessageW(window, WM_MOUSEMOVE, 0, both(at));
            ClientToScreen(window, &raw mut at);
        }
        (window, at)
    }

    /// What Windows takes a place of the window for.
    pub fn part(title: &str, at: (f32, f32)) -> isize {
        const WM_NCHITTEST: u32 = 0x0084;
        let (window, at) = place(title, at);
        // SAFETY: the question Windows asks our own window for each move of the mouse.
        unsafe { SendMessageW(window, WM_NCHITTEST, 0, both(at)) }
    }

    /// Presses a place in the bar, as Windows tells it.
    pub fn press(title: &str, at: (f32, f32)) {
        const WM_NCLBUTTONDOWN: u32 = 0x00A1;
        const WM_NCLBUTTONUP: u32 = 0x00A2;
        let (window, at) = place(title, at);
        for message in [WM_NCLBUTTONDOWN, WM_NCLBUTTONUP] {
            // SAFETY: what Windows sends to our own window for a press.
            unsafe { SendMessageW(window, message, BAR as usize, both(at)) };
        }
    }

    pub fn ask_for_tree(title: &str) {
        const WM_GETOBJECT: u32 = 0x003D;
        const UIA_ROOT: isize = -25;
        // SAFETY: the question a screen reader asks, to our own window.
        unsafe { SendMessageW(find(title), WM_GETOBJECT, 0, UIA_ROOT) };
    }

    pub fn shown(title: &str) -> bool {
        // SAFETY: only reads whether our own window is visible.
        unsafe { IsWindowVisible(find(title)) != 0 }
    }

    /// Private memory of this process, in bytes.
    pub fn memory() -> usize {
        let mut memory = Memory::default();
        let size = size_of::<Memory>() as u32;
        memory.size = size;
        // SAFETY: the structure has the size it names.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size) };
        // Page file usage, the seventh of the sizes.
        memory.rest[6]
    }
}

#[cfg(not(windows))]
mod win {
    pub fn scale(_: &str, _: f32, _: (f32, f32)) {}
    pub fn ask_for_tree(_: &str) {}
    pub fn shown(_: &str) -> bool {
        false
    }
    pub fn memory() -> usize {
        0
    }
}
