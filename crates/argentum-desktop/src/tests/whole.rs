// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window, the runtime and a model together: what a person clicks reaches the
//! model, and what it does shows on screen.

use std::time::Instant;

use argentum_host::{
    Host,
    stand_in::{Model, connect, source},
};
use argentum_view::{
    compose::Raw,
    desk::{Order, WIDGETS, widgets::in_short},
    domain::AppCommand,
    goal::Own,
    turn::Step,
};

use super::*;

#[track_caller]
fn until(desk: &mut Desk, what: &str, is: impl Fn(&mut Desk) -> bool) {
    let began = Instant::now();
    while !is(desk) {
        assert!(
            began.elapsed() < Duration::from_secs(180),
            "waited for {what}: {:?}",
            desk.shell(|shell, _, cx| {
                let said = shell.chat().read(cx).everything();
                let last = shell.sent.len().saturating_sub(4);
                (
                    shell.desk().notice().cloned(),
                    shell.desk().goal_shown(0),
                    shell.desk().widget_shows("branch").cloned(),
                    said,
                    shell.sent[last..].to_vec(),
                )
            })
        );
        std::thread::sleep(Duration::from_millis(10));
        desk.draw();
    }
}

/// Goes through the first start with the stand-in as the model.
fn begin(desk: &mut Desk, host: &Host, model: &Model) {
    until(desk, "the start", |desk| desk.sees("Connect a model"));
    connect(&host.orders(), model);
    until(desk, "the model", |desk| {
        desk.shell(|shell, _, _| shell.desk().model() == Some("stand-in"))
    });
    until(desk, "an answer to the step", |desk| desk.sees("Continue"));
    while !desk.sees("Start") {
        desk.click("Continue");
    }
    desk.click("Start");
}

/// A saved local default must not pin the composer to this computer. Use the real
/// host and store: the sample used to activate a provider even when the store did not.
#[test]
fn the_composer_can_leave_a_local_model_and_keeps_the_choice_after_restart() {
    use argentum_view::domain::ProviderProfile;

    let server = Model::start();
    let root = tempfile::tempdir().expect("a temporary profile");
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    begin(&mut desk, &host, &server);

    let local = ProviderProfile {
        model: "picker-local.gguf".into(),
        ..ProviderProfile::default_llama_cpp()
    };
    host.orders()
        .send(Order::App(AppCommand::SaveProviderProfile {
            profile: local,
        }))
        .expect("an open host");
    until(&mut desk, "the selected local model", |desk| {
        desk.shell(|shell, _, _| shell.desk().model() == Some("picker-local.gguf"))
    });
    let label = desk.shell(|shell, _, _| shell.desk().model_name().expect("the local model"));
    desk.click(&label);
    until(&mut desk, "the other provider's catalog", |desk| {
        desk.sees("stand-in-2")
    });
    desk.click("stand-in-2");

    let switched = |desk: &mut Desk| {
        desk.shell(|shell, _, _| {
            let state = shell.desk();
            state.profile().is_some_and(|p| p.id == "stand-in")
                && state.model() == Some("stand-in-2")
        }) && desk.sees("stand-in-2")
    };
    until(&mut desk, "the newly active provider and model", switched);
    host.close();

    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    until(&mut desk, "the same choice from disk", switched);
    host.close();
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
    assert!(desk.sees("project"));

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
    begin(&mut desk, &host, &model);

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

/// A question on the side is answered by the model while the chat stays as it is.
#[test]
fn a_question_on_the_side_is_answered_beside_the_chat() {
    let model = Model::start();
    let root = tempfile::tempdir().expect("a folder");
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    begin(&mut desk, &host, &model);
    desk.types("Remember the word lantern");
    desk.click("Send");
    let is_done = |desk: &mut Desk| {
        desk.shell(|shell, _, _| !shell.live() && !shell.desk().entries().is_empty())
    };
    until(&mut desk, "the answer", |desk| {
        is_done(desk) && desk.sees("Copy")
    });
    let prompts = desk.prompts();
    let answers = |desk: &mut Desk| {
        desk.shell(|shell, _, _| {
            let talk = shell.desk().aside().expect("a talk");
            let turns = talk.turns().iter();
            let texts = turns.filter_map(|(turn, _)| match &turn.steps().get(turn.answer()?)?.1 {
                Step::Said { text, .. } => Some(text.clone()),
                _ => None,
            });
            (talk.works(), texts.collect::<Vec<_>>())
        })
    };
    desk.keys("ctrl-;");
    for (ix, question) in ["Which word was it?", "And why?"].into_iter().enumerate() {
        desk.types(question);
        desk.keys("enter");
        until(&mut desk, "the answer on the side", |desk| {
            answers(desk) == (false, vec!["All good.".to_owned(); ix + 1])
        });
    }
    let asked = model.asked();
    let last = asked.last().expect("a request").to_string();
    for part in ["lantern", "Which word was it?", "And why?"] {
        assert!(last.contains(part), "{part}");
    }
    assert_eq!(desk.prompts(), prompts);
    // The next message does not carry the talk along.
    desk.keys("escape");
    desk.types("Go on");
    desk.click("Send");
    until(&mut desk, "the next answer", |desk| {
        is_done(desk) && desk.prompts().len() == 2
    });
    let next = model.asked().last().expect("a request").to_string();
    assert!(next.contains("Go on") && !next.contains("Which word was it?"));
    host.close();
}

/// A goal with a check: the model works, the check really runs, and the person says when
/// it is reached. Then one without a check in the same program.
#[test]
fn a_goal_is_worked_on_until_its_check_passes() {
    let model = Model::start();
    let root = tempfile::tempdir().expect("a folder");
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).expect("a folder for the crate");
    let write = |name: &str, text: &str| std::fs::write(project.join(name), text).expect("a file");
    write(
        "Cargo.toml",
        "[package]\nname = \"small\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
    write("src/lib.rs", "pub fn one() -> u8 {\n    1\n}\n");
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    begin(&mut desk, &host, &model);

    desk.click("Add files and more");
    desk.click("Goal");
    until(&mut desk, "the checks", |desk| desk.sees("cargo fmt"));
    desk.types("The crate is formatted");
    desk.click("cargo fmt");
    desk.click("I confirm it myself");
    desk.click("Start");
    // The check is a command like any other, so it is asked about.
    until(&mut desk, "the question", |desk| desk.sees("Allow once"));
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    until(&mut desk, "the check", |desk| desk.sees("Confirm"));
    let checks = desk.shell(|shell, _, _| shell.desk().goal_checks());
    assert!(checks.iter().all(|check| check.passes == Some(true)));
    // The check stays where it was, also after the chat was read again.
    let own = desk.shell(|shell, _, _| {
        let count = shell.desk().entries().len();
        let turns = (0..count).filter_map(|ix| shell.desk().turn(ix)?.own);
        turns.collect::<Vec<_>>()
    });
    assert_eq!(own, [Own::Work, Own::Check, Own::Work]);
    let texts = desk.shell(|shell, _, cx| shell.chat().read(cx).everything());
    assert!(texts.contains("The crate is there."), "{texts}");
    assert!(!texts.contains("\"status\""), "{texts}");
    // The chat is called after its goal, not after what the app asked for.
    assert!(desk.sees("The crate is formatted"));
    desk.click("Confirm");
    until(&mut desk, "the end", |desk| desk.sees("Remove goal"));
    desk.click("Remove goal");
    until(&mut desk, "nothing", |desk| !desk.sees("Remove goal"));

    desk.keys("ctrl-n");
    desk.click("Add files and more");
    desk.click("Goal");
    desk.types("Something small");
    desk.click("Start");
    until(&mut desk, "the answer", |desk| {
        desk.shell(|shell, _, _| !shell.live()) && desk.sees("Continue goal")
    });
    let asked = model.asked();
    let last = asked.last().expect("a question").to_string();
    assert!(last.contains("Something small"), "{last}");
    let goal = desk.shell(|shell, _, _| shell.desk().goal().cloned());
    let account = goal.and_then(|goal| goal.accounting).expect("an account");
    // It went on once by itself. Two runs that only talk are enough.
    assert_eq!(account.counters.iterations, 2);
    assert_eq!(account.counters.observed_tokens, 2 * 1234);
    host.close();
}

/// The agent makes a widget that runs a command. Both are asked for, each on its own.
#[test]
fn the_agent_makes_a_widget_and_its_command_waits_for_a_yes() {
    let model = Model::start();
    let root = tempfile::tempdir().expect("a folder");
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    begin(&mut desk, &host, &model);
    desk.shell(|shell, _, cx| {
        let command = AppCommand::SetHarnessCapabilityEnabled {
            capability_id: WIDGETS.into(),
            enabled: true,
        };
        shell.desk().out.push(Order::App(command));
        shell.hear(Vec::new(), cx);
    });
    until(&mut desk, "the module", |desk| {
        desk.shell(|shell, _, cx| shell.settings().read(cx).book().has_module(WIDGETS))
    });

    desk.types("Show the branch");
    desk.click("Send");
    until(&mut desk, "the question", |desk| desk.sees("Allow once"));
    assert!(!desk.sees("Branch"));
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    // While the run ends the sidebar still changes, and a click could miss.
    until(&mut desk, "the widget", |desk| {
        desk.sees("Branch: always allow") && desk.shell(|shell, _, _| !shell.live())
    });
    let shows = |desk: &mut Desk| {
        desk.shell(|shell, _, _| {
            let reading = shell.desk().widget_shows("branch");
            reading.map(|reading| in_short(&reading.parts))
        })
    };
    assert_eq!(shows(&mut desk).as_deref(), Some(""));
    desk.shell(|shell, _, _| shell.widgets_wait_to_answer());
    desk.click("Branch: always allow");
    // The first start of a program on a fresh machine can take longer than a widget
    // waits for it, so it is asked again, as its owner would.
    let asked = std::cell::Cell::new(Instant::now());
    let again = |desk: &mut Desk| {
        if asked.get().elapsed() > Duration::from_secs(40) {
            asked.set(Instant::now());
            desk.shell(|shell, _, cx| {
                let id = "branch".into();
                let order = Order::App(AppCommand::RefreshWidget { id });
                shell.desk().out.push(order);
                shell.hear(Vec::new(), cx);
            });
        }
        shows(desk).as_deref() == Some("Now on: main")
    };
    until(&mut desk, "the value", again);
    assert!(!desk.sees("Branch: always allow"));
    host.close();

    // The widget and the yes are kept.
    let (host, news) = Host::start(source(&root));
    let mut desk = Desk::with(Source::Host(host.orders(), news));
    asked.set(Instant::now());
    until(&mut desk, "the value again", again);
    host.close();
}
