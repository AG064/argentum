// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window, the runtime and a model together: what a person clicks reaches the
//! model, and what it does shows on screen.

use std::time::Instant;

use argentum_view::compose::Raw;

use super::*;
use crate::host::{
    Host,
    tests::{Model, connect, source},
};

#[track_caller]
fn until(desk: &mut Desk, what: &str, is: impl Fn(&mut Desk) -> bool) {
    let began = Instant::now();
    while !is(desk) {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "waited for {what}: {:?}",
            desk.shell(|shell, _, _| (shell.desk().notice().cloned(), shell.sent.clone()))
        );
        std::thread::sleep(Duration::from_millis(10));
        desk.draw();
    }
}

#[test]
fn a_command_is_asked_for_and_runs_after_a_click() {
    let model = Model::start();
    let root = tempfile::tempdir().expect("a folder");
    let proof = root.path().join("project").join("proof.txt");
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    // A folder that was never used starts with its model.
    until(&mut desk, "the start", |desk| desk.sees("Connect a model"));
    assert!(desk.sees("Skip"));
    connect(&host.orders(), &model);
    until(&mut desk, "the model", |desk| {
        desk.shell(|shell, _, _| shell.desk().model() == Some("stand-in"))
    });
    until(&mut desk, "an answer to the step", |desk| {
        desk.sees("Continue")
    });
    while !desk.sees("Start") {
        desk.click("Continue");
    }
    desk.click("Start");
    assert!(desk.sees("Project project"));

    desk.shell(|shell, window, cx| {
        let field = shell.field().clone();
        field.update(cx, |field, cx| field.write("Please run it", window, cx));
    });
    desk.click("Send");
    until(&mut desk, "the question", |desk| {
        desk.sees("Run this command?")
    });
    assert!(!proof.exists());
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    until(&mut desk, "the answer", |desk| {
        desk.shell(|shell, _, _| !shell.live()) && desk.sees("Copy")
    });
    assert!(proof.exists());
    assert!(!desk.sees("Run this command?"));
    desk.click("More for Please run it");
    assert!(desk.sees("Rename"));
    host.close();

    // The first start does not come again.
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    until(&mut desk, "the second start", |desk| {
        desk.sees("Please run it")
    });
    assert!(!desk.sees("Continue") && !desk.sees("Skip"));
    host.close();
}

/// Files, a skill and unsent text, from the window to the model and through a restart.
#[test]
fn a_file_and_a_skill_reach_the_model_and_unsent_text_is_kept() {
    let model = Model::start();
    let root = tempfile::tempdir().expect("a folder");
    let skill = root.path().join("project/.agents/skills/short-notes");
    std::fs::create_dir_all(&skill).expect("a folder for the skill");
    let text = "---\nname: short-notes\ndescription: Writes short notes\n---\n\nBe brief.\n";
    std::fs::write(skill.join("SKILL.md"), text).expect("a skill");
    let plan = root.path().join("plan.md");
    std::fs::write(&plan, "# The plan of record").expect("a file");
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    until(&mut desk, "the start", |desk| desk.sees("Connect a model"));
    connect(&host.orders(), &model);
    until(&mut desk, "the model", |desk| {
        desk.shell(|shell, _, _| shell.desk().model() == Some("stand-in"))
    });
    until(&mut desk, "an answer to the step", |desk| {
        desk.sees("Continue")
    });
    while !desk.sees("Start") {
        desk.click("Continue");
    }
    desk.click("Start");

    desk.types("/short");
    until(&mut desk, "the skill", |desk| desk.sees("short-notes"));
    desk.keys("enter");
    assert!(desk.sees("Remove the skill"));
    desk.shell(|shell, _, cx| shell.attach(vec![Raw::File(plan)], cx));
    until(&mut desk, "the file", |desk| {
        desk.shell(|shell, _, _| shell.desk().compose.is_ready())
    });
    desk.types("What does it say?");
    desk.click("Send");
    until(&mut desk, "the answer", |desk| {
        desk.shell(|shell, _, _| !shell.live()) && desk.sees("Copy")
    });
    let asked = model.asked();
    let first = asked
        .iter()
        .map(ToString::to_string)
        .find(|one| one.contains("What does it say?"))
        .expect("the question");
    assert!(first.contains("# The plan of record") && first.contains("Be brief."));
    assert!(desk.sees("plan.md") && !desk.sees("Remove plan.md"));
    desk.types("Not finished");
    assert!(desk.shell(|shell, _, cx| shell.may_close(cx)));
    host.close();

    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    until(&mut desk, "the text", |desk| {
        desk.written() == "Not finished"
    });
    // The stored file is shown from the message it went with.
    until(&mut desk, "the message", |desk| desk.sees("plan.md"));
    desk.click("plan.md");
    until(&mut desk, "what it says", |desk| desk.sees("Copy text"));
    desk.click("Copy text");
    assert_eq!(desk.copied().as_deref(), Some("# The plan of record"));
    host.close();
}
