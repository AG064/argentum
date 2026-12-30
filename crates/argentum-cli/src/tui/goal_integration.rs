// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Goals and questions through the production loop, with a provider that answers over HTTP.

use argentum_domain::GoalLifecycle;
use argentum_view::goal::GO_ON;

use super::*;

const AIM: &str = "Keep the fixture readable";

fn goal(harness: &Harness) -> Option<argentum_domain::Goal> {
    harness.control.goal_accounting_snapshot().unwrap()
}

/// Waits until the goal is settled, which can be after the last line was drawn.
async fn settled(
    harness: &mut Harness,
    is: impl Fn(&argentum_domain::Goal) -> bool,
) -> argentum_domain::Goal {
    for _ in 0..600 {
        if let Some(goal) = goal(harness).filter(|goal| is(goal)) {
            return goal;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the goal is not settled: {:?}", goal(harness));
}

#[tokio::test]
async fn a_goal_goes_on_by_itself_until_the_owner_confirms_it() {
    let mut server = Server::start();
    let mut harness = Harness::start(&server.endpoint).await;
    std::fs::write(
        harness._directory.path().join("queue-fixture.txt"),
        "Read me\n",
    )
    .unwrap();
    harness.submit(&format!("./goal {AIM}"));
    let first = server.request(AIM).await;
    assert!(first.to_string().contains("report_goal_status"));
    let working = harness.view(|view| view.goal.contains(AIM)).await;
    assert!(!working.goal.contains("/goal"), "{}", working.goal);

    // Written meanwhile, it goes first and counts towards the goal.
    harness.submit(B);
    harness.view(|view| view.pending_a == [B]).await;
    server.replies.send(Reply::GoalRead).unwrap();
    server.request_any().await;
    server.replies.send(Reply::Usage(30)).unwrap();
    server.request(B).await;
    server.replies.send(Reply::Usage(20)).unwrap();

    // Then it goes on without anybody asking for it.
    server.request(GO_ON).await;
    server
        .replies
        .send(Reply::Call(
            "report_goal_status",
            json!({"status": "complete", "summary": "The fixture is readable."}),
        ))
        .unwrap();
    server.request_any().await;
    server.replies.send(Reply::Usage(10)).unwrap();
    let asks = harness
        .view(|view| view.goal.ends_with("/goal confirm"))
        .await;
    assert!(asks.goal.starts_with("Goal reached?"), "{}", asks.goal);
    assert!(
        !asks.said.contains(GO_ON),
        "what the app asks by itself is not the owner's"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(server.requests.try_recv().is_err(), "nothing goes on now");

    harness.submit("/goal confirm");
    let done = settled(&mut harness, |goal| {
        goal.lifecycle == GoalLifecycle::Complete
    })
    .await;
    assert_eq!((done.objective.as_str(), done.token_budget), (AIM, None));
    harness
        .view(|view| view.goal.ends_with("/goal clear"))
        .await;
    harness.submit("/goal clear");
    harness.view(|view| view.goal.is_empty()).await;
    assert!(goal(&harness).is_none());
    let (_, tasks, terminal) = harness.finish().await;
    assert_eq!(tasks.len(), 3);
    assert!(terminal
        .iter()
        .all(|(_, state)| *state == TaskLifecycle::Complete));
}

#[tokio::test]
async fn work_on_a_goal_that_gets_nowhere_stops_and_waits() {
    let mut server = Server::start();
    let mut harness = Harness::start(&server.endpoint).await;
    harness.submit(&format!("/goal {AIM}"));
    server.request(AIM).await;
    server.replies.send(Reply::Usage(10)).unwrap();
    server.request(GO_ON).await;
    server.replies.send(Reply::Usage(10)).unwrap();
    let waits = harness
        .view(|view| view.goal.ends_with("/goal resume"))
        .await;
    assert!(!waits.goal.contains(AIM), "it says why: {}", waits.goal);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(server.requests.try_recv().is_err());

    harness.submit("/goal resume");
    server.request(GO_ON).await;
    server.replies.send(Reply::Usage(10)).unwrap();
    server.request(GO_ON).await;
    // Another goal replaces it once nothing works.
    harness.submit("/goal Something else");
    let kept = harness
        .view(|view| view.status.contains("still working"))
        .await;
    assert_eq!(kept.draft, "/goal Something else");
    server.replies.send(Reply::Usage(10)).unwrap();
    harness
        .view(|view| view.goal.ends_with("/goal resume"))
        .await;
    harness.input.send(InputEvent::Enter).unwrap();
    server.request("Something else").await;
    server.replies.send(Reply::Fail).unwrap();
    // A failed run is not tried again.
    harness
        .view(|view| view.goal.ends_with("/goal resume"))
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(server.requests.try_recv().is_err());
    harness.finish().await;
}

#[tokio::test]
async fn stopping_a_run_for_a_goal_pauses_the_goal() {
    let mut server = Server::start();
    let mut harness = Harness::start(&server.endpoint).await;
    harness.submit(&format!("/goal {AIM}"));
    server.request(AIM).await;
    server.replies.send(Reply::HeldDelta).unwrap();
    harness
        .view(|view| view.said.contains("Output arrived"))
        .await;
    harness.submit("/stop");
    let paused = settled(&mut harness, |goal| goal.lifecycle == GoalLifecycle::Paused).await;
    assert_eq!(paused.objective, AIM);
    server.replies.send(Reply::Disconnect).unwrap();
    harness
        .view(|view| view.goal.ends_with("/goal resume"))
        .await;

    harness.submit("/goal resume");
    server.request(GO_ON).await;
    server.replies.send(Reply::HeldDelta).unwrap();
    harness
        .view(|view| view.said.matches("Output arrived").count() > 1)
        .await;
    // Taken away in the middle of the work, it stops the work too.
    harness.submit("/goal clear");
    harness
        .view(|view| view.goal.is_empty() && !view.current_a)
        .await;
    server.replies.send(Reply::Disconnect).unwrap();
    assert!(goal(&harness).is_none());
    harness.submit(B);
    server.request(B).await;
    server.replies.send(Reply::Complete).unwrap();
    harness.view(|view| !view.current_a).await;
    harness.finish().await;
}

#[tokio::test]
async fn questions_are_answered_one_after_the_other() {
    let mut server = Server::start();
    let mut harness = Harness::start(&server.endpoint).await;
    harness.submit(A);
    server.request(A).await;
    server
        .replies
        .send(Reply::Call(
            "ask_user",
            json!({"questions": [
                {"question": "Which store?", "choices": ["(Recommended) SQLite", "Files"]},
                {"question": "Which systems?", "choices": ["Windows", "Linux"], "several": true},
                {"question": "What is it called?"},
            ]}),
        ))
        .unwrap();
    let first = harness
        .view(|view| view.asks.contains("Which store?"))
        .await;
    assert!(first.asks.starts_with("Question 1 of 3"));
    assert!(first.asks.contains("1. SQLite (recommended)"));
    assert_eq!(first.asks.matches("Which store?").count(), 1);
    harness.submit("2");
    harness
        .view(|view| view.asks.contains("Which systems?"))
        .await;
    harness.submit("1 2");
    harness.view(|view| view.asks.contains("called?")).await;
    harness.submit("/skip");
    server
        .request("> Which store?\nFiles\n\n> Which systems?\nWindows\nLinux\n\n> What is it called?\nYou decide.")
        .await;
    server.replies.send(Reply::Complete).unwrap();
    let after = harness
        .view(|view| !view.current_a && view.asks.is_empty())
        .await;
    assert!(after.said.contains("You decide."));
    let (_, tasks, _) = harness.finish().await;
    assert_eq!(tasks.len(), 2);
}
