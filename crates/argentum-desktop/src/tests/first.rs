// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The first start, from no folder to the first message.

use argentum_view::{
    access::Mode,
    desk::{News, Order},
    domain::{AppCommand, UiPreferences},
    first::Step,
    jobs::Job,
};

use super::*;

impl Desk {
    pub(super) fn never_used() -> Self {
        let mut desk = Self::new();
        desk.shell(|shell, _, cx| shell.never_used(UiPreferences::default(), cx));
        desk.sent();
        desk
    }

    fn step(&mut self) -> Option<Step> {
        self.shell(|shell, _, cx| shell.settings().read(cx).first_step())
    }

    /// Opens a folder that is among the choices, so that no window of the system asks.
    fn takes_the_new_folder(&mut self) {
        self.click("Start in a new folder");
        self.arrive();
        assert_eq!(self.step(), Some(Step::Model));
    }
}

fn completes(order: &Order) -> bool {
    matches!(order, Order::App(AppCommand::UpdateUiPreferences { patch })
        if patch.first_run_complete == Some(true))
}

#[test]
fn it_leads_from_a_folder_to_the_first_message() {
    let mut desk = Desk::never_used();
    assert_eq!(desk.step(), Some(Step::Folder));
    assert!(
        !desk.sees("Skip") && !desk.sees("Continue"),
        "a folder first"
    );
    assert!(!desk.sees("Send") && !desk.sees("New chat"));
    desk.takes_the_new_folder();
    let opened = desk.sent();
    assert!(opened.iter().any(|one| matches!(one, Order::Project(_))));

    // A key makes the first provider, and it is used at once.
    desk.click("Add DeepSeek");
    desk.types("sk-sample");
    desk.keys("enter");
    desk.arrive();
    assert!(desk.sent().iter().any(|one| matches!(
        one,
        Order::Job(Job::AddProvider { preset, key: Some(_) }) if preset == "deepseek"
    )));
    assert!(desk.sees("Continue") && !desk.sees("Skip"));
    desk.click("Continue");

    assert_eq!(desk.step(), Some(Step::Freedom));
    desk.click("Automatic");
    let mode = desk.shell(|shell, _, cx| shell.settings().read(cx).mode());
    assert_eq!(mode, Mode::Automatic);
    desk.click("Continue");

    assert_eq!(desk.step(), Some(Step::BringIn));
    assert!(desk.sees("Skip"));
    desk.click("Bring in 4");
    desk.click("Continue");

    assert_eq!(desk.step(), Some(Step::Look));
    desk.click("Silver");
    assert!(desk.look().light);
    desk.click("Minimal");
    assert!(!desk.setting("shown.sessions").on());
    desk.sent();
    desk.click("Start");
    assert_eq!(desk.step(), None);
    assert!(desk.sent().iter().any(completes), "it does not come again");
    assert!(desk.look().light);

    desk.write("hello");
    desk.keys("enter");
    assert!(
        desk.sent()
            .iter()
            .any(|one| matches!(one, Order::Send { prompt, .. } if prompt == "hello"))
    );
}

#[test]
fn every_step_but_the_folder_can_be_skipped() {
    let mut desk = Desk::never_used();
    desk.takes_the_new_folder();
    desk.sent();
    for button in ["Skip", "Continue", "Skip"] {
        desk.click(button);
    }
    assert_eq!(desk.step(), Some(Step::Look));
    desk.click("Start");
    assert!(desk.sent().iter().any(completes));
    // What was skipped is still offered where it is needed.
    assert!(desk.sees("Connect"));
    desk.click("Connect");
    assert!(desk.sees("Add a provider"));
}

#[test]
fn escape_and_back_go_one_step_at_a_time() {
    let mut desk = Desk::never_used();
    desk.takes_the_new_folder();
    desk.click("Skip");
    desk.click("Full access");
    assert!(desk.sees("Turn on Full access?"));
    let mode = |desk: &mut Desk| desk.shell(|shell, _, cx| shell.settings().read(cx).mode());
    assert_eq!(mode(&mut desk), Mode::Guided, "it needs a clear yes");
    desk.keys("escape");
    assert!(!desk.sees("Turn on Full access?"));
    assert_eq!(desk.step(), Some(Step::Freedom));
    desk.keys("escape");
    assert_eq!(desk.step(), Some(Step::Model));
    desk.click("Back");
    assert_eq!(desk.step(), Some(Step::Folder));
    assert!(desk.sees("Change"), "the folder that is open");
    desk.keys("escape");
    assert_eq!(
        desk.step(),
        Some(Step::Folder),
        "there is nothing before it"
    );
    // No shortcut leads out of it.
    desk.keys("ctrl-n ctrl-, ctrl-shift-d");
    assert_eq!(desk.step(), Some(Step::Folder));
    assert!(desk.sees("Continue"));
}

#[test]
#[cfg_attr(not(windows), ignore = "local models are there on Windows only")]
fn a_model_of_this_computer_is_fetched_and_started() {
    let mut desk = Desk::never_used();
    desk.takes_the_new_folder();
    desk.click("Download");
    let sent = desk.sent();
    assert!(
        sent.iter()
            .any(|one| matches!(one, Order::Job(Job::GetEngine)))
    );
    assert!(
        sent.iter()
            .any(|one| matches!(one, Order::Job(Job::GetModel { .. })))
    );
    // Nobody has to wait for it here.
    assert!(desk.sees("Continue") && desk.sees("Cancel"));
    desk.comes("Start");
    desk.click("Start");
    desk.arrive();
    // It starts only after a yes to what would run.
    assert!(
        !desk
            .sent()
            .iter()
            .any(|one| matches!(one, Order::Job(Job::StartModel)))
    );
    desk.click("Start");
    desk.arrive();
    assert!(
        desk.sent()
            .iter()
            .any(|one| matches!(one, Order::Job(Job::StartModel)))
    );
    assert!(desk.sees("Connect another"));
}

#[test]
fn it_comes_back_only_when_it_is_asked_for() {
    let mut desk = Desk::new();
    assert_eq!(desk.step(), None, "a provider was chosen before");
    desk.page(argentum_view::settings::Place::General);
    desk.click("Set up again");
    assert_eq!(desk.step(), Some(Step::Model));
    assert!(desk.sees("Continue") && !desk.sees("Skip"));
    // Another chat has its model; the picture beside it has no controls.
    assert!(!desk.sees("Allow once"));
}

#[test]
fn a_folder_that_does_not_open_says_why() {
    let mut desk = Desk::never_used();
    desk.shell(|shell, _, cx| {
        shell.show_start(cx);
        shell.hear_one(News::NoProject, cx);
        shell.hear_one(News::NotStarted("The folder is gone.".into()), cx);
    });
    assert_eq!(desk.step(), Some(Step::Folder));
    assert!(desk.sees("Open a project folder"));
}
