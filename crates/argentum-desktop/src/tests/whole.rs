// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window, the runtime and a model together: what a person clicks reaches the
//! model, and what it does shows on screen.

use std::time::Instant;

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
