// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent may do by itself: the mode, each tool, and what was allowed for good.

use argentum_view::{
    access::{Access, Area, Mode, TOOLS, Tool},
    approvals::{Allowed, Filter, Kind, Line, ago, groups},
    domain::{AppCommand, AuditId},
    say,
    settings::Place,
};
use time::OffsetDateTime;

use crate::{
    Layer, Phone,
    page::{Paper, Row, Tone},
};

impl Phone {
    pub(super) fn permissions(&self, paper: &mut Paper, layer: &Layer) {
        let now = self.known.mode().unwrap_or(Mode::Guided);
        paper.section("");
        self.mode_rows(paper, &Mode::SCALE, now);
        if now == Mode::Custom {
            paper
                .button(
                    "leave-custom",
                    Mode::Custom.label(),
                    tr!("Back to Guided"),
                    Tone::Plain,
                    |phone| phone.want_mode(Mode::Guided),
                )
                .note(Mode::Custom.line());
        } else {
            // What the chosen one means for each kind of work.
            paper.section(now.label());
            for area in Area::ALL {
                paper.fact(area.label(), now.access(area).label());
            }
        }
        paper.section("");
        if Mode::MORE.contains(&now) || paper.fold(layer, "modes", tr!("More modes"), "") {
            self.mode_rows(paper, &Mode::MORE, now);
        }
        paper.section("");
        let allowed = match self.standing().len() {
            0 => tr!("None").to_owned(),
            count => say::holds(Place::Approvals, count),
        };
        self.way(paper, Place::Approvals, allowed);
        let on = self.tools_here().filter(|tool| self.known.is_on(tool.id));
        let (on, all) = (on.count(), self.tools_here().count());
        self.way(paper, Place::Tools, tr!("{on} of {all} on", on, all));
    }

    /// The tools this phone has. One of a module is there while the module is on.
    fn tools_here(&self) -> impl Iterator<Item = &'static Tool> {
        TOOLS.iter().filter(|tool| {
            self.known.has_tool(tool.id) && (!tool.module || self.known.is_on(tool.id))
        })
    }

    pub(super) fn tools(&self, paper: &mut Paper) {
        let mode = self.known.mode().unwrap_or(Mode::Guided);
        let mut names = Vec::new();
        for tool in self.tools_here() {
            if !names.contains(&tool.group) {
                names.push(tool.group);
            }
        }
        for group in names {
            paper.section(group.now());
            for tool in self.tools_here().filter(|tool| tool.group == group) {
                let on = self.known.is_on(tool.id);
                let access = mode.access(tool.area);
                let says = on && mode != Mode::Custom && access != Access::Off;
                paper
                    .switch(tool.id, tool.label.now(), on, move |phone, on| {
                        phone.want_tool(tool, on);
                    })
                    .note(if says { access.label() } else { "" });
            }
        }
    }

    fn want_tool(&mut self, tool: &'static Tool, on: bool) {
        let mode = self.known.mode().unwrap_or(Mode::Guided);
        // With this one on, nothing would ask any more.
        if on && mode.frees(tool) {
            self.ask(
                tr!("Turn on {label}?", label = tool.label.now()),
                tr!(
                    "Every tool that is on then runs without asking. Files stay in the \
                   project."
                ),
                tr!("Turn on"),
                move |phone| phone.switch_tool(tool.id, true),
            );
        } else {
            self.switch_tool(tool.id, on);
        }
    }

    fn switch_tool(&mut self, id: &str, enabled: bool) {
        self.command(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: id.to_owned(),
            enabled,
        });
    }

    // What was allowed for good

    fn standing(&self) -> Vec<Allowed> {
        self.known
            .allowed(self.desk.open(), OffsetDateTime::now_utc())
    }

    pub(super) fn revoke(&mut self, ids: &[AuditId], text: String) {
        let orders = self.known.revoke(ids);
        self.pass_all(orders);
        self.say(text);
    }

    fn revoke_all(&mut self, ids: &[AuditId]) {
        let text = count!(ids.len(), "{n} asks again", "{n} ask again");
        self.revoke(ids, text);
    }

    pub(super) fn approvals(&self, paper: &mut Paper, layer: &Layer) {
        let all = self.standing();
        if all.is_empty() {
            paper.words(tr!("Everything asks first"));
            return;
        }
        paper.finds(tr!("Search"));
        let filter = Filter::ALL
            .into_iter()
            .find(|filter| layer.is_open(filter.label()))
            .unwrap_or_default();
        let row = Row::Choice {
            chosen: Filter::ALL.iter().position(|one| *one == filter),
            options: Filter::ALL.map(|one| one.label().to_owned()).to_vec(),
        };
        paper.acts("filter", "", row, |phone, input| {
            let ix = usize::try_from(input.number()).unwrap_or(0);
            if let Some(layer) = phone.top() {
                let labels = Filter::ALL.map(Filter::label);
                layer
                    .unfolded
                    .retain(|name| !labels.contains(&name.as_str()));
                if let Some(label) = labels.get(ix) {
                    layer.unfolded.push((*label).to_owned());
                }
            }
        });
        let found = groups(&all, filter, &layer.find);
        let narrowed = filter != Filter::All || !layer.wanted().is_empty();
        if found.is_empty() {
            paper.section("").words(tr!("Nothing found"));
        }
        let shown: Vec<AuditId> = found.iter().flat_map(|group| group.ids()).collect();
        for group in &found {
            let name = format!("place:{}", group.label);
            let open = narrowed || group.open != layer.is_open(&name);
            let (ids, folded) = (group.ids(), name.clone());
            paper.section("");
            paper
                .open(
                    name,
                    &group.label,
                    say::holds(Place::Approvals, ids.len()),
                    move |phone| {
                        phone.unfold(&folded);
                    },
                )
                .folds(open)
                .press(
                    format!("all:{}", group.label),
                    tr!("Revoke all"),
                    Tone::Quiet,
                    move |phone| phone.revoke_all(&ids),
                );
            if !open {
                continue;
            }
            for line in &group.lines {
                match line {
                    Line::One(one) => self.allowed(paper, one),
                    Line::Program { name, all } => {
                        let mark = format!("program:{}:{name}", group.label);
                        let open = narrowed || layer.is_open(&mark);
                        let days = all.iter().map(|one| one.days).min().unwrap_or(0);
                        let (ids, folded) = (line.ids(), mark.clone());
                        paper
                            .open(
                                &mark,
                                name,
                                say::holds(Place::Approvals, all.len()),
                                move |phone| {
                                    phone.unfold(&folded);
                                },
                            )
                            .folds(open)
                            .note(ago(days))
                            .icon("terminal")
                            .press(
                                format!("no:{mark}"),
                                tr!("Revoke all of {name}", name),
                                Tone::Quiet,
                                move |phone| phone.revoke_all(&ids),
                            )
                            .with_icon("x");
                        if open {
                            for one in all {
                                self.allowed(paper, one);
                            }
                        }
                    }
                }
            }
        }
        if narrowed && shown.len() > 1 {
            let label = tr!("Revoke these {shown}", shown = shown.len());
            paper.foot("these", label, Tone::Removes, move |phone| {
                phone.revoke_all(&shown);
            });
        }
    }

    fn allowed(&self, paper: &mut Paper, one: &Allowed) {
        let used = match one.uses {
            0 => tr!("Not used yet").to_owned(),
            uses => count!(
                uses,
                "{when}, once",
                "{when}, {n} times",
                when = ago(one.days)
            ),
        };
        let (id, what) = (one.id, one.what.clone());
        paper
            .exact(&one.what)
            .note(used)
            .icon(match one.kind {
                Kind::Command => "terminal",
                Kind::Website => "globe",
                Kind::Files => "folder",
                Kind::Other => "sliders-horizontal",
            })
            .press(
                format!("revoke:{id}"),
                tr!("Revoke {what}", what),
                Tone::Quiet,
                move |phone| phone.revoke(&[id], tr!("{name} asks again", name = what)),
            )
            .with_icon("x");
    }
}
