// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Appearance: themes, a theme of one's own, and what is shown.

use std::collections::BTreeMap;

use argentum_view::{
    domain::{AppCommand, UI_COLOR_TOKENS, UiColor, UiPreferences},
    palette::{THREE, hex, of, readings, theme as made_of, token_label},
    say,
    settings::{By, Place, SETS, Value, themes},
};

use super::general::some_number;
use crate::{
    Layer, Phone,
    page::{Input, Paper, Row, Swatch, Tone},
};

/// What a theme looks like at a glance.
fn swatch(name: &str, look: &UiPreferences) -> Swatch {
    let colors = look.resolved_colors();
    let color = |token: &str| colors.get(token).map_or_else(String::new, |one| hex(*one));
    Swatch {
        name: name.to_owned(),
        colors: ["canvas", "surface-1", "surface-2", "text", "accent"].map(color),
    }
}

impl Phone {
    pub(super) fn appearance(&self, paper: &mut Paper) {
        paper.section(tr!("Theme"));
        self.theme_row(paper);
        self.way(paper, Place::YourTheme, "");
        self.group(paper, Place::Appearance, "Style");
        self.group(paper, Place::Appearance, "Text and space");
        self.group(paper, Place::Appearance, "Layout");
        let set = self.book.shown_set().map(|set| say::text(SETS[set].0));
        self.way(paper, Place::Shown, set.unwrap_or_default());
        let count = self.known.widgets.len();
        self.way(paper, Place::Widgets, some_number(count));
    }

    pub(crate) fn theme_row(&self, paper: &mut Paper) {
        let look = self.book.look();
        let own = !look.colors.is_empty();
        let mut all: Vec<Swatch> = themes()
            .map(|preset| {
                let theirs = UiPreferences {
                    preset: preset.id.to_owned(),
                    ..UiPreferences::default()
                };
                swatch(preset.label, &theirs)
            })
            .collect();
        let chosen = if own {
            all.push(swatch(tr!("Yours"), look));
            Some(all.len() - 1)
        } else {
            themes().position(|preset| preset.id == look.preset)
        };
        let row = Row::Themes { chosen, all };
        paper.acts("look.theme", tr!("Theme"), row, |phone, input| {
            let ix = usize::try_from(input.number()).unwrap_or(usize::MAX);
            match themes().nth(ix) {
                Some(theme) => phone.wear(theme.id),
                None => phone.go(Place::YourTheme),
            }
        });
    }

    pub(super) fn wear(&mut self, theme: &str) {
        // A theme that ships with the app can always be read.
        let _ = self.set("look.theme", Value::is(theme));
    }

    fn color(&self, token: &str) -> UiColor {
        let colors = self.book.look().resolved_colors();
        colors.get(token).copied().unwrap_or(of(0))
    }

    pub(super) fn your_theme(&self, paper: &mut Paper, layer: &Layer) {
        paper.section(tr!("Colors"));
        for (ix, (token, label, choices)) in THREE.iter().enumerate() {
            let row = Row::Color {
                color: hex(self.color(token)),
                choices: choices.iter().map(|choice| hex(of(*choice))).collect(),
            };
            let id = format!("three:{ix}");
            let field = id.clone();
            paper.acts(id, say::look(label), row, move |phone, input| {
                if let Some(color) = phone.typed_color(&field, input) {
                    let mut three = THREE.map(|(token, ..)| phone.color(token));
                    three[ix] = color;
                    let colors = made_of(three[0], three[1], three[2]);
                    phone.wear_colors(&field, colors);
                }
            });
        }
        if !self.book.look().colors.is_empty() {
            paper
                .open("plain", tr!("Reset colors"), "", |phone| {
                    let theme = phone.book.look().preset.clone();
                    phone.wear(&theme);
                })
                .icon("undo");
        }
        paper.section(tr!("Type and shape"));
        for id in ["look.text-size", "look.corners", "look.density"] {
            self.setting_by(paper, id);
        }
        paper.section(tr!("Contrast"));
        for one in readings(&self.book.look().resolved_colors()) {
            let number = say::decimal(one.contrast, 1);
            paper.fact(one.label, tr!("{number} to 1", number));
        }
        paper.section("");
        if !paper.fold(layer, "colors", tr!("Every color"), "") {
            return;
        }
        for token in UI_COLOR_TOKENS.iter().map(|token| token.id) {
            let row = Row::Color {
                color: hex(self.color(token)),
                choices: Vec::new(),
            };
            let id = format!("color:{token}");
            let field = id.clone();
            paper.acts(id, token_label(token), row, move |phone, input| {
                if let Some(color) = phone.typed_color(&field, input) {
                    // How much shines through belongs to the color, not to the choice.
                    let alpha = phone.color(token).a;
                    let color = hex(UiColor { a: alpha, ..color });
                    phone.wear_colors(&field, BTreeMap::from([(token.to_owned(), color)]));
                }
            });
        }
    }

    fn typed_color(&mut self, field: &str, input: &Input) -> Option<UiColor> {
        let text = input.text().trim().trim_start_matches('#');
        let color = UiColor::parse(&format!("#{text}"));
        if color.is_none() {
            self.refuse(field, tr!("Six digits, such as #D2202E"));
        }
        color
    }

    fn wear_colors(&mut self, field: &str, colors: BTreeMap<String, String>) {
        match self.book.set_colors(colors, By::Owner) {
            Ok(()) => self.changed(),
            Err(_) => self.refuse(field, tr!("Text would be hard to read")),
        }
    }

    // What is shown

    pub(crate) fn set_row(&self, paper: &mut Paper) {
        let row = Row::Choice {
            chosen: self.book.shown_set(),
            options: SETS.map(|(label, _)| say::text(label).to_owned()).to_vec(),
        };
        paper.acts("shown", tr!("Shown"), row, |phone, input| {
            let ix = usize::try_from(input.number()).unwrap_or(usize::MAX);
            let Some((_, has)) = SETS.get(ix) else { return };
            for part in phone.book.parts().collect::<Vec<_>>() {
                // A switch takes both.
                let _ = phone.set(part.id, Value::On(has(part)));
            }
        });
    }

    pub(super) fn shown_parts(&self, paper: &mut Paper) {
        self.set_row(paper);
        self.groups(paper, Place::Shown);
    }

    // Widgets

    pub(super) fn widget_list(&self, paper: &mut Paper) {
        paper
            .open("ask", tr!("Ask for a widget"), "", |phone| {
                phone.close_all();
                phone.put_words(tr!("Make a widget that shows "));
            })
            .icon("plus");
        for kept in &self.known.widgets {
            let (id, gone) = (kept.widget.id.clone(), kept.clone());
            let title = &kept.widget.title;
            let note = if kept.project.is_none() {
                tr!("Every project")
            } else {
                ""
            };
            paper
                .open(
                    format!("widget:{id}"),
                    title,
                    say::widget_place(kept.widget.place),
                    move |phone| phone.widget_menu(&id),
                )
                .note(note)
                .press(
                    format!("gone:{}", kept.widget.id),
                    tr!("Remove {title}", title),
                    Tone::Quiet,
                    move |phone| {
                        phone.take_away(
                            tr!("{name} removed", name = gone.widget.title),
                            AppCommand::RemoveWidget {
                                id: gone.widget.id.clone(),
                            },
                            AppCommand::SaveWidget {
                                kept: Box::new(gone.clone()),
                            },
                        );
                    },
                )
                .with_icon("trash");
        }
    }
}
