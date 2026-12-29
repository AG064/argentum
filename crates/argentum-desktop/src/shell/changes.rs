// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was changed: the files of this chat, those that Git lists, and putting a file
//! back to how it was.

use argentum_view::{
    desk::{Back, Earlier},
    domain::{ChangeRecoveryEntry, FileChangeKind, session_work::PutBack},
    panel::Changed,
};

use super::{
    panel::{name_of, nothing, part},
    viewer::{Page, as_code},
    *,
};
use crate::{
    chat::file_name,
    icons::icon_at,
    kit::{button_for, counts, quiet},
    theme::Theme,
};

/// Lines of a difference that are shown in the panel. The rest opens over the window.
const LINES: usize = 240;

/// The changed lines without the names of the files, which stand above them already.
fn only_lines(diff: &str) -> &str {
    match diff.find("@@") {
        Some(at) if at == 0 || diff[..at].ends_with('\n') => &diff[at..],
        _ => diff,
    }
}

/// What Git calls a change, in a word. The usual kind needs none.
fn word_of(status: &str) -> Option<&'static str> {
    match status {
        "A" | "?" => Some(tr!("New")),
        "D" => Some(tr!("Removed")),
        "R" => Some(tr!("Renamed")),
        "U" => Some(tr!("Conflict")),
        _ => None,
    }
}

impl Shell {
    /// Keeps the lines of the opened files ready to be drawn.
    pub(super) fn fill_diffs(&mut self) {
        let side = self.desk.side();
        let files = self.desk.changed_files();
        let own = files
            .iter()
            .filter(|file| self.beside.lines.contains(&file.path))
            .filter_map(|file| {
                let lines = side.lines(file)?.as_ref().ok()?;
                Some((format!("chat {}", file.path), only_lines(lines)))
            });
        let git = self.beside.git.iter().filter_map(|path| {
            let lines = side.git_lines(path)?.as_ref().ok()?;
            Some((format!("git {path}"), only_lines(lines)))
        });
        let mut before = std::mem::take(&mut self.beside.diffs);
        self.beside.diffs = own
            .chain(git)
            .map(|(key, lines)| {
                let page = before
                    .remove(&key)
                    .filter(|page| *page.text == *lines)
                    .unwrap_or_else(|| Page::new("x.diff", lines.into()));
                (key, page)
            })
            .collect();
    }

    pub(super) fn changes_tab(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let files = self.desk.changed_files();
        let own = self.is_shown("shown.changes", cx) && !self.desk.is_home();
        let cut_off = self.cut_off(look, cx);
        let chat = (own && !files.is_empty()).then(|| self.of_chat(&files, look, cx));
        let git = self
            .is_shown("shown.git", cx)
            .then(|| self.of_git(look, cx))
            .flatten();
        let empty = (own && files.is_empty()).then(|| match git {
            Some(_) => div().pt(look.space(18.)).child(
                div()
                    .text_color(look.text_2)
                    .child(tr!("This chat changed no files")),
            ),
            None => nothing(tr!("This chat changed no files"), look),
        });
        let blank = !own && git.is_none();
        div()
            .children(cut_off)
            .children(chat)
            .children(empty)
            .when(blank, |tab| tab.child(nothing(tr!("No changes"), look)))
            .children(git)
            .into_any_element()
    }

    fn of_chat(&self, files: &[Changed], look: &Theme, cx: &mut Context<Self>) -> Div {
        let (added, removed) = files.iter().fold((0u32, 0u32), |(added, removed), file| {
            (
                added.saturating_add(file.added),
                removed.saturating_add(file.removed),
            )
        });
        let can = self.desk.can_put_back();
        let right = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(counts(added, removed, cx))
            .when(files.len() > 1 && can, |row| {
                row.child(
                    quiet("restore all", tr!("Restore all"), cx)
                        .mr(px(-9.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let files = this.desk.changed_files();
                            let earlier =
                                files.iter().map(|file| this.desk.earlier(file)).collect();
                            this.put_back(earlier, cx);
                        })),
                )
            })
            .into_any_element();
        let rows = files
            .iter()
            .enumerate()
            .map(|(ix, file)| self.changed_file(ix, file, can, look, cx))
            .collect::<Vec<_>>();
        part(tr!("This chat"), Some(right), div().children(rows), look)
    }

    /// The line of a file, which opens to what was changed in it.
    fn file_line(
        &self,
        id: SharedString,
        path: &str,
        open: bool,
        word: Option<&'static str>,
        look: &Theme,
    ) -> gpui::Stateful<Div> {
        let (hover, focus) = (look.hover, look.accent_ink);
        div()
            .id(id)
            .role(Role::Button)
            .named(match word {
                Some(word) => format!("{path}, {word}"),
                None => path.to_owned(),
            })
            .aria_expanded(open)
            .tab_index(0)
            .h(look.space(32.))
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(icon_at(
                if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                px(14.),
                look.text_3,
            ))
            .child(div().flex_1().min_w_0().child(file_name(path, look)))
            .children(word.map(|word| {
                div()
                    .flex_none()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(word)
            }))
    }

    fn changed_file(
        &self,
        ix: usize,
        file: &Changed,
        can: bool,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.beside.lines.contains(&file.path);
        let word = match file.kind {
            FileChangeKind::Added => Some(tr!("New")),
            FileChangeKind::Deleted => Some(tr!("Removed")),
            FileChangeKind::Modified => None,
        };
        let opens = file.clone();
        let line = self
            .file_line(
                format!("changed {}", file.path).into(),
                &file.path,
                open,
                word,
                look,
            )
            .child(counts(file.added, file.removed, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.beside.lines.remove(&opens.path) {
                    this.beside.lines.insert(opens.path.clone());
                    this.desk.want_changed(&opens);
                }
                this.settle(cx);
                cx.notify();
            }));
        if !open {
            return div().child(line);
        }
        let lines = self
            .desk
            .side()
            .lines(file)
            .map(|lines| lines.as_ref().err());
        let (back, shows) = (file.clone(), file.path.clone());
        let name = name_of(&file.path).to_owned();
        let gone = file.kind == FileChangeKind::Deleted;
        div()
            .child(line)
            .child(self.lines_of(&format!("chat {}", file.path), &file.path, lines, look, cx))
            .child(
                div()
                    .pt(look.space(8.))
                    .pb(look.space(12.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        button_for(
                            ("restore", ix),
                            tr!("Restore"),
                            tr!("Restore {name}", name),
                            cx,
                        )
                        .when(!can, |button| button.opacity(0.45).cursor_default())
                        .when(can, |button| {
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                let earlier = this.desk.earlier(&back);
                                this.put_back(vec![earlier], cx);
                            }))
                        }),
                    )
                    .when(!gone && self.is_shown("shown.files", cx), |row| {
                        row.child(
                            button_for(
                                ("show file", ix),
                                tr!("Show file"),
                                tr!("Show {name}", name),
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.desk.look_into(Some(&shows));
                                    this.show_panel(Some(argentum_view::panel::Tab::Files), cx);
                                },
                            )),
                        )
                    }),
            )
    }

    /// The changed lines, or why there are none. Nothing is known while they are read.
    fn lines_of(
        &self,
        key: &str,
        path: &str,
        trouble: Option<Option<&String>>,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let frame = || {
            div()
                .w_full()
                .mt(look.space(4.))
                .rounded(look.round(9.))
                .bg(look.code_bg)
                .border_1()
                .border_color(look.line)
                .overflow_hidden()
        };
        let Some(page) = self.beside.diffs.get(key) else {
            return match trouble {
                Some(Some(why)) => div()
                    .px(px(22.))
                    .py(look.space(4.))
                    .text_color(look.text_2)
                    .line_height(relative(1.45))
                    .child(why.clone()),
                _ => div()
                    .py(look.space(10.))
                    .flex()
                    .justify_center()
                    .child(live_dot(SharedString::from(format!("reads {key}")), cx)),
            };
        };
        let count = page.len();
        let more = count > LINES;
        let shown = if more { LINES } else { count };
        let (key, path) = (key.to_owned(), path.to_owned());
        frame()
            .child(
                as_code(div(), look)
                    .text_size(look.size(12.))
                    .py(look.space(7.))
                    .children((0..shown).map(|ix| page.line(ix, false, px(11.), look))),
            )
            .when(more, |frame| {
                frame.child(
                    div().p(px(5.)).border_t_1().border_color(look.line).child(
                        quiet(
                            SharedString::from(format!("all of {key}")),
                            tr!("Show all {count} lines", count),
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let Some(page) = this.beside.diffs.get(&key) else {
                                    return;
                                };
                                let text = page.text.clone();
                                let name = name_of(&path).to_owned();
                                this.view_text(name, "diff", text, window, cx);
                            },
                        )),
                    ),
                )
            })
    }

    /// Writes that the computer or the program cut off. The file may hold work of the
    /// owner now, so nothing is done without them.
    fn cut_off(&self, look: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let all = self.desk.side().cut_off();
        if all.is_empty() {
            return None;
        }
        let can = self.desk.can_put_back();
        let rows = all.iter().enumerate().map(|(ix, one)| {
            let (id, name) = (one.operation_id, name_of(&one.relative_path).to_owned());
            let earlier = earlier_than(one);
            div()
                .min_h(look.space(36.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon("triangle-alert", look.warn))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(file_name(&one.relative_path, look)),
                )
                .child(
                    icon_button(("check write", ix), "refresh", tr!("Check again"), cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.desk.check_cut_off(id);
                            this.settle(cx);
                        }),
                    ),
                )
                .child(
                    button_for(
                        ("restore write", ix),
                        tr!("Restore"),
                        tr!("Restore {name}", name),
                        cx,
                    )
                    .when(!can, |button| button.opacity(0.45).cursor_default())
                    .when(can, |button| {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.put_back(vec![earlier.clone()], cx);
                        }))
                    }),
                )
        });
        Some(part(
            tr!("Interrupted changes"),
            None,
            div().children(rows.collect::<Vec<_>>()),
            look,
        ))
    }

    fn of_git(&self, look: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let files = match self.desk.git_files() {
            Ok(files) => files.to_vec(),
            Err(None) => return None,
            Err(Some(why)) => {
                let why = div()
                    .text_color(look.text_2)
                    .line_height(relative(1.45))
                    .child(why);
                return Some(part(tr!("Git"), None, why, look));
            }
        };
        let branch = self.desk.git().map(|(branch, _)| branch.to_owned());
        let right = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .children(branch.filter(|branch| !branch.is_empty()).map(|branch| {
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon_at("git-branch", px(14.), look.text_3))
                    .child(div().min_w_0().truncate().child(branch))
            }))
            .child(
                icon_button("refresh git", "refresh", tr!("Read again"), cx)
                    .size(look.space(26.))
                    .mr(px(-6.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.desk.look(AppCommand::RefreshGitStatus);
                        for path in this.beside.git.clone() {
                            this.desk.want_git(&path);
                        }
                        this.settle(cx);
                    })),
            )
            .into_any_element();
        let body = if files.is_empty() {
            div()
                .text_color(look.text_2)
                .child(tr!("Everything is committed"))
        } else {
            let rows = files.iter().map(|file| {
                let open = self.beside.git.contains(&file.path);
                let opens = file.path.clone();
                let id = SharedString::from(format!("git {}", file.path));
                let line = self
                    .file_line(id, &file.path, open, word_of(&file.status), look)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.beside.git.remove(&opens) {
                            this.beside.git.insert(opens.clone());
                            this.desk.want_git(&opens);
                        }
                        this.settle(cx);
                        cx.notify();
                    }));
                let lines = open.then(|| {
                    let lines = self.desk.side().git_lines(&file.path);
                    let trouble = lines.map(|lines| lines.as_ref().err());
                    let key = format!("git {}", file.path);
                    self.lines_of(&key, &file.path, trouble, look, cx)
                        .mb(look.space(10.))
                });
                div().child(line).children(lines)
            });
            div().children(rows.collect::<Vec<_>>())
        };
        Some(part(tr!("Not committed"), Some(right), body, look))
    }

    /// Takes back what one run changed, once the owner has seen what that is.
    pub fn restore_run(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(run) = self.desk.entries().get(row).map(|entry| entry.run) {
            let files = self.desk.changed_by(run);
            let files = files.iter().map(|file| self.desk.earlier(file)).collect();
            self.put_back(files, cx);
        }
    }

    /// Opens what one run changed.
    pub fn review(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(run) = self.desk.entries().get(row).map(|entry| entry.run) else {
            return;
        };
        let of_run: Vec<_> = self.desk.changed_by(run);
        self.beside.lines = of_run.into_iter().map(|file| file.path).collect();
        for file in self.desk.changed_files() {
            if self.beside.lines.contains(&file.path) {
                self.desk.want_changed(&file);
            }
        }
        self.show_panel(Some(argentum_view::panel::Tab::Changes), cx);
    }

    pub(super) fn put_back(&mut self, files: Vec<Earlier>, cx: &mut Context<Self>) {
        self.desk.put_back(files);
        self.settle(cx);
        cx.notify();
    }

    /// Asks before files go back, and names every one of them.
    pub(super) fn asks_to_restore(
        &self,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let Some(Back::Asks(files)) = self.desk.side().back() else {
            return None;
        };
        let title = match files.as_slice() {
            [file] => tr!(
                "Restore {name} to before these changes?",
                name = name_of(&file.path)
            ),
            files => count!(
                files.len(),
                "Restore {n} file to before these changes?",
                "Restore {n} files to before these changes?"
            ),
        };
        let (yes, no) = match files.as_slice() {
            [_] => (tr!("Restore file"), tr!("Keep it")),
            _ => (tr!("Restore files"), tr!("Keep them")),
        };
        let rows = files.iter().map(|file| {
            let note = match (&file.what, file.removes, file.later) {
                (_, true, _) => Some(tr!("Will be removed")),
                (PutBack::Interrupted(_), ..) | (_, _, true) => Some(tr!("Later edits go too")),
                _ => None,
            };
            div()
                .min_h(look.space(28.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(div().flex_1().min_w_0().child(file_name(&file.path, look)))
                .children(note.map(|note| {
                    div()
                        .flex_none()
                        .text_size(look.size(12.5))
                        .text_color(look.warn)
                        .child(note)
                }))
        });
        Some(
            div()
                .id("asks to restore")
                .role(Role::Group)
                .named(title.clone())
                .w_full()
                .max_w(look.chat_width)
                .mb(px(10.))
                .p(px(15.))
                .rounded(look.round(14.))
                .bg(look.metal(look.surface))
                .border_1()
                .border_color(look.line_strong)
                .shadow(look.resting())
                .text_size(look.size(13.))
                .child(
                    div()
                        .text_size(look.size(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .id("files to restore")
                        .role(Role::List)
                        .pt(look.space(8.))
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .children(rows),
                )
                .child(
                    div()
                        .pt(look.space(12.))
                        .flex()
                        .gap(px(8.))
                        .child(main_button("restore yes", yes, cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.desk.answer_back(true);
                                this.settle(cx);
                                cx.notify();
                            },
                        )))
                        .child(button("restore no", no, cx).h(look.space(34.)).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.desk.answer_back(false);
                                this.settle(cx);
                                cx.notify();
                            }),
                        )),
                ),
        )
    }
}

fn earlier_than(one: &ChangeRecoveryEntry) -> Earlier {
    Earlier {
        path: one.relative_path.clone(),
        what: PutBack::Interrupted(one.operation_id),
        removes: one.pre_image_digest.is_none(),
        later: false,
    }
}

#[cfg(test)]
mod tests {
    use super::only_lines;

    #[test]
    fn a_difference_starts_at_its_first_lines() {
        let diff = "--- a/x.rs\n+++ b/x.rs\n@@ -1 +1 @@\n-a\n+b @@\n";
        assert_eq!(only_lines(diff), "@@ -1 +1 @@\n-a\n+b @@\n");
        assert_eq!(only_lines("Binary files differ"), "Binary files differ");
        assert_eq!(only_lines("+mail@@x\n"), "+mail@@x\n");
    }
}
