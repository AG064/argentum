// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::reply_steps::{step_start, thought_mark, tool_mark};
use uuid::Uuid;

use super::*;
use crate::turn::{Step, With};

fn trace(id: Uuid, tool: &str, summary: &str, result: ToolResultState) -> ToolTrace {
    ToolTrace {
        id,
        run_id: Uuid::nil(),
        tool_id: tool.into(),
        summary: summary.into(),
        duration_ms: (result != ToolResultState::Running).then_some(1400),
        result,
        within: None,
    }
}

/// A run as the runtime reports it, and as it stores it.
#[derive(Default)]
struct Run {
    turn: Turn,
    follow: Follow,
    reasoning: String,
    text: String,
    traces: Vec<ToolTrace>,
    keys: Vec<Key>,
}

impl Run {
    fn check(&mut self) {
        let now: Vec<Key> = self
            .turn
            .steps()
            .iter()
            .map(|(key, _)| key.clone())
            .collect();
        assert!(
            now.starts_with(&self.keys),
            "{:?} became {now:?}",
            self.keys
        );
        self.keys = now;
    }

    fn think(&mut self, text: &str) {
        self.reasoning.push_str(text);
        self.follow.reasoning(&mut self.turn, text);
        self.check();
    }

    fn say(&mut self, text: &str) {
        self.text.push_str(text);
        self.follow.text(&mut self.turn, text);
        self.check();
    }

    fn request(&mut self) {
        if !self.reasoning.is_empty() || !self.text.is_empty() {
            self.think(&step_start(self.text.len()));
        }
    }

    fn call(&mut self, tool: &str, before: &str, after: &str, result: ToolResultState) {
        let id = Uuid::new_v4();
        self.think(&tool_mark(self.text.len(), &id.to_string()));
        let start = trace(id, tool, before, ToolResultState::Running);
        self.follow.started(&mut self.turn, &start);
        self.check();
        let end = trace(id, tool, after, result);
        self.follow.finished(&mut self.turn, &end);
        self.traces.push(end);
        self.check();
    }

    fn compare(mut self) -> Turn {
        self.turn.apply(Change::Ended(Outcome::Done, 9));
        let traces: Vec<&ToolTrace> = self.traces.iter().collect();
        let stored = Stored {
            prompt: "",
            reasoning: &self.reasoning,
            text: &self.text,
            traces: &traces,
            told: &[],
            outcome: Outcome::Done,
            seconds: 9,
        }
        .turn();
        let steps = |turn: &Turn| -> Vec<Step> {
            turn.steps().iter().map(|(_, step)| step.clone()).collect()
        };
        assert_eq!(steps(&self.turn), steps(&stored), "{:?}", self.reasoning);
        self.turn
    }
}

/// Small and always the same, so a failure can be run again.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % sides
    }
}

/// The promise behind the chat: watching a run and opening it later show the same
/// steps, and no step ever moves.
#[test]
fn a_run_looks_the_same_live_and_opened_later() {
    const WORDS: [&str; 9] = [
        "Look ",
        "at\n\n",
        "the ",
        " import",
        ".\n",
        "  ",
        "\n",
        "\u{e4}\u{1d11e}",
        "- a\n- b",
    ];
    for seed in 0..600 {
        let mut dice = Dice(seed);
        let mut run = Run::default();
        for _ in 0..=dice.roll(5) {
            run.request();
            let thoughts = dice.roll(5);
            for _ in 0..thoughts {
                run.think(WORDS[dice.roll(9) as usize]);
            }
            if thoughts > 0 && dice.roll(4) > 0 {
                run.think(&thought_mark(dice.roll(9000)));
            }
            let tagged = dice.roll(6) == 0;
            if tagged {
                run.say("<thi");
                run.say("nk>Tagged");
                run.say(" thought</think>");
            }
            for _ in 0..dice.roll(4) {
                run.say(WORDS[dice.roll(9) as usize]);
            }
            for _ in 0..dice.roll(4) {
                match dice.roll(4) {
                    0 => run.call(
                        "read_text",
                        "src/a.rs",
                        "src/a.rs",
                        ToolResultState::Succeeded,
                    ),
                    1 => run.call(
                        "execute_shell",
                        "cargo test\ncwd workspace root; timeout 1000 ms; environment none",
                        "cargo test\ncwd workspace root; timeout 1000 ms; environment none Exited with code 1.",
                        ToolResultState::Failed,
                    ),
                    2 => run.call(
                        "apply_patch",
                        "Modify \"src/a.rs\"\nCreate \"src/b \\\"c\\\".rs\"",
                        "Modified \"src/a.rs\"\nCreated \"src/b \\\"c\\\".rs\"",
                        ToolResultState::Succeeded,
                    ),
                    _ => run.call(
                        "git_write",
                        "Git branch switch; name=main",
                        "Git branch switch; name=main",
                        ToolResultState::Succeeded,
                    ),
                }
                if dice.roll(3) == 0 {
                    run.say(WORDS[dice.roll(5) as usize]);
                }
            }
        }
        run.compare();
    }
}

/// The window may get several pieces of the stream joined into one.
#[test]
fn joined_pieces_say_the_same() {
    let id = Uuid::new_v4();
    let pieces = [
        "I should ".to_owned(),
        "look.".to_owned(),
        thought_mark(2_600),
        tool_mark(6, &id.to_string()),
        step_start(6),
        "Now fix".to_owned(),
    ];
    let (mut one, mut all) = (Run::default(), Run::default());
    one.say("Start.");
    all.say("Start.");
    for piece in &pieces {
        one.think(piece);
    }
    all.think(&pieces.concat());
    assert_eq!(one.turn, all.turn);
    let thoughts: Vec<_> = one
        .turn
        .steps()
        .iter()
        .filter_map(|(_, step)| match step {
            Step::Thought { text, seconds } => Some((text.as_str(), *seconds)),
            _ => None,
        })
        .collect();
    assert_eq!(thoughts, [("I should look.", Some(3)), ("Now fix", None)]);
}

#[test]
fn a_failed_command_says_why_and_a_refused_one_did_not_run() {
    let mut run = Run::default();
    run.call(
        "execute_shell",
        "run --token=abcdef123456\nsecond line\ncwd app; timeout 1000 ms; environment A, B",
        "run --token=abcdef123456\nsecond line\ncwd app; timeout 1000 ms; environment A, B Exited with code 7.",
        ToolResultState::Failed,
    );
    let id = Uuid::new_v4();
    let refused = ToolTrace {
        duration_ms: Some(0),
        ..trace(
            id,
            "execute_shell",
            "rm x\ncwd workspace root; timeout 1 ms; environment none",
            ToolResultState::Failed,
        )
    };
    run.follow.finished(&mut run.turn, &refused);
    let [(
        _,
        Step::Ran {
            command,
            output,
            outcome,
            ..
        },
    ), (
        _,
        Step::Ran {
            command: second,
            outcome: other,
            output: none,
            ..
        },
    )] = run.turn.steps()
    else {
        panic!("{:?}", run.turn.steps());
    };
    assert!(
        command.ends_with("\nsecond line") && !command.contains("abcdef"),
        "{command}"
    );
    assert_eq!(
        (output.as_str(), *outcome),
        ("Exited with code 7.", Outcome::Failed)
    );
    assert_eq!(
        (second.as_str(), *other, none.as_str()),
        ("rm x", Outcome::Skipped, "")
    );
}

#[test]
fn changes_find_their_edit() {
    let mut run = Run::default();
    let both = "Modify \"a.rs\"\nCreate \"b.rs\"";
    run.call("apply_patch", both, both, ToolResultState::Succeeded);
    run.call(
        "edit_text",
        "Modify \"a.rs\"",
        "Line replacement: Modified \"a.rs\"",
        ToolResultState::Succeeded,
    );
    assert!(run.turn.record("1", "a.rs", 4, 1));
    assert!(run.turn.record("2", "b.rs", 9, 0));
    assert!(run.turn.record("3", "a.rs", 1, 1));
    // The same record twice counts once.
    assert!(run.turn.record("3", "a.rs", 1, 1));
    assert!(!run.turn.record("4", "a.rs", 1, 1));
    assert_eq!(run.turn.changed(), (14, 2));
    assert!(run.turn.lines("2", "+new"));
    assert!(!run.turn.lines("9", "+new"));
    assert_eq!(run.keys.len(), 3);
}

#[test]
fn typed_text_and_hashes_never_show() {
    let mut run = Run::default();
    run.call(
        "desktop_run",
        "window \"Bank\"\ntype hunter2",
        "window \"Bank\"\ntype hunter2",
        ToolResultState::Succeeded,
    );
    run.call(
        "extension",
        "reviewed extension operation 9f86d081",
        "reviewed extension operation 9f86d081",
        ToolResultState::Succeeded,
    );
    let shown = format!("{:?}", run.turn.steps());
    assert!(
        !shown.contains("hunter2") && !shown.contains("9f86") && shown.contains("Bank"),
        "{shown}"
    );
}

/// A computer has windows and a phone has apps.
#[test]
fn what_was_read_goes_by_its_name() {
    let mut run = Run::default();
    let targets = [
        "apps on this phone",
        "app \"Clock\"",
        "open windows",
        "window \"Bank \\\"A\\\"\"",
    ];
    for target in targets {
        run.call("desktop_look", target, target, ToolResultState::Succeeded);
    }
    let shown = format!("{:?}", run.turn.steps());
    for words in [
        "Looked at your apps",
        "Read an app",
        "Clock",
        "Looked at the open windows",
        "Read a window",
        "Bank ",
    ] {
        assert!(shown.contains(words), "{words}: {shown}");
    }
}

#[test]
fn a_tool_of_a_server_goes_by_the_servers_name() {
    let mut run = Run::default();
    for target in ["Tickets: its tools", "Tickets: read"] {
        run.call("extension", target, target, ToolResultState::Succeeded);
    }
    let shown = format!("{:?}", run.turn.steps());
    assert!(shown.contains("Looked at Tickets"), "{shown}");
    assert!(shown.contains("Used Tickets") && shown.contains("read"));
}

#[test]
fn a_search_shows_what_it_looked_for() {
    let mut turn = Turn::new("");
    let mut follow = Follow::default();
    let id = Uuid::new_v4();
    follow.described(id, "Searched for \"busy_timeout\"");
    follow.started(
        &mut turn,
        &trace(id, "search_text", "src", ToolResultState::Running),
    );
    let [(_, Step::Looked(all))] = turn.steps() else {
        panic!()
    };
    assert_eq!(all[0].what, "busy_timeout");
}

/// Chats from before steps had places still open, with their calls above the answer.
#[test]
fn an_old_reply_keeps_its_calls_and_its_answer() {
    let read = trace(
        Uuid::new_v4(),
        "read_text",
        "a.rs",
        ToolResultState::Succeeded,
    );
    let turn = Stored {
        prompt: "Fix it",
        reasoning: "Think first",
        text: "Done.",
        traces: &[&read],
        told: &[],
        outcome: Outcome::Done,
        seconds: 5,
    }
    .turn();
    assert!(matches!(
        turn.steps(),
        [
            (_, Step::Thought { .. }),
            (_, Step::Looked(_)),
            (_, Step::Said { .. })
        ]
    ));
    assert_eq!(turn.answer(), Some(2));
}

/// What was checked stands first, and then what was found, whether it worked or not.
#[test]
fn a_code_check_says_what_it_looked_at_and_what_it_found() {
    use ToolResultState::{Failed, Succeeded};
    let mut run = Run::default();
    let check = |run: &mut Run, server: &str, after: &str, result| {
        let id = Uuid::new_v4();
        run.think(&tool_mark(0, &id.to_string()));
        // The runtime says what is asked just before it starts.
        let what = after.split_once("\n\n").unwrap().0;
        run.follow.described(id, what);
        let start = trace(id, CODE_TOOL, server, ToolResultState::Running);
        run.follow.started(&mut run.turn, &start);
        let end = trace(id, CODE_TOOL, after, result);
        run.follow.finished(&mut run.turn, &end);
        run.traces.push(end);
        run.check();
    };
    let found = "Checked src/a.rs\n\n1 problem\nsrc/a.rs:3:5 error: no such name";
    check(&mut run, "rust-analyzer", found, Succeeded);
    let missing = "Looked for uses of Row\n\nThis computer has no gopls.";
    check(&mut run, "gopls", missing, Failed);
    let turn = run.compare();
    let steps: Vec<_> = turn
        .steps()
        .iter()
        .filter_map(|(_, step)| match step {
            Step::Used {
                with,
                name,
                detail,
                outcome,
            } => Some((
                *with == With::Code,
                name.as_str(),
                detail.as_str(),
                *outcome,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        steps,
        [
            (
                true,
                "Checked src/a.rs",
                "1 problem\nsrc/a.rs:3:5 error: no such name",
                Outcome::Done
            ),
            (
                true,
                "Looked for uses of Row",
                "This computer has no gopls.",
                Outcome::Failed
            ),
        ]
    );
}

/// Two helpers work side by side. Each holds its own calls, watched or opened later.
#[test]
fn helpers_hold_what_they_did_and_what_they_answered() {
    use ToolResultState::{Failed, Running, Succeeded};
    let mut run = Run::default();
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    let (read, write, shell) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    run.think("Two parts.");
    for helper in [first, second] {
        run.think(&tool_mark(0, &helper.to_string()));
    }
    let of = |helper, id, tool: &str, summary: &str, result| ToolTrace {
        within: Some(helper),
        ..trace(id, tool, summary, result)
    };
    let command = "cargo test\ncwd workspace root; timeout 1000 ms; environment none";
    let edit = "Modified \"src/a.rs\"";
    let events = [
        trace(first, HELPER_TOOL, "Fix the import", Running),
        trace(second, HELPER_TOOL, "Run the tests", Running),
        of(first, read, "read_text", "src/a.rs", Running),
        of(second, shell, "execute_shell", command, Running),
        of(first, read, "read_text", "src/a.rs", Succeeded),
        of(first, write, "edit_text", edit, Running),
        of(second, shell, "execute_shell", command, Succeeded),
        of(first, write, "edit_text", edit, Succeeded),
        trace(
            second,
            HELPER_TOOL,
            "Run the tests\n\nNo answer came.",
            Failed,
        ),
        trace(
            first,
            HELPER_TOOL,
            "Fix the import\n\nIt is **fixed**.",
            Succeeded,
        ),
    ];
    for event in events {
        if event.result == Running {
            run.follow.started(&mut run.turn, &event);
        } else {
            run.follow.finished(&mut run.turn, &event);
            // Said twice, it still shows once.
            run.follow.finished(&mut run.turn, &event);
            run.traces.push(event);
        }
        run.check();
    }
    run.say("Done.");
    let mut turn = run.compare();

    let kinds = |turn: &Turn| -> Vec<&'static str> {
        let kind = |(_, step): &(Key, Step)| match step {
            Step::Thought { .. } => "thought",
            Step::Said { .. } => "said",
            Step::Looked(_) => "looked",
            Step::Ran { .. } => "ran",
            Step::Edited { .. } => "edited",
            Step::Helped(_) => "helped",
            Step::Told(_) | Step::Used { .. } => "other",
        };
        turn.steps().iter().map(kind).collect()
    };
    assert_eq!(kinds(&turn), ["thought", "helped", "helped", "said"]);
    assert_eq!(turn.answer(), Some(3));
    let key = |id: Uuid| Key(id.to_string());
    let helper = turn.helper(&key(first)).unwrap();
    assert_eq!(helper.prompt, "Fix the import");
    assert_eq!(kinds(helper), ["looked", "edited", "said"]);
    assert_eq!(helper.phase, crate::turn::Phase::Ended(Outcome::Done));
    let helper = turn.helper(&key(second)).unwrap();
    assert_eq!(kinds(helper), ["ran", "said"]);
    assert_eq!(helper.phase, crate::turn::Phase::Ended(Outcome::Failed));

    // What belongs to a call finds it, wherever it is.
    assert!(turn.has(&key(shell)) && !turn.has(&key(Uuid::new_v4())));
    turn.apply(Change::Output(key(shell), "ok".into()));
    let ran = &turn.helper(&key(second)).unwrap().steps()[0].1;
    assert!(matches!(ran, Step::Ran { output, .. } if output == "ok"));
    assert!(turn.record("change", "src/a.rs", 5, 2) && turn.has_record("change"));
    assert!(turn.lines("change", "+a"));
    assert_eq!(turn.changed(), (5, 2));
    assert_eq!(turn.edits(), [("src/a.rs", 5, 2)]);
}

/// A run that stops takes its helpers with it.
#[test]
fn a_helper_that_was_cut_off_does_not_go_on() {
    let mut turn = Turn::new("Go");
    let mut follow = Follow::default();
    let helper = Uuid::new_v4();
    let start = trace(helper, HELPER_TOOL, "Look around", ToolResultState::Running);
    follow.started(&mut turn, &start);
    let read = ToolTrace {
        within: Some(helper),
        ..trace(
            Uuid::new_v4(),
            "read_text",
            "a.rs",
            ToolResultState::Running,
        )
    };
    follow.started(&mut turn, &read);
    turn.apply(Change::Ended(Outcome::Stopped, 4));
    let helper = turn.helper(&Key(helper.to_string())).unwrap();
    assert_eq!(helper.phase, crate::turn::Phase::Ended(Outcome::Stopped));
    assert!(
        matches!(&helper.steps()[0].1, Step::Looked(all) if all[0].outcome == Outcome::Stopped)
    );
}
