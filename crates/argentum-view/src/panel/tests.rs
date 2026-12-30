// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    session_work::WorkPiece, FileChangeOrigin, SessionId, Sha256Digest, ToolCallId,
    ToolResultState, ToolTrace,
};
use time::OffsetDateTime;
use uuid::Uuid;

use super::*;

fn tool(run_id: RunId, tool_id: &str, summary: &str, result: ToolResultState) -> WorkKind {
    WorkKind::Tool(ToolTrace {
        id: ToolCallId::new_v4(),
        run_id,
        tool_id: tool_id.into(),
        summary: summary.into(),
        result,
        duration_ms: Some(1_000),
        within: None,
    })
}

#[test]
fn the_time_of_a_run_is_never_counted_twice() {
    let run_id = RunId::new_v4();
    let piece = |what, from_ms, to_ms| WorkPiece {
        what,
        from_ms,
        to_ms,
    };
    let done = ToolResultState::Succeeded;
    let work = SessionWork {
        session_id: SessionId::new_v4(),
        runs: vec![RunWork {
            run_id,
            began_at: OffsetDateTime::UNIX_EPOCH,
            total_ms: 20_000,
            ended: true,
            pieces: vec![
                piece(WorkKind::Model, 0, 5_000),
                // Two at once.
                piece(
                    tool(run_id, "read_text", "src/a.rs", done.clone()),
                    5_000,
                    8_000,
                ),
                piece(
                    tool(run_id, "read_text", "src/b.rs", done.clone()),
                    6_000,
                    9_000,
                ),
                piece(WorkKind::Waiting, 10_000, 16_000),
                piece(
                    tool(
                        run_id,
                        "execute_shell",
                        "cargo test\ncwd .",
                        ToolResultState::Failed,
                    ),
                    15_000,
                    20_000,
                ),
            ],
        }],
        requests: Vec::new(),
        truncated: false,
    };
    let pace = pace(&work, None).unwrap();
    assert_eq!((pace.place, pace.of, pace.live), (1, 1, false));
    assert_eq!(
        pace.shares,
        [
            (Sort::Model, 5_000),
            (Sort::Reading, 4_000),
            (Sort::Commands, 4_000),
            (Sort::Waiting, 6_000),
        ]
    );
    let names: Vec<_> = pace
        .pieces
        .iter()
        .map(|piece| piece.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Model",
            "Read a.rs",
            "Read b.rs",
            "Waiting for you",
            "cargo test"
        ]
    );
    assert_eq!(pace.pieces[1].whole, "Read src/a.rs");
    assert_eq!(pace.pieces[4].outcome, Outcome::Failed);
    assert_eq!((pace.pieces[4].from, pace.pieces[4].width), (0.75, 0.25));
    assert_eq!(super::pace(&work, Some(RunId::new_v4())), None);
}

#[test]
fn what_a_model_holds_is_named_as_people_know_it() {
    for (tokens, shown) in [
        (128_000, "128k context"),
        (131_072, "128k context"),
        (65_536, "64k context"),
        (200_000, "200k context"),
        (1_000_000, "1M context"),
        (1_048_576, "1M context"),
    ] {
        assert_eq!(holds(tokens), shown);
    }
}

#[test]
fn numbers_are_short() {
    let tokens = [
        812, 1_000, 7_449, 9_990, 128_400, 999_600, 1_240_000, 12_000_000,
    ];
    assert_eq!(
        tokens.map(short),
        ["812", "1k", "7.4k", "10k", "128k", "1M", "1.2M", "12M"]
    );
    let times = [380, 9_900, 9_960, 59_600, 185_000, 3_600_000, 4_800_000];
    assert_eq!(
        times.map(time),
        ["0.4s", "9.9s", "10s", "1m", "3m 5s", "1h", "1h 20m"]
    );
}

fn change(path: &str, before: &str, after: &str) -> FileChangeRecord {
    let kept = |text: &str| {
        (!text.is_empty()).then(|| FileSnapshotRef {
            digest: Sha256Digest(text.into()),
            size_bytes: 1,
            retained: true,
        })
    };
    FileChangeRecord {
        id: Uuid::new_v4(),
        change_set_id: Uuid::new_v4(),
        project_id: Uuid::new_v4(),
        session_id: Uuid::new_v4(),
        run_id: Uuid::new_v4(),
        revision: 1,
        relative_path: path.into(),
        kind: FileChangeKind::Modified,
        origin: FileChangeOrigin::ToolCall,
        before: kept(before),
        after: kept(after),
        additions: 3,
        removals: 1,
        line_count_availability: Default::default(),
        restored_from: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
    }
}

#[test]
fn edits_of_a_file_are_one_line_and_a_file_put_back_is_none() {
    let all = [
        change("a.rs", "1", "2"),
        change("new.rs", "", "n"),
        change("a.rs", "2", "3"),
        change("back.rs", "x", "y"),
        change("gone.rs", "g", ""),
        change("back.rs", "y", "x"),
    ];
    let files = changed(&all);
    let names: Vec<_> = files
        .iter()
        .map(|file| (file.path.as_str(), file.kind, file.added, file.removed))
        .collect();
    assert_eq!(
        names,
        [
            ("a.rs", FileChangeKind::Modified, 6, 2),
            ("new.rs", FileChangeKind::Added, 3, 1),
            ("gone.rs", FileChangeKind::Deleted, 3, 1),
        ]
    );
    assert_eq!((files[0].first, files[0].last), (all[0].id, all[2].id));
    // After it was put back, a new edit counts from there.
    let mut all = all.to_vec();
    all.push(change("back.rs", "x", "z"));
    let files = changed(&all);
    let back = files.iter().find(|file| file.path == "back.rs").unwrap();
    assert_eq!(
        (back.first, back.last, back.added),
        (all[6].id, all[6].id, 3)
    );
}

#[test]
fn the_parts_of_the_context_add_up_to_what_is_used() {
    let mut request: RequestAccounting = serde_json::from_value(serde_json::json!({
        "method": "estimated", "capacity_source": "", "budget_revision": Uuid::nil(),
        "profile_id": "p", "model": "m", "provider_endpoint": "", "provider_kind": "OpenAiCompatible",
        "accounted_input": 74_000, "serialized_message_bytes": 240_000, "message_components": {},
        "serialized_catalog_bytes": 48_000, "serialized_envelope_bytes": 200, "output_reserve": 4_000,
        "uncertainty_allowance": 0, "usable_context": 200_000, "separate_input_limit": 180_000,
        "maximum_output": 8_000, "bundled_model_context_limit": null,
        "profile_catalog_context_limit": null, "profile_catalog_source": null, "fits": true
    }))
    .unwrap();
    request
        .message_components
        .insert("host_guidance_and_fresh_instructions".into(), 36_000);
    let runs = [(Uuid::new_v4(), 20_000), (Uuid::new_v4(), 60_000)];
    let filled = Filled::new(&request, 120_000, 2, &runs);
    // The messages share what the chat takes, by their size.
    let chat = filled.parts[1].1;
    let [(first, small), (_, large)] = filled.runs.as_slice() else {
        panic!("{:?}", filled.runs);
    };
    assert_eq!(*first, runs[0].0);
    assert!(small * 3 <= large + 3 && chat - (small + large) < 2);
    assert_eq!(filled.percent(), 41);
    assert_eq!(
        (filled.window, filled.summed_up, filled.left_out),
        (180_000, true, 2)
    );
    let parts: Vec<_> = filled.parts.iter().map(|(part, _)| *part).collect();
    assert_eq!(
        parts,
        [Part::Summary, Part::Chat, Part::Tools, Part::Instructions]
    );
    let sum: u64 = filled.parts.iter().map(|(_, tokens)| tokens).sum();
    assert!(filled.used - sum < 4, "{sum}");
    // What a provider counted is right, and the parts keep their shares.
    let share = |filled: &Filled| filled.parts[0].1 * 100 / filled.used;
    let measured = filled
        .clone()
        .measured(filled.used / 2, Some(filled.window * 2));
    assert_eq!(measured.percent(), 10);
    assert_eq!(share(&measured), share(&filled));
}

#[test]
fn a_picture_does_not_make_tools_and_instructions_look_small() {
    let mut request: RequestAccounting = serde_json::from_value(serde_json::json!({
        "method": "estimated", "capacity_source": "", "budget_revision": Uuid::nil(),
        "profile_id": "p", "model": "m", "provider_endpoint": "", "provider_kind": "OpenAiCompatible",
        "accounted_input": 40_000, "serialized_message_bytes": 40_000, "message_components": {
            "host_guidance_and_fresh_instructions": 20_000
        },
        "serialized_catalog_bytes": 50_000, "serialized_envelope_bytes": 0, "output_reserve": 4_000,
        "uncertainty_allowance": 0, "usable_context": 200_000, "separate_input_limit": null,
        "maximum_output": 8_000, "bundled_model_context_limit": null,
        "profile_catalog_context_limit": null, "profile_catalog_source": null, "fits": true
    }))
    .unwrap();
    // A picture of half a megabyte that takes 4,000 tokens.
    request.serialized_message_bytes += 512_000;
    let sizes = [
        ("encoded_picture_bytes", 512_000),
        ("estimated_picture_tokens", 4_000),
    ];
    for (name, value) in sizes {
        request.message_components.insert(name.into(), value);
    }
    assert_eq!(request.pictures().tokens, 4_000);
    let filled = Filled::new(&request, 0, 0, &[]);
    let tokens = |part| filled.parts.iter().find(|(of, _)| *of == part).unwrap().1;
    assert_eq!(tokens(Part::Tools), 20_000);
    assert_eq!(tokens(Part::Chat), 12_000);
    assert_eq!(tokens(Part::Instructions), 8_000);
}

#[test]
fn a_bar_stands_for_what_was_sent_and_a_total_says_when_a_price_is_missing() {
    let request = |input_tokens, cached_input_tokens, took_ms| RequestWork {
        run_id: RunId::nil(),
        ended_at: OffsetDateTime::UNIX_EPOCH,
        took_ms,
        profile_id: "p".into(),
        model: "m".into(),
        side: None,
        input_tokens,
        cached_input_tokens,
        output_tokens: 300,
        reasoning_tokens: 0,
    };
    let bars = bars(&[
        request(1_000, 400, Some(3_000)),
        request(500, 900, Some(200)),
    ]);
    assert_eq!((bars[0].new, bars[0].cached), (600, 400));
    assert_eq!(bars[0].speed(), Some(100));
    // A part is never more than the whole, and a second is needed to know a speed.
    assert_eq!(
        (bars[1].new, bars[1].cached, bars[1].speed()),
        (0, 500, None)
    );
    assert_eq!(bars[1].cached_height, 0.5);

    let mut prices = UsageSettings::default();
    prices.set_price(
        "m",
        Some(argentum_domain::usage_settings::ModelPrice {
            model: "m".into(),
            input: 1_000_000,
            cached_input: Some(100_000),
            output: 2_000_000,
        }),
    );
    let used = |model: &str| SessionModelUsage {
        model: model.into(),
        input_tokens: 1_000,
        cached_input_tokens: 500,
        output_tokens: 100,
        total_tokens: 1_100,
    };
    let all = total(&[used("m"), used("other")], Some(&prices));
    assert_eq!((all.tokens, all.cached, all.partly), (2_200, 50, true));
    assert_eq!(all.cost, Some(750));
    let none = total(&[used("other")], Some(&prices));
    assert_eq!((none.cost, none.partly), (None, false));
}

#[test]
fn a_difference_starts_at_its_first_lines() {
    let whole = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-a\n+b @@\n";
    assert_eq!(only_lines(whole), "- a\n+ b @@");
    let two = "@@ -41,7 +43,9 @@ fn a(b: u8) {\n-a\n@@ -60,2 +64,2 @@\n+@@ -1 +1 @@\n";
    assert_eq!(
        only_lines(two),
        "Line 43  fn a(b: u8)\n- a\nLine 64\n+ @@ -1 +1 @@"
    );
    assert_eq!(only_lines("Binary files differ"), "Binary files differ");
    assert_eq!(only_lines("+mail@@x\n"), "+ mail@@x");
    // An empty line has its sign and nothing after it.
    let end = "+\n  b\n+c\n\\ No newline at end of file\n";
    assert_eq!(only_lines(end), "+\n   b\n+ c");
}
