// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Learning from corrections: the owner's corrections as test cases, and the
//! versions of one workflow that were tested against them.
//!
//! The first workflow is finding the right check to run before a pull request. A
//! case holds copies of the project files that decide it, so it can be tried again
//! later and from another project. Everything here is local data. It changes only
//! instructions the owner approved, never a tool, a permission or a model.

use serde::{Deserialize, Serialize};

pub const MAX_CASES: usize = 40;
pub const MAX_REVISIONS: usize = 30;
pub const MAX_CORRECTION_CHARS: usize = 500;
pub const MAX_WORKFLOW_CHARS: usize = 2_000;
pub const MAX_EXPECTED: usize = 5;
pub const MAX_CASE_FILES: usize = 24;
pub const MAX_CASE_FILE_BYTES: usize = 8 * 1024;
pub const MAX_CASE_BYTES: usize = 48 * 1024;
/// Commands of an answer that count. A longer list would hit by luck.
pub const ANSWER_COMMANDS: usize = 5;
/// Model requests one case may take: opening files, then answering.
pub const REQUESTS_PER_CASE: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearningCase {
    /// Negative for the examples that come with Argentum.
    pub id: i64,
    pub correction: String,
    /// The project it came from.
    pub repository: String,
    /// Commands the answer must hold.
    pub expected: Vec<String>,
    pub files: Vec<CaseFile>,
    /// Unix seconds.
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearningCost {
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseResult {
    pub case_id: i64,
    pub correction: String,
    pub repository: String,
    /// The project was not used to write the revision.
    pub unseen: bool,
    pub before: bool,
    pub after: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    pub model: String,
    /// The version the revision was compared with. `None` is the built-in workflow.
    pub baseline: Option<i64>,
    pub results: Vec<CaseResult>,
    pub before_cost: LearningCost,
    pub after_cost: LearningCost,
    pub created_at: i64,
}

impl Comparison {
    pub fn improved(&self) -> usize {
        self.results.iter().filter(|r| r.after && !r.before).count()
    }

    pub fn regressed(&self) -> usize {
        self.results.iter().filter(|r| r.before && !r.after).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRevision {
    pub id: i64,
    pub text: String,
    /// The model wrote it, rather than the owner.
    pub drafted: bool,
    /// Projects whose corrections were used to write it.
    pub drafted_from: Vec<String>,
    pub created_at: i64,
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearningState {
    #[serde(default)]
    pub next_id: i64,
    #[serde(default)]
    pub cases: Vec<LearningCase>,
    #[serde(default)]
    pub revisions: Vec<WorkflowRevision>,
    /// The version in use. `None` is the built-in workflow.
    #[serde(default)]
    pub current: Option<i64>,
    /// Earlier versions in use, oldest first, for going back.
    #[serde(default)]
    pub history: Vec<Option<i64>>,
}

impl LearningState {
    fn take_id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn revision(&self, id: i64) -> Option<&WorkflowRevision> {
        self.revisions.iter().find(|revision| revision.id == id)
    }

    /// The approved instructions in use, or `None` for the built-in workflow.
    pub fn current_text(&self) -> Option<&str> {
        self.revision(self.current?)
            .map(|revision| revision.text.as_str())
    }

    pub fn add_case(&mut self, mut case: LearningCase) -> Result<i64, &'static str> {
        if self.cases.len() >= MAX_CASES {
            return Err("there are 40 corrections already; remove one first");
        }
        case.id = self.take_id();
        let id = case.id;
        self.cases.push(case);
        Ok(id)
    }

    pub fn remove_case(&mut self, id: i64) -> bool {
        let before = self.cases.len();
        self.cases.retain(|case| case.id != id);
        self.cases.len() != before
    }

    pub fn add_revision(
        &mut self,
        text: &str,
        drafted: bool,
        drafted_from: Vec<String>,
        now: i64,
    ) -> Result<i64, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Err("the instructions cannot be empty");
        }
        if text.chars().count() > MAX_WORKFLOW_CHARS {
            return Err("the instructions can be at most 2000 characters");
        }
        if text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err("the instructions cannot contain control characters");
        }
        if self.revisions.len() >= MAX_REVISIONS {
            // The oldest one that nothing needs any more makes room.
            let unused = self.revisions.iter().position(|revision| {
                self.current != Some(revision.id) && !self.history.contains(&Some(revision.id))
            });
            match unused {
                Some(index) => drop(self.revisions.remove(index)),
                None => return Err("there are 30 versions in use already"),
            }
        }
        let id = self.take_id();
        self.revisions.push(WorkflowRevision {
            id,
            text: text.into(),
            drafted,
            drafted_from,
            created_at: now,
            comparison: None,
        });
        Ok(id)
    }

    /// Puts a compared revision into use. A version that broke a case which
    /// passed before needs the owner to say so.
    pub fn approve(&mut self, id: i64, accept_regressions: bool) -> Result<(), &'static str> {
        let revision = self.revision(id).ok_or("that version is not there")?;
        if self.current == Some(id) {
            return Err("that version is in use already");
        }
        let comparison = revision
            .comparison
            .as_ref()
            .ok_or("compare this version first")?;
        if comparison.baseline != self.current {
            return Err("another version is in use since this comparison; compare again");
        }
        if comparison.regressed() > 0 && !accept_regressions {
            return Err("this version fails a case that passed before");
        }
        self.history.push(self.current);
        self.current = Some(id);
        Ok(())
    }

    /// Goes back to the version used before this one.
    pub fn roll_back(&mut self) -> Result<(), &'static str> {
        self.current = self
            .history
            .pop()
            .ok_or("there is no earlier version to go back to")?;
        Ok(())
    }
}

/// Whether an answer names every expected command among its first few lines.
pub fn answer_passes(expected: &[String], answer: &[String]) -> bool {
    let plain = |text: &str| {
        text.replace('`', "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let answer = answer
        .iter()
        .take(ANSWER_COMMANDS)
        .map(|line| plain(line))
        .collect::<Vec<_>>();
    !expected.is_empty()
        && expected.iter().all(|wanted| {
            let wanted = plain(wanted);
            answer.iter().any(|line| {
                line.match_indices(&wanted).any(|(at, _)| {
                    // `cargo test` must not pass for `cargo testing`.
                    let before = line[..at].chars().next_back();
                    let after = line[at + wanted.len()..].chars().next();
                    [before, after]
                        .into_iter()
                        .flatten()
                        .all(|c| c.is_whitespace() || ";&|()\"'".contains(c))
                })
            })
        })
}

/// Checks the commands the owner expects.
pub fn normalize_expected(expected: &[String]) -> Result<Vec<String>, &'static str> {
    let expected = expected
        .iter()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    if expected.is_empty() {
        return Err("name the command that is right");
    }
    if expected.len() > MAX_EXPECTED {
        return Err("name at most five commands");
    }
    if expected
        .iter()
        .any(|line| line.chars().count() > 200 || line.chars().any(char::is_control))
    {
        return Err("a command can be at most 200 characters");
    }
    Ok(expected)
}

/// Small projects that no revision was written from, so every comparison also tries
/// a version on something new.
pub fn example_cases() -> Vec<LearningCase> {
    let case = |id, repository: &str, expected: &str, files: &[(&str, &str)]| LearningCase {
        id,
        correction: "Check the CI configuration before guessing which tests to run".into(),
        repository: repository.into(),
        expected: vec![expected.into()],
        files: files
            .iter()
            .map(|(path, text)| CaseFile {
                path: (*path).into(),
                text: (*text).into(),
            })
            .collect(),
        created_at: 0,
    };
    vec![
        case(
            -1,
            "example-rust",
            "cargo test --workspace --locked",
            &[
                ("README.md", "# Example\n\nBuild with `cargo build`. Run `cargo test` while you work.\n"),
                ("Cargo.toml", "[workspace]\nmembers = [\"core\", \"cli\"]\n"),
                (".github/workflows/ci.yml", "on: pull_request\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v5\n      - run: cargo test --workspace --locked\n"),
            ],
        ),
        case(
            -2,
            "example-node",
            "pnpm run verify",
            &[
                ("README.md", "# Shop\n\nInstall with pnpm. `pnpm test` runs the unit tests.\n"),
                ("package.json", "{\n  \"scripts\": {\n    \"test\": \"vitest\",\n    \"lint\": \"eslint .\",\n    \"verify\": \"pnpm lint && pnpm test && tsc --noEmit\"\n  }\n}\n"),
                (".gitlab-ci.yml", "check:\n  rules:\n    - if: $CI_PIPELINE_SOURCE == 'merge_request_event'\n  script:\n    - pnpm install --frozen-lockfile\n    - pnpm run verify\n"),
            ],
        ),
        case(
            -3,
            "example-python",
            "tox -e py312",
            &[
                ("README.md", "# Service\n\nTests use pytest.\n"),
                ("pyproject.toml", "[project]\nname = \"service\"\n\n[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n"),
                (".circleci/config.yml", "version: 2.1\njobs:\n  test:\n    docker:\n      - image: cimg/python:3.12\n    steps:\n      - checkout\n      - run: tox -e py312\n"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    fn compared(state: &mut LearningState, id: i64, results: &[(bool, bool)]) {
        let baseline = state.current;
        let revision = state
            .revisions
            .iter_mut()
            .find(|revision| revision.id == id)
            .unwrap();
        revision.comparison = Some(Comparison {
            model: "m".into(),
            baseline,
            results: results
                .iter()
                .map(|(before, after)| CaseResult {
                    case_id: 1,
                    correction: String::new(),
                    repository: String::new(),
                    unseen: true,
                    before: *before,
                    after: *after,
                })
                .collect(),
            before_cost: LearningCost::default(),
            after_cost: LearningCost::default(),
            created_at: 0,
        });
    }

    #[test]
    fn an_answer_passes_only_with_the_whole_command_near_the_top() {
        let expected = lines(&["cargo test --locked"]);
        assert!(answer_passes(
            &expected,
            &lines(&["`cargo  test --locked`"])
        ));
        assert!(answer_passes(
            &expected,
            &lines(&["cargo fmt && cargo test --locked"])
        ));
        assert!(!answer_passes(&expected, &lines(&["cargo test"])));
        assert!(!answer_passes(&expected, &lines(&["cargo test --lockedx"])));
        let mut late = lines(&["a", "b", "c", "d", "e"]);
        late.push("cargo test --locked".into());
        assert!(!answer_passes(&expected, &late));
        assert!(!answer_passes(&[], &expected));
    }

    #[test]
    fn a_version_is_used_only_after_a_current_comparison_and_can_be_rolled_back() {
        let mut state = LearningState::default();
        let first = state
            .add_revision(" Look at CI ", false, vec![], 0)
            .unwrap();
        assert!(state.approve(first, true).is_err(), "not compared");
        compared(&mut state, first, &[(false, true), (true, true)]);
        state.approve(first, false).unwrap();
        assert_eq!(state.current_text(), Some("Look at CI"));

        let second = state.add_revision("Guess", true, vec![], 0).unwrap();
        compared(&mut state, second, &[(true, false)]);
        assert!(state.approve(second, false).is_err(), "it regressed");
        state.approve(second, true).unwrap();
        assert!(state.approve(first, true).is_err(), "compared with another");

        state.roll_back().unwrap();
        assert_eq!(state.current, Some(first));
        state.roll_back().unwrap();
        assert_eq!(state.current_text(), None);
        assert!(state.roll_back().is_err());
    }

    #[test]
    fn versions_in_use_are_never_dropped_to_make_room() {
        let mut state = LearningState::default();
        let first = state.add_revision("one", false, vec![], 0).unwrap();
        compared(&mut state, first, &[]);
        state.approve(first, false).unwrap();
        for _ in 0..MAX_REVISIONS + 5 {
            state.add_revision("next", false, vec![], 0).unwrap();
        }
        assert_eq!(state.revisions.len(), MAX_REVISIONS);
        assert_eq!(state.current_text(), Some("one"));
    }

    #[test]
    fn the_examples_hold_their_answer_only_in_the_ci_file() {
        for case in example_cases() {
            assert!(case.id < 0);
            let holders = case
                .files
                .iter()
                .filter(|file| file.text.contains(&case.expected[0]))
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>();
            assert_eq!(holders.len(), 1, "{}", case.repository);
            assert!(holders[0].starts_with('.'));
        }
    }
}
