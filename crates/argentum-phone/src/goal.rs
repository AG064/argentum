// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Writing a goal: what should be true, what shows that it is, and what it may take.

use argentum_view::{
    domain::{AppCommand, VerificationRunnerId},
    goal::{AMOUNTS, Aim, MAX_CHECKS},
    settings::Place,
};

use crate::{
    Layer, Phone,
    page::{Paper, Tone},
};

const TEXT: &str = "goal";
const CONFIRM: &str = "confirm";
const LIMITS: &str = "limits";

fn check(runner: &VerificationRunnerId) -> String {
    format!("check:{}", runner.id())
}

fn amount(ix: usize) -> String {
    format!("amount:{ix}")
}

impl Phone {
    pub(crate) fn write_goal(&mut self) {
        if !self.takes_goal() {
            return;
        }
        let aim = self.desk.goal().map(Aim::of).unwrap_or_default();
        let mut layer = Layer::new("goal", Self::goal_page);
        layer.typed.insert(TEXT.to_owned(), aim.text.clone());
        for (ix, one) in AMOUNTS.iter().enumerate() {
            if let Some(value) = aim.amount(ix) {
                layer.typed.insert(amount(ix), one.show(value));
            }
        }
        layer.unfolded = aim.checks.iter().map(check).collect();
        layer
            .unfolded
            .extend(aim.confirm.then(|| CONFIRM.to_owned()));
        let limits = aim.is_detailed().then(|| LIMITS.to_owned());
        layer.unfolded.extend(limits);
        self.show_page(layer);
        self.command(AppCommand::InspectVerificationRunners);
        self.command(AppCommand::ListStandingApprovals);
    }

    /// The checks that were chosen and can be used.
    fn goal_checks(&self, layer: &Layer) -> Vec<VerificationRunnerId> {
        let proofs = self.known.proofs().into_iter();
        proofs
            .filter(|proof| !proof.waits && layer.is_open(&check(&proof.runner)))
            .map(|proof| proof.runner)
            .collect()
    }

    fn goal_page(&self, layer: &Layer) -> Option<Paper> {
        let mut paper = Paper::new("goal", tr!("Goal"));
        paper
            .section("")
            .field(
                TEXT,
                "",
                layer.typed.get(TEXT).map_or("", String::as_str),
                tr!("What should be true at the end?"),
            )
            .tall(6);
        let chosen = self.goal_checks(layer);
        paper.section(tr!("Done when"));
        paper
            .open("agent", tr!("The agent says so"), "", |phone| {
                if let Some(page) = phone.top() {
                    page.unfolded.retain(|name| !name.starts_with("check:"));
                }
            })
            .chosen(chosen.is_empty());
        let proofs = self.known.proofs();
        let full = chosen.len() >= MAX_CHECKS;
        for proof in proofs.iter().filter(|proof| !proof.waits) {
            let id = check(&proof.runner);
            let on = chosen.contains(&proof.runner);
            let group = id.clone();
            paper
                .open(id, &proof.name, "", move |phone| {
                    if on || !full {
                        phone.unfold(&group);
                    }
                })
                .chosen(on);
        }
        if proofs.iter().any(|proof| proof.waits) {
            paper.open("review", tr!("Review checks"), "", |phone| {
                phone.go(Place::Checks);
            });
        }
        if !chosen.is_empty() {
            let confirms = layer.is_open(CONFIRM);
            let label = tr!("I confirm it myself");
            paper.switch(CONFIRM, label, confirms, |phone, _| phone.unfold(CONFIRM));
        }
        paper.section("");
        amounts(&mut paper, layer, 0..2);
        if paper.fold(layer, LIMITS, tr!("More limits"), "") {
            amounts(&mut paper, layer, 2..5);
            paper.section(tr!("Each run"));
            amounts(&mut paper, layer, 5..AMOUNTS.len());
        }
        paper.foot("start", tr!("Start"), Tone::Main, Self::set_goal);
        Some(paper)
    }

    fn set_goal(&mut self) {
        let Some(layer) = self
            .pages
            .last()
            .filter(|page| page.name == "goal")
            .cloned()
        else {
            return;
        };
        let text = layer.typed(TEXT).to_owned();
        if text.is_empty() {
            return self.refuse(TEXT, tr!("Type something first"));
        }
        let checks = self.goal_checks(&layer);
        let mut aim = Aim {
            text,
            confirm: layer.is_open(CONFIRM) && !checks.is_empty(),
            checks,
            ..Aim::default()
        };
        for (ix, one) in AMOUNTS.iter().enumerate() {
            match one.read(layer.typed(&amount(ix))) {
                Ok(value) => aim.limit(ix, value),
                Err(why) => {
                    if ix > 1 && !layer.is_open(LIMITS) {
                        self.unfold(LIMITS);
                    }
                    return self.refuse(&amount(ix), why);
                }
            }
        }
        if self.desk.set_goal(aim) {
            self.close_all();
        }
    }
}

fn amounts(paper: &mut Paper, layer: &Layer, which: std::ops::Range<usize>) {
    for ix in which {
        let id = amount(ix);
        let text = layer.typed.get(&id).cloned().unwrap_or_default();
        paper
            .field(id, AMOUNTS[ix].name.now(), text, tr!("No limit"))
            .digits();
    }
}
