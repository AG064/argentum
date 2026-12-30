// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the model reads of a chat: leaving a message out, and one summary in place of
//! several messages.

use argentum_view::{
    desk::{sum_says, sum_title},
    domain::{
        RunId,
        summary_ask::{MAX_NOTE_BYTES, SummaryPart},
    },
};

use crate::{
    Phone,
    page::{Paper, Tone},
};

const NOTE: &str = "note";

impl Phone {
    /// What else can be done with a message.
    pub(crate) fn message_menu(&mut self, run: RunId) {
        self.show_sheet("message", move |phone, _| {
            let row = phone.row_of(run)?;
            let mut paper = Paper::new("message", tr!("Message"));
            for part in [SummaryPart::Before(run), SummaryPart::From(run)] {
                if phone.desk.can_sum(part) {
                    let id = match part {
                        SummaryPart::Before(_) => "sum-to",
                        _ => "sum-from",
                    };
                    paper
                        .open(id, sum_title(part), "", move |phone| phone.ask_to_sum(part))
                        .icon("fold-vertical");
                }
            }
            if phone.desk.can_leave_out(row) && !phone.desk.is_left_out(row) {
                paper
                    .open("leave-out", tr!("Hide from the model"), "", move |phone| {
                        phone.sheet = None;
                        if let Some(row) = phone.row_of(run) {
                            phone.desk.leave_out(row, true);
                        }
                    })
                    .at_once()
                    .icon("eye-off");
            }
            Some(paper)
        });
    }

    /// Asks what a summary of these messages should keep in detail.
    pub(crate) fn ask_to_sum(&mut self, part: SummaryPart) {
        if !self.desk.can_sum(part) {
            return;
        }
        self.show_sheet("sum", move |phone, layer| {
            let mut paper = Paper::new("sum", sum_title(part));
            paper.words(sum_says(phone.desk.sums(part)));
            paper
                .field(
                    NOTE,
                    tr!("Keep in detail"),
                    layer.typed.get(NOTE).map_or("", String::as_str),
                    tr!("Optional: names, numbers, open questions"),
                )
                .tall(4);
            paper.foot("sum-up", tr!("Summarize"), Tone::Main, move |phone| {
                let note = phone.typed(NOTE);
                if note.trim().len() > MAX_NOTE_BYTES {
                    return phone.refuse(NOTE, tr!("This is too long. Shorten it."));
                }
                phone.sheet = None;
                phone.desk.sum_up(part, &note);
            });
            Some(paper)
        });
    }
}
