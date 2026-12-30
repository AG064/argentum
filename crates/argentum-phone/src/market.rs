// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Marketplace: what there is, what is here, one item, and what is read before it is
//! turned on.

use argentum_view::{
    desk::Order,
    domain::{UiPreferences, added::AddedTool},
    jobs::Job,
    market::{
        Act, Area, By, CHECKED, CONTROL, ENGINE, Entry, Fix, Item, Kind, Need, PROGRAMS, Refused,
        Review, Shelf, Stand, Text, Variant, brief, size,
    },
    say::{self, inside, listed},
    settings::{Place, Value},
};
use serde_json::json;

use crate::{
    Layer, Phone, look,
    page::{Input, Inputs, Last, Paper, Row, Swatch, Tone},
};

/// Where the Marketplace opens.
#[derive(Clone, Debug)]
pub(crate) enum At {
    Kind(Kind),
    Item(Text),
    Search(String),
}

const INSTALLED: &str = "installed";
/// What is asked before a yes is read again when something else changed meanwhile.
const CHANGED: &str = "This changed. Close it and look again";

fn turn(name: &str, on: bool) -> String {
    if on {
        tr!("Turn {name} off", name)
    } else {
        tr!("Turn {name} on", name)
    }
}

/// Everything something can reach, one line for each kind.
fn table(paper: &mut Paper, title: &str, entries: &[Entry]) {
    if entries.is_empty() {
        return;
    }
    paper.section(title);
    for area in Area::ALL {
        let lines: Vec<String> = entries
            .iter()
            .filter(|entry| entry.area == area)
            .map(|entry| {
                let what = entry.shown();
                if entry.asks {
                    format!("{what} ({})", tr!("Asks first"))
                } else {
                    what
                }
            })
            .collect();
        if !lines.is_empty() {
            let value = lines.join("\n");
            let id = paper.place("reach");
            let label = match area {
                Area::Device => tr!("This phone"),
                _ => area.label(),
            };
            paper.row(id, label, Row::Fact { value });
        }
    }
}

/// The colors of a theme that is offered.
fn swatch(item: &Item) -> Option<Swatch> {
    let style = UiPreferences {
        preset: item.preset?.to_owned(),
        ..UiPreferences::default()
    };
    Some(look::swatch(item.name.clone(), &style))
}

impl Phone {
    pub(crate) fn market(&mut self, at: Option<At>) {
        self.shelf.leave_hub();
        let mut layer = Layer::new("market", |phone, layer| Some(phone.market_page(layer)));
        let mut item = None;
        match at {
            None => {}
            Some(At::Kind(kind)) => layer.unfolded.push(kind.label().to_owned()),
            Some(At::Item(id)) => item = Some(id),
            Some(At::Search(text)) => layer.find = text,
        }
        self.show_page(layer);
        if let Some(id) = item {
            self.show_item(id);
        }
    }

    /// The name of the theme that is in use, as the Marketplace knows it.
    fn worn(&self) -> &str {
        let look = self.book.look();
        if !look.colors.is_empty() {
            return "";
        }
        let items = self.shelf.items().iter();
        let mut worn = items.filter(|item| item.preset == Some(look.preset.as_str()));
        worn.next().map_or("", |item| &item.name)
    }

    fn kinds(&self) -> impl Iterator<Item = Kind> {
        Kind::ALL.into_iter().filter(|kind| {
            let mut items = self.shelf.items().iter();
            items.any(|item| item.kind == *kind)
        })
    }

    // The lists

    fn market_page(&self, layer: &Layer) -> Paper {
        let mut paper = Paper::new("market", tr!("Marketplace"));
        paper.finds(tr!("Search the Marketplace"));
        let installed = layer.is_open(INSTALLED);
        let kinds: Vec<Kind> = self.kinds().collect();
        let kind = kinds
            .iter()
            .copied()
            .find(|kind| layer.is_open(kind.label()));
        let updates = self.shelf.updates().len();
        let here = match updates {
            0 => tr!("Installed").to_owned(),
            many => count!(
                many,
                "{label}, {n} update",
                "{label}, {n} updates",
                label = tr!("Installed")
            ),
        };
        let row = Row::Choice {
            chosen: Some(usize::from(installed)),
            options: vec![tr!("Discover").to_owned(), here],
        };
        paper.acts("tab", "", row, move |phone, input| {
            if (input.number() == 1) != installed {
                phone.unfold(INSTALLED);
            }
        });
        let all = std::iter::once(tr!("All")).chain(kinds.iter().map(|kind| kind.label()));
        let row = Row::Choice {
            chosen: Some(kind.map_or(0, |kind| {
                let at = kinds.iter().position(|one| *one == kind);
                at.map_or(0, |ix| ix + 1)
            })),
            options: all.map(str::to_owned).collect(),
        };
        paper.acts("kind", "", row, |phone, input| {
            phone.show_kind(usize::try_from(input.number()).unwrap_or(0));
        });
        let text = layer.find.trim();
        if installed {
            self.installed(&mut paper, text, kind);
        } else if text.is_empty() {
            self.discover(&mut paper, kind);
        } else {
            self.market_finds(&mut paper, text, kind);
        }
        if kind != Some(Kind::Theme) && kind != Some(Kind::Model) {
            paper
                .section("")
                .open("own", tr!("Add your own"), "", move |phone| {
                    phone.add_own(kind == Some(Kind::Skill));
                })
                .at_once()
                .icon("plus");
        }
        paper
    }

    fn show_kind(&mut self, ix: usize) {
        let kinds: Vec<&'static str> = self.kinds().map(Kind::label).collect();
        if let Some(layer) = self.top() {
            layer
                .unfolded
                .retain(|name| !kinds.contains(&name.as_str()));
            let kind = ix.checked_sub(1).and_then(|ix| kinds.get(ix));
            layer.unfolded.extend(kind.map(|kind| (*kind).to_owned()));
        }
    }

    fn discover(&self, paper: &mut Paper, chosen: Option<Kind>) {
        let mut shown: Vec<Text> = Vec::new();
        if chosen.is_none() {
            paper.section(tr!("For this project"));
            for item in self.shelf.suggested() {
                shown.push(item.id.clone());
                let why = item.suits.as_ref().map(|(_, why)| listed(why));
                self.item_row(paper, item)
                    .note(why.unwrap_or_else(|| listed(&item.line)));
            }
        }
        for kind in Kind::ALL {
            if chosen.is_some_and(|chosen| chosen != kind) {
                continue;
            }
            paper.section(if chosen.is_some() { "" } else { kind.label() });
            let items = self.shelf.items().iter();
            let items = items.filter(|item| {
                item.kind == kind && !item.found && !item.own && !shown.contains(&item.id)
            });
            self.items_of(paper, kind, items);
        }
    }

    /// Themes are pictures, everything else is a row of words.
    fn items_of<'a>(&self, paper: &mut Paper, kind: Kind, items: impl Iterator<Item = &'a Item>) {
        if kind != Kind::Theme {
            for item in items {
                self.item_row(paper, item);
            }
            return;
        }
        let (all, ids): (Vec<_>, Vec<_>) = items
            .filter_map(|item| Some((swatch(item)?, item.id.clone())))
            .unzip();
        if all.is_empty() {
            return;
        }
        let row = Row::Themes {
            chosen: all.iter().position(|swatch| swatch.name == self.worn()),
            all,
            opens: true,
        };
        paper.acts("themes", kind.label(), row, move |phone, input| {
            let ix = usize::try_from(input.number()).unwrap_or(usize::MAX);
            if let Some(id) = ids.get(ix) {
                phone.show_item(id.clone());
            }
        });
    }

    fn market_finds(&self, paper: &mut Paper, text: &str, chosen: Option<Kind>) {
        let found = self.shelf.search(text, chosen);
        for kind in Kind::ALL {
            paper.section(kind.label());
            let items = found.iter().copied().filter(|item| item.kind == kind);
            self.items_of(paper, kind, items);
        }
        if found.is_empty() && self.shelf.hub().is_none() {
            paper.section("").words(tr!("Nothing found"));
        }
        let runs = self.shelf.find(ENGINE).is_some();
        if runs && chosen.is_none_or(|kind| kind == Kind::Model) {
            self.on_the_hub(paper, text);
        }
    }

    /// What Hugging Face has. It is asked only when somebody says so.
    fn on_the_hub(&self, paper: &mut Paper, text: &str) {
        let text = text.to_owned();
        let ask = move |phone: &mut Self| {
            let orders = phone.shelf.ask_hub(&text);
            phone.pass_all(orders);
        };
        let Some(hub) = self.shelf.hub() else {
            let label = tr!("Search Hugging Face");
            paper.section("").open("hub", label, "", ask).icon("search");
            return;
        };
        paper.section(tr!("On Hugging Face"));
        match &hub.found {
            None => paper.waits(),
            Some(Ok(found)) if found.is_empty() => {
                paper.words(tr!("Nothing found"));
            }
            Some(Ok(found)) => {
                for item in found.iter().filter_map(|id| self.shelf.find(id)) {
                    self.item_row(paper, item);
                }
            }
            Some(Err(why)) => {
                paper.button("hub", why, tr!("Try again"), Tone::Plain, ask);
            }
        }
    }

    fn installed(&self, paper: &mut Paper, text: &str, chosen: Option<Kind>) {
        let wanted = text.to_lowercase();
        let is_wanted = |item: &&Item| {
            chosen.is_none_or(|kind| kind == item.kind)
                && item.title().to_lowercase().contains(&wanted)
        };
        let updates = self.shelf.updates();
        paper.section(tr!("Updates"));
        for item in updates.iter().copied().filter(is_wanted) {
            self.update_row(paper, item);
        }
        if self.plain_updates().len() > 1 {
            paper
                .open("update-all", tr!("Update all"), "", |phone| {
                    for id in phone.plain_updates() {
                        phone.update(&id);
                    }
                })
                .at_once();
        }
        let mut any = !updates.is_empty();
        for kind in Kind::ALL {
            if kind == Kind::Theme {
                continue;
            }
            paper.section(kind.label());
            let items = self.shelf.here(kind).into_iter();
            let items = items.filter(|item| !item.comes_along() || self.shelf.is_on(&item.id));
            for item in items.filter(is_wanted) {
                any = true;
                self.here_row(paper, item);
            }
        }
        if !any {
            paper.section("").words(if wanted.is_empty() {
                tr!("Nothing here yet")
            } else {
                tr!("Nothing found")
            });
        }
    }

    /// How far a download is, in the row of its item.
    fn loads<'a>(&self, paper: &'a mut Paper, item: &Item) -> Option<Last<'a>> {
        let loading = self.shelf.loading(&item.id)?;
        let row = Row::Bar {
            part: loading.part().map(|part| (part * 1000.) as u32),
            shown: loading.in_words(),
            all: Vec::new(),
        };
        let id = item.id.clone();
        let mut last = paper
            .row(format!("loads:{id}"), item.title(), row)
            .icon(&item.mark);
        if loading.can_stop() {
            let label = tr!("Cancel {name}", name = item.title());
            last = last
                .press(format!("cancel:{id}"), label, Tone::Quiet, move |phone| {
                    let orders = phone.shelf.cancel(&id);
                    phone.pass_all(orders);
                })
                .with_icon("x");
        }
        Some(last)
    }

    fn item_row<'a>(&self, paper: &'a mut Paper, item: &Item) -> Last<'a> {
        if self.shelf.loading(&item.id).is_some() {
            return self.loads(paper, item).expect("it loads");
        }
        let id = item.id.clone();
        let stand = self.shelf.stands_in_list(item, self.worn());
        let best = self.shelf.chosen(item);
        let shown = match stand {
            Stand::Says(text) => text.to_owned(),
            _ if item.kind == Kind::Model => {
                let bytes = self.shelf.size(item, best);
                bytes.map_or_else(String::new, size)
            }
            _ => String::new(),
        };
        let line = listed(&item.line);
        let mut last = paper
            .open(format!("item:{id}"), item.title(), shown, move |phone| {
                phone.show_item(id.clone());
            })
            .note(line)
            .takes(self.shelf.takes(item, best))
            .icon(&item.mark);
        if let Stand::Does(act) = stand {
            let (id, variant) = (item.id.clone(), best.id.clone());
            let press = move |phone: &mut Self| phone.item_act(act, &id, &variant);
            last = last.press(format!("do:{}", item.id), act.label(), Tone::Plain, press);
        }
        last
    }

    fn here_row(&self, paper: &mut Paper, item: &Item) {
        if self.loads(paper, item).is_some() {
            return;
        }
        let variant = self.shelf.chosen(item);
        let detail = if item.kind == Kind::Model || item.variants.len() > 1 {
            listed(&variant.name)
        } else {
            listed(&item.line)
        };
        let trouble = self.shelf.trouble(item);
        let shown = match (&trouble, item.has_switch()) {
            (Some(why), _) => why.clone(),
            (None, true) if self.shelf.is_on(&item.id) => tr!("On").to_owned(),
            (None, true) => tr!("Off").to_owned(),
            (None, false) => {
                let bytes = self.shelf.size(item, variant);
                bytes.map_or_else(String::new, size)
            }
        };
        let id = item.id.clone();
        paper
            .open(format!("item:{id}"), item.title(), shown, move |phone| {
                phone.show_item(id.clone());
            })
            .note(detail)
            .takes(self.shelf.takes(item, variant))
            .icon(&item.mark)
            .tone(if trouble.is_some() { "danger" } else { "" });
    }

    fn update_row(&self, paper: &mut Paper, item: &Item) {
        if self.loads(paper, item).is_some() {
            return;
        }
        let plain = self.shelf.is_plain_update(&item.id);
        let versions = self.shelf.update_note(&item.id);
        let note = if plain {
            versions
        } else {
            format!("{versions}. {}", tr!("New access"))
        };
        let label = if plain { tr!("Update") } else { tr!("Review") };
        let (page, id) = (item.id.clone(), item.id.clone());
        paper
            .open(format!("newer:{id}"), item.title(), "", move |phone| {
                phone.show_item(page.clone());
            })
            .note(note)
            .icon(&item.mark)
            .press(format!("update:{id}"), label, Tone::Plain, move |phone| {
                phone.update(&id);
            });
    }

    fn plain_updates(&self) -> Vec<Text> {
        let updates = self.shelf.updates().into_iter();
        updates
            .filter(|item| self.shelf.is_plain_update(&item.id))
            .filter(|item| self.shelf.loading(&item.id).is_none())
            .map(|item| item.id.clone())
            .collect()
    }

    // One item

    pub(crate) fn show_item(&mut self, id: Text) {
        let orders = self.shelf.look_at(&id);
        self.pass_all(orders);
        self.page(format!("market:{id}"), move |phone, layer| {
            phone.item_page(&id, layer)
        });
    }

    fn item_page(&self, id: &Text, layer: &Layer) -> Option<Paper> {
        let item = self.shelf.find(id)?;
        let looked = item.variant(layer.typed("variant"));
        let variant = looked.unwrap_or_else(|| self.shelf.chosen(item));
        let mut paper = Paper::new(format!("market:{id}"), item.title());
        paper.page.about = item.by_line();
        paper.page.icon = item.mark.clone().into_owned();
        paper.page.takes = self.shelf.takes(item, variant).map(Inputs::from);
        self.main_part(&mut paper, item, variant);
        if let Some((text, fix)) = self.shelf.stuck(item) {
            paper.section("");
            let row = paper.trouble(text);
            if let Some(fix) = fix {
                let (id, variant) = (id.clone(), self.shelf.chosen(item).id.clone());
                row.press("fix", fix.label(), Tone::Plain, move |phone| {
                    phone.mend(&fix, &id, &variant);
                });
            }
        } else if item.unread().is_some() {
            paper.section("").waits();
        }
        let asleep = *id == CONTROL && self.system.control == Some(false);
        if asleep && self.shelf.is_on(id) {
            paper.section("");
            let row = paper.trouble(tr!("Phone use is still off in the settings of Android"));
            row.press("wake", tr!("Open settings"), Tone::Plain, |phone| {
                phone.want(&json!({ "kind": "control" }));
            });
        }
        if !item.about.is_empty() {
            paper.section("").words(listed(&item.about));
        }
        if let Some(swatch) = swatch(item) {
            let row = Row::Themes {
                chosen: None,
                all: vec![swatch],
                opens: false,
            };
            paper.section("").row("preview", item.title(), row);
        }
        if item.variants.len() > 1 {
            paper.section(listed(&item.choice));
            for one in &item.variants {
                self.variant_row(&mut paper, item, one, one.id == variant.id);
            }
        }
        self.pictures(&mut paper, item, variant);
        self.saved_key(&mut paper, item, variant);
        self.item_tools(&mut paper, item);
        self.languages(&mut paper, item);
        table(&mut paper, tr!("Can reach"), &variant.access);
        let place = item.settings().filter(|place| self.book.has_place(*place));
        if let Some(place) = place.filter(|_| self.shelf.is_on(&item.id)) {
            paper
                .section("")
                .open("settings", tr!("Settings"), "", move |phone| {
                    phone.go(place)
                })
                .icon("settings");
        }
        self.details(&mut paper, item, variant);
        let there = item.kind != Kind::Model || self.shelf.is_ready(id, &variant.id);
        if there && self.shelf.loading(id).is_none() && self.shelf.can_remove(id) {
            let (id, variant) = (id.clone(), variant.id.clone());
            paper
                .section("")
                .open("remove", tr!("Remove"), "", move |phone| {
                    phone.ask_to_remove(&id, &variant);
                })
                .at_once()
                .icon("trash");
        }
        Some(paper)
    }

    /// The one thing the page is for.
    fn main_part(&self, paper: &mut Paper, item: &Item, variant: &Variant) {
        paper.section("");
        if self.loads(paper, item).is_some() {
            return;
        }
        let have = self.shelf.have(&item.id);
        let is_it = have.is_some_and(|have| have.variant == variant.id);
        if is_it && have.is_some_and(|have| have.update.is_some()) {
            let label = if self.shelf.is_plain_update(&item.id) {
                tr!("Update")
            } else {
                tr!("Review update")
            };
            let id = item.id.clone();
            paper.foot("update", label, Tone::Main, move |phone| phone.update(&id));
            if item.has_switch() {
                self.turns(paper, item);
            }
            return;
        }
        match self.shelf.stands_on_page(item, variant, self.worn()) {
            None | Some(Stand::Opens) => {}
            Some(Stand::Says(text)) => {
                paper.words(text);
            }
            Some(Stand::Turns) => self.turns(paper, item),
            Some(Stand::Does(act)) => {
                let (id, variant) = (item.id.clone(), variant.id.clone());
                paper.foot("main", act.label(), Tone::Main, move |phone| {
                    phone.item_act(act, &id, &variant);
                });
            }
        }
    }

    fn turns(&self, paper: &mut Paper, item: &Item) {
        let on = self.shelf.is_on(&item.id);
        let variant = self.shelf.chosen(item).id.clone();
        let id = item.id.clone();
        let label = if on { tr!("On") } else { tr!("Off") };
        paper
            .switch("on", label, on, move |phone, on| {
                if on {
                    phone.turn_on_item(&id, &variant);
                } else {
                    phone.turn_off_item(&id);
                }
            })
            .state(turn(&item.title(), on));
    }

    /// Whether a model comes with what lets it read pictures.
    fn pictures(&self, paper: &mut Paper, item: &Item, variant: &Variant) {
        let choice = self.shelf.picture_choice(item, variant);
        let Some((on, bytes)) = choice.filter(|_| self.shelf.loading(&item.id).is_none()) else {
            return;
        };
        let (id, which) = (item.id.clone(), variant.id.clone());
        paper
            .section("")
            .switch("pictures", tr!("Read pictures"), on, move |phone, on| {
                let done = phone.shelf.set_pictures(&id, &which, on, By::Owner);
                phone.pass_all(done.unwrap_or_default());
            })
            .note(tr!("{size} more", size = size(bytes)));
    }

    fn variant_row(&self, paper: &mut Paper, item: &Item, one: &Variant, chosen: bool) {
        let id = one.id.clone();
        let stands = self.shelf.variant_stands(item, one);
        let bytes = self.shelf.size(item, one).filter(|_| one.fits.is_some());
        let shown = match (stands, bytes) {
            ("", Some(bytes)) => size(bytes),
            _ => stands.to_owned(),
        };
        let mut notes = vec![item.notes(one)];
        notes.extend(one.fits.map(|fits| fits.label().to_owned()));
        notes.retain(|note| !note.is_empty());
        paper
            .open(
                format!("variant:{id}"),
                listed(&one.name),
                shown,
                move |phone| {
                    if let Some(layer) = phone.top() {
                        layer.typed.insert("variant".into(), id.to_string());
                    }
                },
            )
            .at_once()
            .note(notes.join(". "))
            .chosen(chosen);
    }

    fn saved_key(&self, paper: &mut Paper, item: &Item, variant: &Variant) {
        let need = variant.need.as_ref().filter(|need| need.secret);
        let Some(need) = need.filter(|_| self.shelf.is_answered(&item.id, &variant.id)) else {
            return;
        };
        let (id, which, wanted) = (item.id.clone(), variant.id.clone(), need.clone());
        let (gone, gone_which) = (id.clone(), which.clone());
        paper.section("");
        paper
            .button(
                "replace",
                listed(&need.name),
                tr!("Replace"),
                Tone::Plain,
                move |phone| phone.write_item_key(&id, &which, &wanted),
            )
            .note(tr!("Saved"))
            .press(
                "forget",
                tr!("Remove the {name}", name = inside(&need.name)),
                Tone::Quiet,
                move |phone| {
                    let done = phone.shelf.forget_key(&gone, &gone_which, By::Owner);
                    phone.pass_all(done.unwrap_or_default());
                },
            )
            .with_icon("trash");
    }

    /// What a server offers. The agent sees the tools that are on.
    fn item_tools(&self, paper: &mut Paper, item: &Item) {
        let Some(have) = self.shelf.have(&item.id) else {
            return;
        };
        paper.section(tr!("Tools"));
        for AddedTool {
            name,
            description,
            on,
            ..
        } in &have.tools
        {
            let (id, tool) = (item.id.clone(), name.clone());
            paper
                .switch(format!("tool:{name}"), name, *on, move |phone, on| {
                    let done = phone.shelf.set_tool(&id, &tool, on, By::Owner);
                    phone.pass_all(done.unwrap_or_default());
                })
                .note(brief(description));
        }
    }

    fn languages(&self, paper: &mut Paper, item: &Item) {
        paper.section(tr!("Languages"));
        for one in self.shelf.code_servers(&item.id) {
            if one.found {
                paper.fact(&one.language, &one.server);
            } else {
                let home = one.home.clone();
                paper.button(
                    format!("get:{}", one.server),
                    &one.language,
                    tr!("Get {server}", server = one.server),
                    Tone::Plain,
                    move |phone| phone.open_address(&home),
                );
            }
        }
    }

    fn details(&self, paper: &mut Paper, item: &Item, variant: &Variant) {
        paper.section(tr!("Details"));
        let have = self.shelf.have(&item.id);
        let version = have
            .filter(|have| have.variant == variant.id)
            .map_or(&variant.version, |have| &have.version);
        let mut any = false;
        let mut fact = |paper: &mut Paper, label: &'static str, value: &str| {
            any = true;
            paper.fact(label, value);
        };
        if item.comes_along() {
            fact(paper, tr!("Version"), tr!("Part of Argentum"));
        } else if !version.is_empty() {
            fact(paper, tr!("Version"), version);
        }
        if let Some(requires) = &variant.requires {
            fact(paper, tr!("Needs"), &listed(requires));
        }
        if let Some(bytes) = variant.bytes.filter(|_| item.kind != Kind::Model) {
            fact(paper, tr!("Download"), &size(bytes));
        }
        if !item.license.is_empty() && !item.comes_along() {
            fact(paper, tr!("License"), &item.license);
        }
        if variant.cost.is_some() {
            fact(paper, tr!("Prices checked"), &say::day(CHECKED));
        }
        if let Some(sum) = &variant.sha256 {
            any = true;
            let short = |sum: &str| Some(format!("{}\u{2026}{}", sum.get(..8)?, sum.get(56..)?));
            let sum = sum.clone();
            paper
                .fact("SHA-256", short(&sum).unwrap_or_else(|| sum.to_string()))
                .press("copy-sum", tr!("Copy SHA-256"), Tone::Quiet, move |phone| {
                    phone.copy(&sum);
                })
                .with_icon("copy");
        }
        if let Some(source) = &item.source {
            any = true;
            let shown = source.trim_start_matches("https://").to_owned();
            let source = source.clone();
            paper
                .open("source", tr!("Source"), "", move |phone| {
                    phone.open_address(&source);
                })
                .at_once()
                .note(shown)
                .icon("external-link");
        }
        if !any {
            paper.fact(tr!("Publisher"), listed(&item.publisher));
        }
    }

    // What is done with an item

    fn item_act(&mut self, act: Act, id: &Text, variant: &Text) {
        match act {
            Act::Use => self.wear_item(id),
            Act::Get => {
                let done = self.shelf.get(id, variant, By::Owner);
                self.pass_all(done.unwrap_or_default());
            }
            Act::Chat | Act::Start => self.use_model(id, variant),
            Act::Switch | Act::TurnOn => self.turn_on_item(id, variant),
        }
    }

    fn wear_item(&mut self, id: &str) {
        let item = self.shelf.find(id);
        let Some((theme, name)) = item.and_then(|item| Some((item.preset?, item.name.clone())))
        else {
            return;
        };
        let before = self.book.changes().len();
        if self.set("look.theme", Value::is(theme)).is_err() {
            return self.say(tr!("{name} cannot be used", name));
        }
        let ix = self.book.changes().len().checked_sub(1);
        let words = tr!("{name} is in use", name);
        match ix.filter(|ix| *ix >= before) {
            Some(ix) => self.say_with(words, tr!("Undo"), move |phone| {
                // The theme of before could be read as well.
                let _ = phone.book.undo(ix);
                phone.store();
            }),
            None => self.say(words),
        }
    }

    /// Chats with a model of this device, or starts it.
    fn use_model(&mut self, id: &str, variant: &str) {
        let item = self.shelf.find(id);
        let file = item.and_then(|item| item.variant(variant)?.file());
        let Some(file) = file.map(str::to_owned) else {
            return;
        };
        if self.shelf.is_running(&file) {
            let here = self.desk.providers().into_iter().find(|one| one.local);
            if let Some(here) = here {
                self.desk.go_home();
                self.desk.choose_model(&here.id, &file);
            }
            self.close_all();
        } else if self.shelf.have(ENGINE).is_some() {
            self.go(Place::LocalModels);
            self.job(Job::CheckModel { name: file });
        } else {
            self.show_item(ENGINE.into());
        }
    }

    /// Turns something on. What it can reach is read first, unless that was agreed to
    /// and is still the same.
    pub(crate) fn turn_on_item(&mut self, id: &str, variant: &str) {
        let have = self.shelf.have(id);
        let same = have.is_some_and(|have| have.variant == variant);
        let Some(review) = self.shelf.review(id, variant) else {
            return;
        };
        if same && self.shelf.is_agreed(id) {
            let done = self.shelf.turn_on(&review, None, By::Owner);
            self.pass_all(done.unwrap_or_default());
        } else {
            self.ask_to_turn_on(review);
        }
    }

    /// Asks to turn on the module something needs.
    pub(crate) fn turn_module_on(&mut self, id: &str) {
        if let Some(item) = self.shelf.find(id) {
            let variant = self.shelf.chosen(item).id.clone();
            self.turn_on_item(id, &variant);
        }
    }

    fn turn_off_item(&mut self, id: &str) {
        let Ok(orders) = self.shelf.turn_off(id, By::Owner) else {
            return;
        };
        self.pass_all(orders);
        let others = self.shelf.took();
        if others == 0 {
            return;
        }
        let item = self.shelf.find(id).map(Item::title).unwrap_or_default();
        let text = count!(
            others,
            "{name} turned off, with {n} other",
            "{name} turned off, with {n} others",
            name = item
        );
        self.say_with(text, tr!("Undo"), |phone| {
            let orders = phone.shelf.take_back();
            phone.pass_all(orders);
        });
    }

    fn mend(&mut self, fix: &Fix, id: &Text, variant: &Text) {
        match fix {
            Fix::LookAgain => {
                let orders = self.shelf.look_at(id);
                self.pass_all(orders);
            }
            Fix::AddKey(need) => self.write_item_key(id, variant, need),
            Fix::Review => {
                if let Some(review) = self.shelf.review(id, variant) {
                    self.ask_to_turn_on(review);
                }
            }
            Fix::Get => self.item_act(Act::Get, id, variant),
        }
    }

    fn update(&mut self, id: &Text) {
        if self.shelf.is_plain_update(id) {
            let done = self.shelf.update(id, None, By::Owner);
            self.pass_all(done.unwrap_or_default());
            return;
        }
        let Some(review) = self.shelf.update_review(id) else {
            return;
        };
        self.show_sheet("update", move |phone, _| {
            let item = phone.shelf.find(&review.item)?;
            let title = tr!("Update {called}?", called = item.title());
            let mut paper = Paper::new("update", title);
            paper.page.trust = true;
            let version = review.update.as_deref();
            paper.page.about = version.unwrap_or_default().to_owned();
            table(&mut paper, tr!("New access"), &review.compared.new);
            table(&mut paper, tr!("Unchanged"), &review.compared.same);
            table(&mut paper, tr!("No longer"), &review.compared.gone);
            answers(&mut paper, tr!("Not now"));
            let review = review.clone();
            paper.foot("yes", tr!("Update"), Tone::Main, move |phone| {
                let done = phone.shelf.update(&review.item, Some(&review), By::Owner);
                phone.answered("", done);
            });
            Some(paper)
        });
    }

    /// Shows everything something can reach and asks for a yes.
    fn ask_to_turn_on(&mut self, review: Review) {
        self.show_sheet("turn-on", move |phone, layer| phone.reads(&review, layer));
    }

    fn reads(&self, review: &Review, layer: &Layer) -> Option<Paper> {
        let item = self.shelf.find(&review.item)?;
        let variant = item.variant(&review.variant);
        let name = item.title();
        // "Turn on Nothing else" reads as a name, so a skill says what it is.
        let title = match item.kind {
            Kind::Skill => tr!("Turn on the skill \"{name}\"?", name),
            _ => tr!("Turn on {name}?", name),
        };
        let mut paper = Paper::new("turn-on", title);
        paper.page.trust = true;
        if let Some(variant) = variant.filter(|_| item.variants.len() > 1) {
            paper.page.about = listed(&variant.name).into_owned();
        }
        if let Some(need) = &review.need {
            need_field(&mut paper, need, layer);
        }
        table(&mut paper, tr!("Can reach"), &review.access);
        paper.section("");
        if let Some(parent) = &review.parent {
            paper.words(tr!("Also turns on {parent}", parent = listed(parent)));
        }
        if let Some(requires) = variant.and_then(|one| one.requires.as_ref()) {
            paper.words(tr!("Needs {what}", what = listed(requires)));
        }
        if let Some(cost) = variant.and_then(|one| one.cost.as_ref()) {
            paper.words(listed(cost));
        }
        answers(&mut paper, tr!("Cancel"));
        let review = review.clone();
        paper.foot("yes", tr!("Turn on"), Tone::Main, move |phone| {
            let text = phone.typed(KEY);
            if let Some(need) = review.need.as_ref().filter(|need| !need.accepts(&text)) {
                return phone.refuse(KEY, need.missing(&text));
            }
            let done = phone.shelf.turn_on(&review, Some(&text), By::Owner);
            phone.answered(KEY, done);
        });
        Some(paper)
    }

    /// Takes a yes. What was read may have changed meanwhile, and then it does not count.
    fn answered(&mut self, field: &str, done: Result<Vec<Order>, Refused>) {
        match done {
            Ok(orders) => {
                self.sheet = None;
                self.pass_all(orders);
            }
            Err(_) => {
                let _ = field;
                if let Some(layer) = self.top() {
                    layer.failed = Some(say::text(CHANGED).to_owned());
                }
            }
        }
    }

    fn write_item_key(&mut self, id: &Text, variant: &Text, need: &Need) {
        let (id, variant, need) = (id.clone(), variant.clone(), need.clone());
        self.show_sheet("key", move |phone, layer| {
            let item = phone.shelf.find(&id)?;
            let title = tr!("Replace the {name}", name = inside(&need.name));
            let mut paper = Paper::new("key", title);
            paper.page.trust = true;
            paper.page.about = item.title().into_owned();
            need_field(&mut paper, &need, layer);
            answers(&mut paper, tr!("Cancel"));
            let (id, variant, need) = (id.clone(), variant.clone(), need.clone());
            paper.foot("yes", tr!("Save"), Tone::Main, move |phone| {
                let text = phone.typed(KEY);
                if !need.accepts(&text) {
                    return phone.refuse(KEY, need.missing(&text));
                }
                let done = phone.shelf.save_key(&id, &variant, &text, By::Owner);
                phone.answered(KEY, done);
            });
            Some(paper)
        });
    }

    fn ask_to_remove(&mut self, id: &Text, variant: &Text) {
        let Some(item) = self.shelf.find(id) else {
            return;
        };
        if self.shelf.have(id).is_none() {
            let done = self.shelf.remove(id, variant, By::Owner);
            return self.pass_all(done.unwrap_or_default());
        }
        let title = tr!("Remove {called}?", called = item.title());
        let text = self.shelf.lost_with(item, variant);
        let (id, variant) = (id.clone(), variant.clone());
        self.ask(title, text, tr!("Remove"), move |phone| {
            let done = phone.shelf.remove(&id, &variant, By::Owner);
            phone.pass_all(done.unwrap_or_default());
        });
    }

    // One's own

    fn add_own(&mut self, skill: bool) {
        self.show_sheet("own", move |_, layer| {
            let skill = skill != layer.is_open("other");
            Some(own(skill, layer))
        });
    }

    fn save_own(&mut self, skill: bool) {
        let [first, at, key, variable] =
            [NAME, ADDRESS, KEY, KEY_NAME].map(|field| self.typed(field));
        if !skill && first.is_empty() {
            return self.refuse(NAME, tr!("Enter a name"));
        }
        let added = if skill {
            self.shelf.add_skill(&first, By::Owner)
        } else {
            let key = (!key.is_empty()).then_some((&*variable, &*key));
            self.shelf.add_server(&first, &at, key, By::Owner)
        };
        let (field, why) = match added {
            Ok((id, orders)) => {
                self.sheet = None;
                self.pass_all(orders);
                return self.show_item(id);
            }
            Err(Refused::Name) => (NAME, tr!("There is already one with this name")),
            Err(Refused::Key) => (KEY_NAME, tr!("Enter a name in capitals, such as API_KEY")),
            Err(_) if skill => (NAME, tr!("Enter the full path of a folder")),
            Err(_) if PROGRAMS => (ADDRESS, tr!("Enter an https address or a program")),
            Err(_) => (ADDRESS, tr!("Enter an https address")),
        };
        self.refuse(field, why);
    }

    /// The folder of a skill that was chosen with the picker of the phone.
    pub(crate) fn skill_folder(&mut self, folder: &str) {
        if let Some(layer) = self.sheet.as_mut().filter(|layer| layer.name == "own") {
            layer.typed.insert(NAME.into(), folder.to_owned());
        }
    }
}

const NAME: &str = "name";
const ADDRESS: &str = "address";
const KEY: &str = "key";
const KEY_NAME: &str = "key-name";

fn need_field(paper: &mut Paper, need: &Need, layer: &Layer) {
    let text = layer.typed.get(KEY).cloned().unwrap_or_default();
    paper.section("");
    let field = paper.field(KEY, listed(&need.name), text, need.example.clone());
    if need.secret {
        field.hidden();
    }
}

/// The no of a question that opened from below.
fn answers(paper: &mut Paper, no: &str) {
    paper.foot("no", no, Tone::Plain, |phone| phone.sheet = None);
}

fn own(skill: bool, layer: &Layer) -> Paper {
    let mut paper = Paper::new("own", tr!("Add your own"));
    paper.page.trust = true;
    let row = Row::Choice {
        chosen: Some(usize::from(skill)),
        options: vec![tr!("MCP server").to_owned(), tr!("Skill").to_owned()],
    };
    paper.acts("kind", "", row, move |phone, input: &Input| {
        if (input.number() == 1) != skill {
            phone.unfold("other");
        }
    });
    let typed = |field: &str| layer.typed.get(field).cloned().unwrap_or_default();
    if skill {
        paper.field(NAME, tr!("Folder"), typed(NAME), "").press(
            "choose",
            tr!("Choose"),
            Tone::Plain,
            |phone| {
                phone.want(&json!({ "kind": "folder", "for": "skill" }));
            },
        );
    } else {
        paper.field(NAME, tr!("Name"), typed(NAME), tr!("Notes"));
        let address = if PROGRAMS {
            tr!("Address or program")
        } else {
            tr!("Address")
        };
        paper.field(ADDRESS, address, typed(ADDRESS), "https://mcp.example.com");
        paper
            .field(KEY, tr!("Key, if it needs one"), "", tr!("Paste the key"))
            .hidden();
        // Only a program reads its key from a variable, and only when there is one.
        let at = layer.typed(ADDRESS);
        if !at.is_empty() && !at.contains("://") && !layer.typed(KEY).is_empty() {
            paper.field(
                KEY_NAME,
                tr!("Variable the program reads the key from"),
                typed(KEY_NAME),
                "NOTES_API_KEY",
            );
        }
    }
    answers(&mut paper, tr!("Cancel"));
    paper.foot("yes", tr!("Add"), Tone::Main, move |phone| {
        phone.save_own(skill);
    });
    paper
}

/// What a phone can use: nothing that runs only on a computer.
pub(crate) fn shelf() -> Shelf {
    Shelf::new(argentum_view::market::offered_on_phone())
}
