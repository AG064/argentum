// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A conversation used for pictures, tests and `--sample`.

use argentum_view::turn::{Call, Change, Key, Look, Outcome, Turn};

pub const FIRST: &str = "Every row was committed on its own. I put the inserts in one transaction and added a `busy_timeout`, so readers wait instead of failing.\n\n```rust\nlet tx = connection.transaction()?;\nfor row in rows {\n    insert_session(&tx, &row)?; // one commit for all rows\n}\ntx.commit()?;\n```\n\n| Step | Before | After |\n|---|---:|---:|\n| Import, 40,000 rows | 94 s | 2.1 s |\n| Lookup | 3 ms | 3 ms |\n\nThe existing tests pass. See the [SQLite docs](https://www.sqlite.org/lang_transaction.html) for why this matters.";

pub const LAST: &str = "The import now shows a progress bar, and a new test proves that the number never goes back.\n\n- Progress comes from the insert loop, every 200 rows.\n- The bar holds its last value while the transaction commits.";

fn key(name: &str) -> Key {
    Key::new(name)
}

fn end(name: &str, outcome: Outcome, seconds: u32) -> Change {
    Change::CallEnded {
        key: key(name),
        outcome,
        seconds: Some(seconds),
    }
}

fn edited(name: &str, path: &str, added: u32, removed: u32, diff: &str) -> Change {
    Change::Edited {
        key: key(name),
        path: path.into(),
        added,
        removed,
        diff: diff.into(),
    }
}

pub fn first() -> Turn {
    let mut turn =
        Turn::new("Importing old sessions takes a minute and a half. Find out why and fix it.");
    let diff = "@@ -41,7 +41,9 @@ pub fn import_sessions(rows: &[Row]) -> Result<()> {\n     let connection = open()?;\n-    for row in rows {\n-        insert_session(&connection, row)?;\n-    }\n+    let tx = connection.transaction()?;\n+    for row in rows {\n+        insert_session(&tx, row)?;\n+    }\n+    tx.commit()?;\n     Ok(())";
    for change in [
        Change::Think(key("t1"), "The import reads quickly, so the time must go into writing. Each insert may open its own transaction.".into()),
        Change::ThinkEnded(key("t1"), 6),
        Change::CallStarted(key("a1"), Call::Look(Look::Read, "crates/argentum-store/src/import.rs".into())),
        end("a1", Outcome::Done, 0),
        Change::CallStarted(key("a2"), Call::Look(Look::Search, "transaction(".into())),
        end("a2", Outcome::Done, 0),
        Change::CallStarted(key("a3"), Call::Edit("crates/argentum-store/src/import.rs".into())),
        edited("a3", "crates/argentum-store/src/import.rs", 42, 11, diff),
        end("a3", Outcome::Done, 1),
        Change::CallStarted(key("a4"), Call::Run("cargo test -p argentum-store".into())),
        Change::CallOutput(key("a4"), "running 218 tests\ntest result: ok. 218 passed; 0 failed; finished in 21.40s".into()),
        end("a4", Outcome::Done, 48),
        Change::Say(key("s9"), FIRST.into()),
        Change::Ended(Outcome::Done, 125),
    ] {
        turn.apply(change);
    }
    turn
}

/// The second run, event by event, so a window can play it.
pub fn second() -> (Turn, Vec<Change>) {
    let turn = Turn::new(
        "Good. Show progress while it runs, and add a test that the number never goes backwards.",
    );
    let changes = vec![
        Change::Think(
            key("t1"),
            "The insert loop is the only place that knows how many rows are done. ".into(),
        ),
        Change::Think(
            key("t1"),
            "Reporting every row would be slow, so every 200 rows is enough.".into(),
        ),
        Change::ThinkEnded(key("t1"), 4),
        Change::Say(
            key("s1"),
            "The insert loop is the only place that knows how far it is. ".into(),
        ),
        Change::Say(key("s1"), "I will report from there.".into()),
        Change::SayEnded(key("s1")),
        Change::CallStarted(
            key("b1"),
            Call::Look(Look::Read, "crates/argentum-store/src/import.rs".into()),
        ),
        end("b1", Outcome::Done, 0),
        Change::CallStarted(
            key("b2"),
            Call::Look(Look::Read, "crates/argentum-store/src/progress.rs".into()),
        ),
        end("b2", Outcome::Done, 0),
        Change::CallStarted(key("b3"), Call::Look(Look::Search, "fn report".into())),
        end("b3", Outcome::Done, 0),
        Change::CallStarted(
            key("b4"),
            Call::Edit("crates/argentum-store/src/import.rs".into()),
        ),
        edited(
            "b4",
            "crates/argentum-store/src/import.rs",
            24,
            6,
            "@@ -48,6 +48,12 @@\n     for (done, row) in rows.iter().enumerate() {\n         insert_session(&tx, row)?;\n+        if done % 200 == 0 {\n+            progress.report(done);\n+        }\n     }",
        ),
        edited(
            "b4",
            "crates/argentum-store/src/progress.rs",
            11,
            2,
            "@@ -3,4 +3,9 @@\n pub struct Progress {\n-    value: usize,\n+    value: AtomicUsize,\n }",
        ),
        end("b4", Outcome::Done, 1),
        Change::Say(
            key("s2"),
            "Now a test that feeds rows in uneven batches ".into(),
        ),
        Change::Say(
            key("s2"),
            "and checks that the number never goes down.".into(),
        ),
        Change::SayEnded(key("s2")),
        Change::CallStarted(
            key("b5"),
            Call::Edit("crates/argentum-store/tests/import_tests.rs".into()),
        ),
        edited(
            "b5",
            "crates/argentum-store/tests/import_tests.rs",
            38,
            0,
            "@@ -0,0 +1,4 @@\n+#[test]\n+fn progress_never_goes_back() {\n+    let seen = import_in(&[1, 700, 3]);\n+}",
        ),
        end("b5", Outcome::Done, 1),
        Change::CallStarted(
            key("b6"),
            Call::Run("cargo test -p argentum-store import".into()),
        ),
        Change::CallOutput(key("b6"), "   Compiling argentum-store v0.1.10\n".into()),
        Change::CallOutput(key("b6"), "    Finished `test` profile in 9.81s\n".into()),
        Change::CallOutput(
            key("b6"),
            "test import_tests::progress_never_goes_back ... ok\n".into(),
        ),
        Change::CallOutput(key("b6"), "test result: ok. 14 passed; 0 failed".into()),
        end("b6", Outcome::Done, 21),
        Change::Say(key("s3"), "The import now shows a progress bar, ".into()),
        Change::Say(
            key("s3"),
            LAST["The import now shows a progress bar, ".len()..].into(),
        ),
        Change::Ended(Outcome::Done, 72),
    ];
    (turn, changes)
}

/// Changes to apply so that the run stops at its question about a command.
pub const AT_QUESTION: usize = 22;
