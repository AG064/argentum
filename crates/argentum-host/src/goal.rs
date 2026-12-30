// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Goals, as the runtime takes them: one step after the other, in the chat they are for.

use argentum_view::domain::goal_supervision::SupervisionRequest;
use argentum_view::{
    desk::ToGoal,
    goal::{Aim, MAX_TEXT},
};

use super::*;

/// What is written down when the person says that a goal is reached.
const REACHED: &str = "The owner confirmed in the window that the goal is reached.";

/// How long the checks may take once more after that.
const LAST_CHECK: u64 = 1_800;

impl Desk {
    pub(super) async fn goal(self: &Arc<Self>, order: ToGoal, runs: &mut JoinSet<()>) {
        match order {
            ToGoal::Set {
                by,
                chat,
                aim,
                anew,
            } => {
                let made = match chat {
                    Some(chat) => self.select(chat).await.map(|()| chat),
                    None => self.new_chat().await,
                };
                let (chat, error) = match made {
                    Ok(made) => (Some(made), self.write_down(&aim, anew).await.err()),
                    Err(error) => (chat, Some(error)),
                };
                self.say(News::GoalSet { by, chat, error });
            }
            ToGoal::Tell { chat, what } => match self.select(chat).await {
                Ok(()) => self.app(what).await,
                Err(error) => self.say(News::Failed {
                    order: Box::new(what),
                    error,
                }),
            },
            ToGoal::Work {
                chat,
                goal,
                runs: rounds,
                seconds,
            } => {
                let started = self.select(chat).await;
                self.go_after(chat, goal, (rounds, seconds), started, true, runs)
                    .await;
            }
            ToGoal::Reached { chat, goal } => {
                let said = match self.select(chat).await {
                    Ok(()) => {
                        let said = self.local.attest_goal_acceptance(goal, REACHED);
                        said.map(drop).map_err(|error| error.to_string())
                    }
                    Err(error) => Err(error),
                };
                // The checks passed already, so this only writes down that it is done.
                self.go_after(chat, goal, (1, LAST_CHECK), said, false, runs)
                    .await;
            }
        }
    }

    /// The runtime changes the goal of the chat it has selected.
    async fn select(&self, chat: SessionId) -> Result<(), String> {
        let selected = self
            .local
            .workspace_snapshot()
            .map_err(|error| error.to_string())?
            .active_session_id;
        if selected == Some(chat) {
            return Ok(());
        }
        self.local
            .dispatch(AppCommand::SelectSession { session_id: chat })
            .await
            .map_err(|error| error.to_string())
    }

    /// `anew` counts from nothing, so a goal from before goes away first.
    async fn write_down(&self, aim: &Aim, anew: bool) -> Result<(), String> {
        let words = |error: HostError| error.to_string();
        // Before the goal the chat has goes away for one that is refused.
        if aim.text.trim().len() > MAX_TEXT {
            return Err("goal objective exceeds the byte limit".into());
        }
        let mut known = self.local.goal_accounting_snapshot().map_err(words)?;
        if anew && known.is_some() {
            let clear = self.local.dispatch(AppCommand::ClearGoal);
            clear.await.map_err(words)?;
            known = None;
        }
        let before = known.as_ref().map(Aim::of);
        let limits = aim.limits(known.as_ref().is_some_and(Aim::had_limits));
        // A goal whose limits were taken away takes no single one before all are set.
        if let (Some(goal), Some(limits)) = (&known, limits) {
            self.local
                .configure_goal_limits(goal.id, limits)
                .map_err(words)?;
        }
        let whole = aim.whole;
        let (tokens, tools, seconds) = match limits {
            Some(limits) => (Some(limits[0]), Some(limits[3]), Some(limits[4])),
            None => (whole.tokens, whole.tools, whole.seconds),
        };
        self.local
            .dispatch(AppCommand::SetGoal {
                objective: aim.text.trim().to_owned(),
                token_budget: tokens,
                tool_budget: tools.map(|tools| u32::try_from(tools).unwrap_or(u32::MAX)),
                time_budget_seconds: seconds,
            })
            .await
            .map_err(words)?;
        let goal = self
            .local
            .goal_accounting_snapshot()
            .map_err(words)?
            .ok_or("goal is not configured for the active session")?;
        if let Some(limits) = limits {
            if known.is_none() {
                self.local
                    .configure_goal_limits(goal.id, limits)
                    .map_err(words)?;
            }
            if aim.is_open() {
                self.local
                    .remove_goal_aggregate_limits(goal.id)
                    .map_err(words)?;
            }
        }
        // Another set of checks throws away what the old ones proved.
        let same = before.map_or(aim.checks.is_empty(), |before| {
            before.checks == aim.checks && before.confirm == aim.confirm
        });
        if !same {
            let confirm = aim.confirm && aim.is_checked();
            self.local
                .configure_goal_acceptance(goal.id, &aim.checks, confirm)
                .map_err(words)?;
        }
        Ok(())
    }

    /// Works on a goal beside the lane, as a run does. `staged` is work the model does,
    /// otherwise what is there only has to be looked at once more.
    async fn go_after(
        self: &Arc<Self>,
        chat: SessionId,
        goal: GoalId,
        (rounds, seconds): (u32, u64),
        ready: Result<(), String>,
        staged: bool,
        runs: &mut JoinSet<()>,
    ) {
        if let Err(error) = ready {
            return self.say(News::GoalRefused { chat, error });
        }
        let request = SupervisionRequest {
            goal_id: goal,
            iteration_limit: rounds,
            elapsed_seconds: seconds,
            pause_on_session_switch: false,
        };
        let local = self.local.clone();
        let mut work = Box::pin(async move {
            if staged {
                local.deliver_goal(request).await
            } else {
                local.supervise_goal(request).await
            }
        });
        // The runtime takes it in its first step, for the chat that is selected now.
        let first = std::future::poll_fn(|cx| Poll::Ready(work.as_mut().poll(cx))).await;
        let desk = self.clone();
        let tell = move |ended: Result<_, HostError>| {
            if let Err(error) = ended {
                let error = error.to_string();
                desk.say(News::GoalRefused { chat, error });
            }
        };
        match first {
            Poll::Ready(ended) => tell(ended),
            Poll::Pending => {
                runs.spawn(async move { tell(work.await) });
            }
        }
    }
}
