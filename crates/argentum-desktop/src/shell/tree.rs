// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The files of the project: a tree, a search by name, and a look into a file.

use std::collections::HashSet;

use argentum_view::{compose::Raw, domain::WorkspaceEntry};
use gpui::{list, uniform_list};

use super::{
    panel::{name_of, nothing, waits},
    viewer::as_code,
    *,
};
use crate::{chat::file_name, icons::icon_at, kit::input, theme::Theme};

/// A line of the tree.
#[derive(Clone)]
struct Leaf {
    depth: usize,
    path: String,
    name: String,
    folder: bool,
    open: bool,
    changed: bool,
    /// Says that a folder holds more than fits, instead of a file.
    more: bool,
}

impl Shell {
    /// The folders that are open, with what is in them.
    fn leaves(&self) -> Vec<Leaf> {
        let mut changed: HashSet<String> = self
            .desk
            .changed_files()
            .into_iter()
            .map(|file| file.path)
            .collect();
        if let Ok(files) = self.desk.git_files() {
            changed.extend(files.iter().map(|file| file.path.clone()));
        }
        let mut leaves = Vec::new();
        self.grow("", 0, &changed, &mut leaves);
        leaves
    }

    fn grow(&self, folder: &str, depth: usize, changed: &HashSet<String>, out: &mut Vec<Leaf>) {
        let side = self.desk.side();
        let Some(here) = side.folder(folder) else {
            return;
        };
        for entry in &here.entries {
            let WorkspaceEntry {
                path,
                name,
                directory,
                ..
            } = entry;
            let open = *directory && side.is_unfolded(path);

            out.push(Leaf {
                depth,
                path: path.clone(),
                name: name.clone(),
                folder: *directory,
                open,
                changed: changed.contains(path),
                more: false,
            });
            if open {
                self.grow(path, depth + 1, changed, out);
            }
        }
        if here.more {
            out.push(Leaf {
                depth,
                path: folder.to_owned(),
                name: tr!("More files are not shown").to_owned(),
                folder: false,
                open: false,
                changed: false,
                more: true,
            });
        }
    }

    pub(super) fn files_tab(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.desk.side().file().is_some() {
            return self.look_at_file(look, cx);
        }
        let search = div().flex_none().px(px(16.)).pt(px(14.)).pb(px(8.)).child(
            input(look)
                .child(icon_at("search", px(14.), look.text_3))
                .child(div().flex_1().min_w_0().child(self.seek_files.clone())),
        );
        let body = match self.desk.side().found() {
            Some(found) if found.files.is_empty() => {
                nothing(tr!("No file has this in its name"), look).into_any_element()
            }
            Some(found) => {
                let files = std::rc::Rc::new((found.files.clone(), found.more));
                let count = files.0.len() + usize::from(files.1);
                uniform_list(
                    "found files",
                    count,
                    cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|ix| found_line(ix, files.0.get(ix), cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .into_any_element()
            }
            None if self.desk.folder().is_none() && self.desk.project().is_some() => {
                let gone = tr!("The folder was removed. The next message makes it again");
                nothing(gone, look).into_any_element()
            }
            None if self.desk.side().folder("").is_none() => {
                waits("reads files", cx).into_any_element()
            }
            None => {
                let leaves = std::rc::Rc::new(self.leaves());
                if leaves.is_empty() {
                    nothing(tr!("This folder is empty"), look).into_any_element()
                } else {
                    uniform_list(
                        "tree",
                        leaves.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|ix| leaf_line(ix, &leaves[ix], cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .size_full()
                    .into_any_element()
                }
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(search)
            .child(div().flex_1().min_h_0().pb(px(8.)).child(body))
            .into_any_element()
    }

    fn look_at_file(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(file) = self.desk.side().file() else {
            return div().into_any_element();
        };
        let page = self
            .beside
            .page
            .as_ref()
            .filter(|(path, _)| *path == file.path)
            .map(|(_, page)| page);
        let whole = self.desk.folder().map(|folder| folder.join(&file.path));
        let (adds, shows) = (whole.clone(), whole);
        let head = div()
            .flex_none()
            .h(look.space(42.))
            .pl(px(8.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                icon_button("back to files", "chevron-left", tr!("All files"), cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.desk.look_into(None);
                        this.settle(cx);
                        cx.notify();
                    }),
                ),
            )
            .child(div().flex_1().min_w_0().child(file_name(&file.path, look)))
            .children(page.map(|page| {
                let text = page.text.clone();
                icon_button("copy panel file", "copy", tr!("Copy text"), cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_string()));
                        this.say(tr!("Copied").into(), None, cx);
                    },
                ))
            }))
            .children(adds.map(|path| {
                icon_button("add panel file", "paperclip", tr!("Add to message"), cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.attach(vec![Raw::File(path.clone())], cx);
                    }),
                )
            }))
            .children(shows.map(|path| {
                icon_button("show in folder", "folder", tr!("Show in folder"), cx)
                    .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&path)))
            }));
        let body = match (&file.text, page) {
            (None, _) | (Some(Ok(_)), None) => waits("reads file", cx).into_any_element(),
            (Some(Err(why)), _) => nothing(why.clone(), look).into_any_element(),
            (Some(Ok(_)), Some(page)) if page.len() == 0 => {
                nothing(tr!("This file is empty"), look).into_any_element()
            }
            (Some(Ok(_)), Some(page)) => as_code(div(), look)
                .size_full()
                .child(
                    list(
                        page.state.clone(),
                        cx.processor(|this, ix: usize, _, cx| {
                            let look = theme(cx);
                            match &this.beside.page {
                                Some((_, page)) => div()
                                    .w_full()
                                    .when(ix == 0, |line| line.pt(px(8.)))
                                    .when(ix + 1 == page.len(), |line| line.pb(px(20.)))
                                    .child(page.line(ix, true, px(16.), look))
                                    .into_any_element(),
                                None => div().into_any_element(),
                            }
                        }),
                    )
                    .size_full(),
                )
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(head)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

/// The frame of a line in the tree and among what was found.
fn line(id: SharedString, name: String, look: &Theme) -> gpui::Stateful<Div> {
    let (hover, focus) = (look.hover, look.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .named(name)
        .tab_index(0)
        .w_full()
        .h(look.space(30.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(7.))
        .cursor_pointer()
        .hover(move |row| row.bg(hover))
        .focus_visible(move |style| style.border_1().border_color(focus))
}

fn found_line(ix: usize, path: Option<&String>, cx: &mut Context<Shell>) -> AnyElement {
    let look = theme(cx).clone();
    let Some(path) = path.cloned() else {
        return div()
            .h(look.space(30.))
            .px(px(16.))
            .flex()
            .items_center()
            .text_color(look.text_3)
            .child(tr!("More files match"))
            .into_any_element();
    };
    line(format!("found {ix}").into(), path.clone(), &look)
        .child(icon_at("file", px(15.), look.text_3))
        .child(div().flex_1().min_w_0().child(file_name(&path, &look)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.desk.look_into(Some(&path));
            this.settle(cx);
            cx.notify();
        }))
        .into_any_element()
}

fn leaf_line(ix: usize, leaf: &Leaf, cx: &mut Context<Shell>) -> AnyElement {
    let look = theme(cx).clone();
    let inset = px(16. + 16. * leaf.depth as f32);
    if leaf.more {
        return div()
            .h(look.space(30.))
            .pl(inset)
            .flex()
            .items_center()
            .text_color(look.text_3)
            .child(leaf.name.clone())
            .into_any_element();
    }
    let (path, folder, open) = (leaf.path.clone(), leaf.folder, leaf.open);
    let said = if leaf.changed {
        tr!("{name}, changed", name = leaf.name)
    } else {
        leaf.name.clone()
    };
    line(format!("leaf {ix}").into(), said, &look)
        .pl(inset)
        .when(folder, |row| row.aria_expanded(open))
        .map(|row| {
            // Files stand under the names of folders, not under their arrows.
            let arrow = if open {
                "chevron-down"
            } else {
                "chevron-right"
            };
            row.child(div().flex_none().w(px(13.)).when(folder, |slot| {
                slot.child(icon_at(arrow, px(13.), look.text_3))
            }))
        })
        .child(icon_at(
            if folder { "folder" } else { "file" },
            px(15.),
            look.text_3,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(name_of(&leaf.name).to_owned()),
        )
        .when(leaf.changed, |row| {
            row.child(
                div()
                    .flex_none()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(tr!("Changed")),
            )
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            if folder {
                this.desk.unfold(&path, !open);
            } else {
                this.desk.look_into(Some(&path));
            }
            this.settle(cx);
            cx.notify();
        }))
        .into_any_element()
}
