// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! General and what is in it, and other devices.

use argentum_view::{
    domain::AppCommand,
    forms::Form,
    jobs::{Job, Pairing, Update},
    say,
    settings::{By, Place},
};
use serde_json::json;

use crate::{
    Phone, called, is_own,
    page::{Paper, Row, Tone},
};

const HOME: &str = "https://github.com/AG064/argentum";
const VERSION: &str = concat!("Argentum ", env!("CARGO_PKG_VERSION"));

impl Phone {
    pub(super) fn general(&self, paper: &mut Paper) {
        paper.section("");
        self.version_row(paper);
        paper.section("");
        self.setting_by(paper, "look.language");
        paper.section("");
        self.way(paper, Place::Projects, self.project_name());
        paper.open("set-up", tr!("Set up again"), "", Self::set_up_again);
        paper.section("");
        let changes = self.book.changes().len();
        self.way(paper, Place::Changes, say::holds(Place::Changes, changes));
        self.way(paper, Place::Diagnostics, "");
        paper.section("");
        self.link(
            paper,
            tr!("Help"),
            "https://github.com/AG064/argentum#readme",
        );
        paper
            .open("report", tr!("Report a problem"), "", |phone| {
                phone.report_issue();
            })
            .at_once()
            .icon("external-link");
        self.way(paper, Place::About, "");
    }

    fn link(&self, paper: &mut Paper, label: &str, address: &'static str) {
        paper
            .open(format!("link:{label}"), label, "", move |phone| {
                phone.open_address(address);
            })
            .at_once()
            .icon("external-link");
    }

    fn version_row(&self, paper: &mut Paper) {
        let check = |phone: &mut Self| phone.job(Job::CheckUpdate);
        let says = |paper: &mut Paper, value: String| {
            paper.fact(VERSION, value);
        };
        match &self.known.update {
            Update::Unknown => {
                paper.button(
                    "check",
                    VERSION,
                    tr!("Check for updates"),
                    Tone::Plain,
                    check,
                );
            }
            Update::Checking => says(paper, tr!("Checking").to_owned()),
            Update::Current => says(paper, tr!("Up to date").to_owned()),
            Update::Found {
                version,
                page,
                by_hand,
            } => {
                let note = match by_hand {
                    Some(why) => tr!("Version {version} is there. {why}", version, why),
                    None => tr!("Version {version} is there", version),
                };
                let (notes, page, by_hand) = (page.clone(), page.clone(), by_hand.is_some());
                let label = if by_hand {
                    tr!("Open the page")
                } else {
                    tr!("Download")
                };
                let row = paper
                    .button(
                        "new",
                        VERSION,
                        tr!("What is new"),
                        Tone::Quiet,
                        move |phone| {
                            phone.open_address(&notes);
                        },
                    )
                    .note(note);
                row.press("get", label, Tone::Main, move |phone| {
                    if by_hand {
                        phone.open_address(&page);
                    } else {
                        phone.job(Job::GetUpdate);
                    }
                });
            }
            Update::Loading(percent) => {
                says(paper, tr!("Downloading, {percent}%", percent));
            }
            Update::Ready(version) => {
                paper
                    .button(
                        "install",
                        VERSION,
                        tr!("Restart and update"),
                        Tone::Main,
                        |phone| phone.job(Job::InstallUpdate),
                    )
                    .note(tr!("Version {version} is ready", version));
            }
            Update::Installed => says(paper, tr!("Restarting").to_owned()),
            Update::Failed(why) => {
                paper
                    .button("check", VERSION, tr!("Try again"), Tone::Plain, check)
                    .note(why.clone());
            }
        }
    }

    pub(super) fn projects(&self, paper: &mut Paper) {
        for project in &self.known.projects {
            let folder = project.workspace_root.clone();
            let name = called(&project.name, folder.as_ref()).to_owned();
            // Where the app keeps its own things says nothing to anyone.
            let note = if is_own(folder.as_ref()) { "" } else { &folder };
            if project.current {
                paper
                    .open(format!("open:{folder}"), &name, "", |phone| {
                        phone.close_all();
                    })
                    .note(note)
                    .icon("folder")
                    .chosen(true);
                continue;
            }
            let (open, gone) = (folder.clone(), folder.clone());
            paper
                .open(format!("open:{folder}"), &name, "", move |phone| {
                    phone.open_project(open.clone().into());
                })
                .note(note)
                .icon("folder")
                .press(
                    format!("forget:{gone}"),
                    tr!("Remove {called} from the list", called = name),
                    Tone::Quiet,
                    move |phone| {
                        let listed = |listed| AppCommand::SetProjectListed {
                            workspace_root: gone.clone(),
                            listed,
                        };
                        let text = tr!("{name} removed from the list", name);
                        phone.take_away(text, listed(false), listed(true));
                    },
                )
                .with_icon("x");
        }
        paper
            .section("")
            .open("folder", tr!("Open a folder"), "", |phone| {
                phone.want(&json!({ "kind": "folder" }));
            })
            .at_once()
            .icon("plus");
    }

    pub(super) fn undone(&self, paper: &mut Paper) {
        if self.book.changes().is_empty() {
            paper.words(tr!("No changes"));
        }
        for (ix, change) in self.book.changes().iter().enumerate().rev() {
            let who = match change.by {
                By::Owner => tr!("You"),
                By::Agent => tr!("Argentum"),
                By::Elsewhere => tr!("Another window"),
            };
            let row = Row::Fact {
                value: who.to_owned(),
            };
            paper
                .row(format!("change:{ix}"), change.what(), row)
                .note(format!("{} \u{2192} {}", change.from(), change.to()))
                .press(
                    format!("undo:{ix}"),
                    tr!("Undo"),
                    Tone::Plain,
                    move |phone| {
                        if phone.book.undo(ix).is_err() {
                            phone.say(tr!("Text would be hard to read"));
                        }
                        phone.store();
                    },
                );
        }
    }

    fn facts(&self) -> Vec<(String, String)> {
        let version = (tr!("Version").to_owned(), VERSION.to_owned());
        std::iter::once(version)
            .chain(self.known.facts.iter().cloned())
            .collect()
    }

    pub(super) fn diagnostics(&self, paper: &mut Paper) {
        for (label, value) in self.facts() {
            paper.fact(label, value);
        }
        paper
            .section("")
            .open("copy", tr!("Copy"), "", |phone| {
                let lines = phone.facts().into_iter();
                let lines = lines.map(|(label, value)| format!("{label}: {value}"));
                let text = lines.collect::<Vec<_>>().join("\n");
                phone.copy(&text);
            })
            .at_once()
            .icon("copy");
    }

    pub(super) fn about(&self, paper: &mut Paper) {
        let row = Row::Figure {
            value: VERSION.to_owned(),
        };
        paper
            .row("version", "\u{a9} 2026 AG064, AGPL-3.0", row)
            .icon("logo");
        paper.section("");
        self.link(paper, tr!("Source code"), HOME);
        self.link(
            paper,
            tr!("License"),
            "https://github.com/AG064/argentum/blob/main/LICENSE",
        );
        self.link(
            paper,
            tr!("Third-party notices"),
            "https://github.com/AG064/argentum/blob/main/THIRD_PARTY_NOTICES.md",
        );
    }

    // Other devices

    pub(super) fn devices(&self, paper: &mut Paper) {
        for device in self.known.paired() {
            let id = device.id.clone();
            paper
                .button(
                    format!("forget:{id}"),
                    &device.name,
                    tr!("Forget"),
                    Tone::Plain,
                    move |phone| phone.job(Job::ForgetDevice { id: id.clone() }),
                )
                .icon("phone");
        }
        paper.section("");
        match &self.known.pairing {
            Pairing::Waiting(address) => {
                paper.words(tr!("On the other device, open Devices and enter"));
                paper
                    .exact(address.clone())
                    .press("leave", tr!("Cancel"), Tone::Plain, |phone| {
                        phone.stop_waiting();
                    });
            }
            Pairing::Connecting => {
                paper.waits();
                paper.button(
                    "leave",
                    tr!("Connecting"),
                    tr!("Cancel"),
                    Tone::Plain,
                    |phone| {
                        phone.stop_waiting();
                    },
                );
            }
            // The question itself stands over the page.
            Pairing::Compare { .. } => {}
            Pairing::Idle | Pairing::Failed(_) => {
                if let Pairing::Failed(why) = &self.known.pairing {
                    paper.trouble(why.clone());
                }
                paper
                    .open("pair", tr!("Pair a device"), "", |phone| {
                        phone.job(Job::WaitForDevice);
                    })
                    .at_once()
                    .icon("plus");
                paper
                    .open(
                        "enter",
                        tr!("Enter another device's address"),
                        "",
                        |phone| {
                            phone.open_form(Form::Pair);
                        },
                    )
                    .at_once()
                    .icon("pencil");
            }
        }
        self.group(paper, Place::Devices, "");
        if let Some(address) = self.known.open_at() {
            paper.fact(tr!("Address"), address);
        }
    }

    /// Asks whether both devices show the same number. Only then they trust each other.
    pub(crate) fn compare_devices(&mut self) {
        let Pairing::Compare { number, other } = &self.known.pairing else {
            return;
        };
        let device = other.clone();
        let mut number = number.clone();
        if number.len() == 6 {
            number.insert(3, ' ');
        }
        self.ask(
            tr!("Does the other device show {number}?", number),
            tr!(
                "A paired device can read and steer your chats. Only go on when both \
               numbers are the same."
            ),
            tr!("They are the same"),
            move |phone| {
                phone.job(Job::KeepDevice {
                    name: device.clone(),
                });
            },
        );
        self.leave_with(Self::stop_waiting);
    }
}
