// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What each chat is at, in a few words, for the list of chats.

use argentum_domain::{GoalLifecycle, SessionId};

use super::{Desk, State};
use crate::{
    goal,
    turn::{looked_line, Outcome, Step, Turn, With},
};

impl Desk {
    /// What a chat asks for, or what its run does now. Nothing while it is quiet.
    pub fn doing(&self, chat: SessionId, now: i64) -> Option<String> {
        if self.state(chat) == State::Quiet {
            return None;
        }
        if let Some(ask) = self.asks.iter().find(|ask| ask.chat == Some(chat)) {
            return Some(ask.title.clone());
        }
        if self.questions.contains_key(&chat) {
            return Some(tr!("Asks you something").to_owned());
        }
        let goal = self.goals.of.get(&chat);
        let work = self.goals.work.get(&chat);
        if self.goal_needs_you(chat) {
            return goal.map(|goal| goal::shown(goal, work, None).name().to_owned());
        }
        let lives = self.live.iter().filter(|(_, live)| live.chat == Some(chat));
        let (run, live) = lives.max_by_key(|(_, live)| live.began).unzip();
        // How far a goal is says more than its step, but only where there is an end.
        let limited = goal.filter(|goal| {
            goal.lifecycle == GoalLifecycle::Active
                && goal::Aim::of(goal).whole != goal::Whole::default()
        });
        if let Some(goal) = limited {
            let took = live.map_or(0, |live| now - live.began);
            let used = goal::used(goal, u64::try_from(took).unwrap_or(0));
            if let Some(used) = used {
                return Some(tr!("Goal, {used}", used));
            }
        }
        let turn = run.and_then(|run| self.turns.get(run));
        Some(match turn {
            Some(turn) => turn.at_work(),
            None => tr!("Working").to_owned(),
        })
    }
}

impl Turn {
    /// What the run does now, for whoever does not look at it.
    pub fn at_work(&self) -> String {
        let thinks = || tr!(in "now", "Thinking").to_owned();
        let Some((_, step)) = self.steps().last() else {
            return thinks();
        };
        match step {
            Step::Said {
                finished: false, ..
            } => tr!("Writing").to_owned(),
            Step::Looked(all) if all.iter().any(|one| one.outcome == Outcome::Running) => {
                looked_line(all)
            }
            Step::Ran {
                command,
                outcome: Outcome::Running,
                ..
            } => {
                let command = command.lines().next().unwrap_or_default().trim();
                tr!("Running {command}", command)
            }
            Step::Edited {
                path,
                outcome: Outcome::Running,
                ..
            } => {
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
                tr!("Editing {name}", name)
            }
            Step::Used {
                with,
                name,
                outcome: Outcome::Running,
                ..
            } => match with {
                With::Code => crate::say::of_step(name),
                With::Apps | With::Other => name.clone(),
            },
            Step::Helped(helper) if helper.is_live() => {
                tr!("Helper: {title}", title = helper.prompt)
            }
            _ => thinks(),
        }
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{Capability, TaskLifecycle};

    use super::super::tests::Stage;
    use crate::turn::{Call, Change, Key, Outcome, Turn};

    #[test]
    fn a_run_says_its_newest_step() {
        let mut turn = Turn::new("Make it fast");
        assert_eq!(turn.at_work(), "Thinking");
        let key = Key::new("a");
        let call = Call::Run("cargo test\n--all".into());
        turn.apply(Change::CallStarted(key.clone(), call));
        assert_eq!(turn.at_work(), "Running cargo test");
        turn.apply(Change::CallEnded {
            key,
            outcome: Outcome::Done,
            seconds: None,
        });
        assert_eq!(turn.at_work(), "Thinking");
    }

    #[test]
    fn a_chat_says_what_it_is_at() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        assert_eq!(stage.desk.doing(chat, 0), None);
        let run = stage.send("Make it fast");
        assert_eq!(stage.desk.doing(chat, 0).as_deref(), Some("Thinking"));
        stage.approval(run, "execute_shell", "cargo test", Capability::ExecuteShell);
        let asks = stage.desk.doing(chat, 0);
        assert_eq!(asks.as_deref(), Some("Run this command?"));
        stage.state(run, TaskLifecycle::Complete);
        assert_eq!(stage.desk.doing(chat, 0), None);
    }
}
