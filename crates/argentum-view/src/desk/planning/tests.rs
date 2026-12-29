// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{session_work::ChatPlan, TaskLifecycle};

use super::super::{tests::Stage, News, Order, Problem};
use super::*;

impl Stage {
    /// The stored messages of the first chat, and how it plans.
    fn plan_stored(&mut self, runs: &[(RunId, &str)], plan: Option<ChatPlan>) {
        self.stored(runs, |chat| chat.plan = plan);
    }

    fn switches(&mut self) -> Vec<bool> {
        let all = self.desk.out.drain(..).filter_map(|order| match order {
            Order::App(AppCommand::SetPlanFirst { on, .. }) => Some(on),
            _ => None,
        });
        all.collect()
    }

    fn sent(&self) -> (&str, bool) {
        let sent = self.desk.out.iter().rev().find_map(|order| match order {
            Order::Send { prompt, plan, .. } => Some((prompt.as_str(), *plan)),
            _ => None,
        });
        sent.expect("something was sent")
    }
}

fn ready(run: RunId) -> Option<ChatPlan> {
    Some(ChatPlan { ready: Some(run) })
}

#[test]
fn a_plan_is_made_and_then_carried_out() {
    let mut stage = Stage::new();
    stage.desk.plan_first(true);
    assert_eq!(stage.switches(), [true]);
    stage.plan_stored(&[], Some(ChatPlan::default()));
    assert!(stage.desk.plans_first() && !stage.desk.has_plan());

    let run = stage.send("Change the notes");
    assert_eq!(stage.sent(), ("Change the notes", true));
    stage.state(run, TaskLifecycle::Complete);
    stage.plan_stored(&[(run, "Change the notes")], ready(run));
    assert!(stage.desk.has_plan());

    // Another message asks for another plan. The one before it is not offered meanwhile.
    let other = stage.send("Shorter");
    assert!(!stage.desk.has_plan());
    stage.state(other, TaskLifecycle::Complete);
    stage.plan_stored(
        &[(run, "Change the notes"), (other, "Shorter")],
        ready(other),
    );
    assert!(stage.desk.has_plan());

    stage.desk.out.clear();
    stage.desk.start_work(stage.now);
    assert_eq!(stage.sent(), (CARRY_OUT_PLAN, false));
    assert_eq!(stage.switches(), [false]);
    assert!(!stage.desk.plans_first() && !stage.desk.has_plan());
    // There is nothing to start twice.
    stage.desk.start_work(stage.now);
    assert!(stage.desk.out.is_empty());
}

#[test]
fn a_new_chat_plans_from_its_first_message() {
    let mut stage = Stage::new();
    stage.desk.go_home();
    stage.desk.plan_first(true);
    // There is no chat yet that could know of it.
    assert!(stage.switches().is_empty());
    let run = stage.send("Change the notes");
    assert_eq!(stage.sent(), ("Change the notes", true));
    // It is turned off while the chat is made.
    stage.desk.plan_first(false);
    let chat = stage.chat();
    stage.desk.news(News::Sending { run, chat }, stage.now);
    assert_eq!(stage.switches(), [false]);

    // Another chat has its own.
    stage.desk.plan_first(true);
    stage.desk.go_home();
    assert!(!stage.desk.plans_first());
}

#[test]
fn an_older_report_does_not_turn_the_switch_back() {
    let mut stage = Stage::new();
    stage.desk.plan_first(true);
    stage.plan_stored(&[], None);
    assert!(stage.desk.plans_first());
    stage.plan_stored(&[], Some(ChatPlan::default()));
    // Now another window turns it off.
    stage.plan_stored(&[], None);
    assert!(!stage.desk.plans_first());

    // It could not be turned on, so the chat is asked again.
    stage.desk.plan_first(true);
    let order = Box::new(AppCommand::SetPlanFirst {
        session_id: stage.chat(),
        on: true,
    });
    let error = "database is locked".to_owned();
    stage.desk.news(News::Failed { order, error }, stage.now);
    assert!(matches!(stage.desk.notice(), Some(Problem { .. })));
    stage.plan_stored(&[], None);
    assert!(!stage.desk.plans_first());
}

#[test]
fn a_plan_that_was_taken_back_or_is_written_anew_is_not_offered() {
    let mut stage = Stage::new();
    let (first, second) = (RunId::new_v4(), RunId::new_v4());
    let both = [(first, "One"), (second, "Two")];
    stage.plan_stored(&both, ready(second));
    assert!(stage.desk.has_plan());
    stage.desk.rewrite(1);
    assert!(!stage.desk.has_plan());
    stage.desk.stop_rewriting();
    assert!(stage.desk.has_plan());
    stage.plan_stored(&both[..1], ready(second));
    assert!(!stage.desk.has_plan());
}
