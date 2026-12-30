// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What goes with a message: files, a skill, and text that was written before.

use std::path::PathBuf;

use argentum_view::{
    compose::Raw,
    desk::{Skill, Slashed},
    domain::drafts::draft_preview,
    goal,
    market::Kind,
};
use gpui::{ClipboardEntry, ClipboardItem, ElementId, ExternalPaths, Stateful};

use super::*;
use crate::{
    files::{tile, tile_with},
    theme::Theme,
};

/// The page of the menu beside the message box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Adding {
    #[default]
    Start,
    Skills,
    Earlier,
}

/// The list of skills that opens while a message starts with a slash.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slash {
    /// The skill that Enter takes.
    at: usize,
    /// It was closed for what is written now.
    shut: bool,
}

const PICTURES: &str = "module.images";

impl Shell {
    // Files

    pub fn attach(&mut self, files: Vec<Raw>, cx: &mut Context<Self>) {
        self.desk.attach(files);
        self.settle(cx);
        cx.notify();
    }

    fn attach_paths(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        self.attach(paths.iter().cloned().map(Raw::File).collect(), cx);
        window.focus(&self.field.focus_handle(cx), cx);
    }

    /// Lets the person choose files with the system's own window.
    pub(super) fn choose_files(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr!("Attach").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(files))) = chosen.await {
                this.update(cx, |this, cx| {
                    this.attach(files.into_iter().map(Raw::File).collect(), cx);
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// Files and pictures that were pasted into the message box.
    pub(super) fn pasted(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        let mut files = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    files.extend(paths.paths().iter().cloned().map(Raw::File));
                }
                ClipboardEntry::Image(image) => {
                    files.push(Raw::Picture(image.bytes.clone().into()));
                }
                ClipboardEntry::String(_) => {}
            }
        }
        self.attach(files, cx);
    }

    /// Lies over the conversation and shows while files are held over it.
    pub(super) fn drop_place(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        div()
            .id("drop")
            .absolute()
            .inset_0()
            .p(px(14.))
            .opacity(0.)
            .drag_over::<ExternalPaths>(|style, _, _, _| style.opacity(1.))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.attach_paths(paths.paths(), window, cx);
            }))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .rounded(look.round(16.))
                    .bg(look.canvas.opacity(0.92))
                    .border_1()
                    .border_dashed()
                    .border_color(look.silver)
                    .text_size(look.size(15.))
                    .child(icon("paperclip", look.text_2))
                    .child(tr!("Drop to attach")),
            )
    }

    /// The skill and the files above the text.
    /// The cross at the corner of what goes with the message, while the pointer or the
    /// keyboard is there.
    fn take_out(
        &self,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        group: impl Into<SharedString>,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        div()
            .id(id)
            .role(Role::Button)
            .named(name)
            .tab_index(0)
            .absolute()
            .top(px(-7.))
            .right(px(-7.))
            .size(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(look.overlay)
            .border_1()
            .border_color(look.line_strong)
            .cursor_pointer()
            .opacity(0.)
            .group_hover(group, |style| style.opacity(1.))
            .focus_visible(|style| style.opacity(1.))
            .child(icon_alone("x", px(12.), look.text_2))
    }

    pub(super) fn attached(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let compose = &self.desk.compose;
        if compose.files().is_empty() && compose.skill().is_none() {
            return None;
        }
        let skill = compose.skill().map(|name| {
            let mark = icon_alone("book-open", px(16.), look.text_2);
            let name = SharedString::from(name.to_owned());
            div()
                .relative()
                .group("skill")
                .child(
                    tile_with(
                        "skill",
                        mark.into_any_element(),
                        name,
                        tr!("Skill").into(),
                        cx,
                    )
                    .role(Role::Group),
                )
                .child(
                    self.take_out("remove skill", tr!("Remove the skill"), "skill", cx)
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.desk.compose.choose_skill(None);
                            window.focus(&this.field.focus_handle(cx), cx);
                            cx.notify();
                        })),
                )
        });
        let files: Vec<_> = compose.files().to_vec();
        let files = files.into_iter().map(|file| {
            let id = file.id;
            let seen = file.loaded.as_ref().and_then(|one| self.desk.seen(one));
            let small = seen.flatten().and_then(|seen| seen.small.clone());
            let opens = file.loaded.clone();
            let group = SharedString::from(format!("file {id}"));
            div()
                .relative()
                .group(group.clone())
                .child(
                    tile(
                        ("file", id),
                        &file.name,
                        file.loaded.as_ref(),
                        small.as_ref(),
                        cx,
                    )
                    .when_some(opens, |tile, file| {
                        let hover = look.line_strong;
                        tile.role(Role::Button)
                            .tab_index(0)
                            .cursor_pointer()
                            .hover(move |style| style.border_color(hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.view_file(&file, window, cx);
                            }))
                    }),
                )
                .child(
                    self.take_out(
                        ("remove file", id),
                        tr!("Remove {name}", name = file.name),
                        group,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.desk.compose.remove_file(id);
                        window.focus(&this.field.focus_handle(cx), cx);
                        cx.notify();
                    })),
                )
        });
        let files: Vec<_> = files.collect();
        Some(
            div()
                .px(px(12.))
                .pt(look.space(12.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(9.))
                .children(skill)
                .children(files),
        )
    }

    /// Why a file was left out.
    pub(super) fn file_trouble(
        &self,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let why = self.desk.compose.trouble()?.to_owned();
        Some(
            self.bar(look)
                .child(icon("triangle-alert", look.danger))
                .child(
                    div()
                        .id("file trouble")
                        .role(Role::Alert)
                        .aria_value(why.clone())
                        .flex_1()
                        .min_w_0()
                        .py(look.space(9.))
                        .line_height(relative(1.45))
                        .child(why),
                )
                .child(
                    icon_button("close file trouble", "x", tr!("Dismiss"), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.desk.compose.close_trouble();
                            cx.notify();
                        }),
                    ),
                ),
        )
    }

    /// Whether the pictures of this message cannot be sent, and what helps.
    pub(super) fn blind(&self, cx: &App) -> Option<(String, bool)> {
        if !self.desk.compose.has_pictures() {
            return None;
        }
        let book = self.settings.read(cx).book();
        if !book.has_module(PICTURES) {
            return Some((tr!("Pictures in messages are off").to_owned(), true));
        }
        let model = self.desk.model()?;
        let listed = book.get("models.images");
        let mut listed = listed.word().split(',').map(str::trim);
        if self.desk.reads_pictures() || listed.any(|one| one == model) {
            return None;
        }
        let name = self.desk.model_name().unwrap_or_default();
        Some((tr!("{name} does not read pictures", name), false))
    }

    pub(super) fn no_pictures(
        &self,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let (why, module) = self.blind(cx)?;
        let button = if module {
            button("pictures on", tr!("Turn on"), cx).on_click(cx.listener(
                |this, _, window, cx| {
                    // What it does is agreed to in the Marketplace, once.
                    if !this.shelf.read(cx).is_agreed(PICTURES) {
                        this.show_market(At::Item(PICTURES.into()), window, cx);
                    }
                    let shelf = this.shelf.read(cx);
                    let variant = shelf.find(PICTURES).map(|one| shelf.chosen(one).id.clone());
                    if let Some(variant) = variant {
                        this.market.update(cx, |market, cx| {
                            market.turn_on(PICTURES, &variant, window, cx);
                        });
                    }
                },
            ))
        } else {
            button("other model", tr!("Choose a model"), cx).on_click(
                cx.listener(|this, _, window, cx| this.show_open(Open::Models, window, cx)),
            )
        };
        Some(
            self.bar(look)
                .child(icon("image", look.warn))
                .child(
                    div()
                        .id("no pictures")
                        .role(Role::Status)
                        .aria_value(why.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(why),
                )
                .child(button),
        )
    }

    // The menu

    pub(super) fn add_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .child(
                icon_button("add", "plus", tr!("Add files and more"), cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.adding = Adding::Start;
                        this.toggle(Open::Add, window, cx);
                    },
                )),
            )
            .when(self.open == Some(Open::Add), |slot| {
                slot.child(self.over(self.add_menu(cx)))
            })
    }

    fn add_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let more = |row: Stateful<Div>| {
            row.child(div().flex_1()).child(crate::icons::icon_at(
                "chevron-right",
                px(14.),
                look.text_3,
            ))
        };
        let body = div()
            .id("add menu")
            .role(Role::Menu)
            .p(px(5.))
            .text_size(look.size(13.5))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        let body = match self.adding {
            Adding::Start => {
                body.w(px(210.))
                    .child(
                        self.choice("add files", "paperclip", tr!("Files"), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_files(cx))),
                    )
                    .child(
                        more(self.choice("add skill", "book-open", tr!("Skills"), cx)).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.adding = Adding::Skills;
                                this.desk.want_skills();
                                this.settle(cx);
                                cx.notify();
                            }),
                        ),
                    )
                    .when(self.takes_goal(cx), |menu| {
                        menu.child(self.choice("add goal", "target", tr!("Goal"), cx).on_click(
                            cx.listener(|this, _, window, cx| this.write_goal(window, cx)),
                        ))
                    })
                    .when(self.desk.can_ask_aside(), |menu| {
                        let icon = "message-circle-question";
                        menu.child(
                            self.choice("add aside", icon, tr!("Side question"), cx)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_aside(None, window, cx);
                                })),
                        )
                    })
                    .when(!self.desk.compose.earlier().is_empty(), |menu| {
                        menu.child(
                            more(self.choice("add earlier", "clock", tr!("Earlier drafts"), cx))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.adding = Adding::Earlier;
                                    cx.notify();
                                })),
                        )
                    })
            }
            Adding::Skills => {
                let skills = self.desk.skills().to_vec();
                body.w(px(360.))
                    .child(self.skills(&skills, None, cx))
                    .child(self.more_skills(cx))
            }
            Adding::Earlier => body.w(px(360.)).child(self.earlier(cx)),
        };
        floating(
            SharedString::from(format!("add-{:?}", self.adding)),
            body,
            cx,
        )
    }

    fn more_skills(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        div()
            .mt(px(5.))
            .pt(px(5.))
            .border_t_1()
            .border_color(look.line)
            .child(
                self.choice("more skills", "boxes", tr!("Get skills"), cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_market(At::Kind(Kind::Skill), window, cx);
                    })),
            )
    }

    fn earlier(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let texts: Vec<_> = self.desk.compose.earlier().to_vec();
        let rows = texts.into_iter().enumerate().map(|(ix, text)| {
            let line = SharedString::from(draft_preview(&text));
            let (hover, focus) = (look.hover, look.accent_ink);
            div()
                .id(("earlier", ix))
                .role(Role::MenuItem)
                .named(line.clone())
                .tab_index(0)
                .h(look.space(33.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(look.round(8.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(div().min_w_0().truncate().child(line))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.desk.compose.use_earlier(ix);
                    this.open = None;
                    this.settle(cx);
                    window.focus(&this.field.focus_handle(cx), cx);
                    cx.notify();
                }))
        });
        div()
            .id("earlier drafts")
            .max_h(px(330.))
            .overflow_y_scroll()
            .children(rows)
    }

    // Skills

    /// The skills to choose from. `at` is the one Enter takes.
    fn skills(&self, skills: &[Skill], at: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        if skills.is_empty() {
            return div()
                .px(px(9.))
                .h(look.space(40.))
                .flex()
                .items_center()
                .text_color(look.text_3)
                .child(tr!("No skills yet"))
                .into_any_element();
        }
        let rows = skills.iter().enumerate().map(|(ix, skill)| {
            let name = skill.name.clone();
            let marked = at == Some(ix);
            self.described(
                ("skill", ix),
                "book-open",
                &skill.name,
                &skill.about,
                marked,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_skill(name.clone(), window, cx);
            }))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("skill list")
            .max_h(px(330.))
            .overflow_y_scroll()
            .track_scroll(&self.skill_scroll)
            .children(rows)
            .into_any_element()
    }

    /// One of the things to choose from, with a line about it.
    fn described(
        &self,
        id: impl Into<ElementId>,
        mark: &'static str,
        name: &str,
        about: &str,
        marked: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let (hover, focus) = (look.hover, look.accent_ink);
        let (name, about) = (name.to_owned(), about.to_owned());
        div()
            .id(id)
            .role(Role::MenuItem)
            .named(name.clone())
            .aria_description(about.clone())
            .aria_selected(marked)
            .tab_index(0)
            .min_h(look.space(46.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .when(marked, |row| row.bg(hover))
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(icon(mark, look.text_2))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.35))
                    .child(div().truncate().child(name))
                    .child(
                        div()
                            .truncate()
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .child(about),
                    ),
            )
    }

    pub(super) fn choose_skill(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The slash only asked for the list.
        if self.slashed().is_some() {
            self.desk.compose.write("");
            self.desk.compose.turn();
        }
        self.desk.compose.choose_skill(Some(name));
        self.open = None;
        self.settle(cx);
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    /// What fits the word that stands after the slash.
    fn slashed(&self) -> Option<Slashed> {
        self.desk.slashed().filter(|_| !self.slash.shut)
    }

    /// The rest of the message says what the goal is. With the whole word written there
    /// is nothing left to choose.
    fn choose_goal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if goal::asked(self.desk.compose.text()).is_some() {
            return self.submit(false, window, cx);
        }
        self.desk.compose.write(&format!("{} ", goal::WORD));
        self.desk.compose.turn();
        self.open = None;
        self.settle(cx);
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn slash_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = theme(cx).clone();
        let found = self.slashed()?;
        let at = self.slash.at.min(found.len().saturating_sub(1));
        let marked = at.checked_sub(usize::from(found.goal));
        let body = div()
            .id("slash menu")
            .role(Role::Menu)
            .named(tr!("Goal and skills"))
            .w(px(420.))
            .p(px(5.))
            .text_size(look.size(13.5))
            .when(found.goal, |body| {
                let about = tr!("Keep working until it is reached");
                body.child(
                    self.described("slash goal", "target", tr!("Goal"), about, at == 0, cx)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.choose_goal(window, cx);
                        })),
                )
            })
            .when(!found.skills.is_empty(), |body| {
                body.child(self.skills(&found.skills, marked, cx))
            })
            .when(self.desk.skills().is_empty(), |body| {
                body.child(self.more_skills(cx))
            });
        Some(self.over(floating("slash-open", body, cx)))
    }

    /// The text changed, so the first skill that fits is the one to take.
    pub(super) fn slash_written(&mut self) {
        self.slash.at = 0;
        self.slash.shut &= self.desk.compose.text().starts_with('/');
        if self.desk.compose.text() == "/" {
            self.desk.want_skills();
        }
    }

    /// Up and down in the list of skills. Says whether there is one.
    pub(super) fn slash_move(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        let found = self.slashed().unwrap_or_default();
        let count = found.len();
        if count == 0 {
            return false;
        }
        let at = self.slash.at.min(count - 1) as isize + by;
        self.slash.at = at.rem_euclid(count as isize) as usize;
        if let Some(ix) = self.slash.at.checked_sub(usize::from(found.goal)) {
            self.skill_scroll.scroll_to_item(ix);
        }
        cx.notify();
        true
    }

    /// Takes what is marked. Says whether there was something.
    pub(super) fn slash_take(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(found) = self.slashed().filter(|found| !found.is_empty()) else {
            return false;
        };
        match found.skill(self.slash.at.min(found.len() - 1)) {
            Some(skill) => self.choose_skill(skill.name.clone(), window, cx),
            None => self.choose_goal(window, cx),
        }
        true
    }

    /// Closes the list until something else is written.
    pub(super) fn slash_close(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.slashed().is_some();
        self.slash.shut |= open;
        cx.notify();
        open
    }

    // Drafts

    /// Text that was typed is stored a moment later, not with every letter.
    pub(super) fn draft_written(&mut self, cx: &mut Context<Self>) {
        self.saves = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            this.update(cx, |this, cx| this.store_drafts(cx)).ok();
        }));
    }

    /// Stores what was not sent, if it changed.
    pub(super) fn store_drafts(&mut self, cx: &mut Context<Self>) {
        self.saves = None;
        if !self.desk.ready() {
            return;
        }
        if let Some(drafts) = self.desk.compose.unsaved() {
            self.pass(Order::App(AppCommand::SaveDrafts { drafts }), cx);
        }
    }

    /// Puts the text of another chat in the field.
    pub(super) fn turn_field(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.desk.compose.turned() else {
            return;
        };
        let (window, field) = (self.window, self.field.clone());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    field.update(cx, |field, cx| {
                        if field.text() != text {
                            field.put(&text, window, cx);
                        }
                    });
                })
                .ok();
        });
    }

    #[cfg(feature = "pictures")]
    pub fn show_files(
        &mut self,
        files: Vec<std::sync::Arc<argentum_view::compose::Loaded>>,
        cx: &mut Context<Self>,
    ) {
        self.show_session(1, cx);
        let names = files.iter().map(|file| file.meta.name.clone()).collect();
        let ids = self.desk.compose.add_files(names);
        for (id, file) in ids.into_iter().zip(files) {
            self.desk.compose.read(id, Ok(file));
        }
        cx.notify();
    }

    /// A stored chat with files at its first message.
    #[cfg(feature = "pictures")]
    pub fn show_sent_files(
        &mut self,
        files: Vec<std::sync::Arc<argentum_view::compose::Loaded>>,
        cx: &mut Context<Self>,
    ) {
        if let Link::Stage(stage) = &mut self.link {
            stage.attach(1, files);
        }
        self.show_session(0, cx);
        self.show_session(1, cx);
        self.chat.update(cx, |chat, _| {
            chat.list().scroll_to(gpui::ListOffset::default());
        });
    }

    #[cfg(feature = "pictures")]
    pub fn show_file(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let turn = self.desk.turn(0);
        if let Some(file) = turn.and_then(|turn| turn.files.get(ix).cloned()) {
            self.view_file(&file, window, cx);
        }
    }

    #[cfg(feature = "pictures")]
    pub fn pick_skill(&mut self, name: &str, cx: &mut Context<Self>) {
        self.desk.compose.choose_skill(Some(name.into()));
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn show_adding(&mut self, adding: Adding, cx: &mut Context<Self>) {
        self.open = Some(Open::Add);
        self.adding = adding;
        self.desk.want_skills();
        self.settle(cx);
        cx.notify();
    }
}
