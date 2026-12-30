// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where the open chat works, under the message box: its folder and its branch. While the
//! chat is new both can be chosen, and a worktree can be brought back or removed later.

use argentum_view::say;
use argentum_view::{
    desk::WorksIn,
    domain::worktrees::{BroughtChanges, MadeWorktree},
    settings::REMOVES_FOLDER,
};

use super::{panel::name_of, side::shown_folder, *};
use crate::kit::{chip, tip};

/// The name without what all branches of worktrees begin with.
pub(super) fn short(branch: &str) -> &str {
    branch
        .strip_prefix("argentum/")
        .or_else(|| branch.strip_prefix("argentum-"))
        .filter(|name| !name.is_empty())
        .unwrap_or(branch)
}

/// What to say about files that came into the project, or went out of it.
fn words(brought: &BroughtChanges) -> String {
    match (brought.files.as_slice(), brought.taken_back) {
        ([], _) => tr!("Nothing new to bring").to_owned(),
        ([file], true) => tr!("{name} taken back", name = name_of(file)),
        ([file], false) => tr!("{name} brought into the project", name = name_of(file)),
        (files, true) => count!(files.len(), "{n} file taken back", "{n} files taken back"),
        (files, false) => count!(
            files.len(),
            "{n} file brought into the project",
            "{n} files brought into the project"
        ),
    }
}

impl Shell {
    /// Says once what came into the project. It can be taken back from there.
    pub(super) fn tell_brought(&mut self, cx: &mut Context<Self>) {
        if let Some(brought) = self.desk.take_brought() {
            let undo = !brought.files.is_empty() && !brought.taken_back;
            let undo = undo.then_some(Undo::Brought(brought.session_id));
            self.say(words(&brought).into(), undo, cx);
        }
    }

    /// The folder. It leads to the others.
    pub(super) fn folder_chip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let project = self.desk.project()?;
        let path = project.workspace_root.display().to_string();
        let name = self.desk.folder_name(&path);
        let open = self.open == Some(Open::Projects);
        Some(
            div()
                .relative()
                .min_w_0()
                .child(
                    chip("folder", Some("folder"), name, None, true, cx)
                        .max_w(px(190.))
                        .aria_description(shown_folder(&path))
                        .aria_expanded(open)
                        .when(!open, |chip| chip.tooltip(tip(shown_folder(&path))))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle(Open::Projects, window, cx);
                        })),
                )
                .when(open, |slot| slot.child(self.over(self.projects(cx)))),
        )
    }

    /// The branch of the project's folder, where there is nothing to choose.
    fn branch(&self, cx: &App) -> Option<Div> {
        let (branch, _) = self.desk.git()?;
        let look = theme(cx);
        let says = self.git_line().unwrap_or_default();
        Some(
            div().min_w_0().child(
                div()
                    .id("branch")
                    .role(Role::Label)
                    .named(says.clone())
                    .max_w(px(200.))
                    .h(look.space(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(look.size(13.))
                    .text_color(look.text_2)
                    .tooltip(tip(says))
                    .child(crate::icons::icon_at("git-branch", px(15.), look.text_3))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(short(branch).to_owned())),
                    ),
            ),
        )
    }

    pub(super) fn place_chip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let shows = self.is_shown("shown.git", cx);
        let Some(place) = self.desk.works_in() else {
            return self.branch(cx).filter(|_| shows);
        };
        let look = theme(cx).clone();
        if place == WorksIn::Making {
            return Some(
                div()
                    .flex_none()
                    .h(look.space(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(look.size(13.))
                    .text_color(look.text_3)
                    .child(live_dot("making worktree", cx))
                    .child(tr!("Making a worktree")),
            );
        }
        let (icon, label, hint) = match &place {
            WorksIn::Worktree(made) => (
                "git-branch",
                short(&made.branch).to_owned(),
                tr!("Works on {branch}", branch = made.branch),
            ),
            WorksIn::Choice { worktree: true } => (
                "git-branch",
                tr!("New worktree").to_owned(),
                tr!("Where this chat works").to_owned(),
            ),
            _ => (
                "git-branch",
                match self.desk.git() {
                    Some((branch, _)) => short(branch).to_owned(),
                    None => tr!("Project folder").to_owned(),
                },
                tr!("Where this chat works").to_owned(),
            ),
        };
        Some(
            div()
                .relative()
                .min_w_0()
                .child(
                    chip("works in", Some(icon), label, None, true, cx)
                        .max_w(px(220.))
                        .aria_description(hint.clone())
                        .tooltip(tip(hint))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle(Open::Place, window, cx);
                        })),
                )
                .when(self.open == Some(Open::Place), |slot| {
                    slot.child(match &place {
                        WorksIn::Worktree(_) if self.removes => {
                            self.over(self.sure_to_remove(cx)).into_any_element()
                        }
                        WorksIn::Worktree(made) => {
                            self.over(self.of_worktree(made, cx)).into_any_element()
                        }
                        WorksIn::Choice { worktree } => {
                            self.over(self.places(*worktree, cx)).into_any_element()
                        }
                        WorksIn::Making => div().into_any_element(),
                    })
                }),
        )
    }

    /// Where a new chat works.
    fn places(&self, now: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let line =
            |worktree: bool, name: &'static str, about: &'static str, cx: &mut Context<Self>| {
                self.radio(name, name, about, worktree == now, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open = None;
                        this.desk.work_in(worktree);
                        this.settle(cx);
                        window.focus(&this.field.focus_handle(cx), cx);
                        cx.notify();
                    }))
            };
        let look = theme(cx).clone();
        let body = div()
            .id("places")
            .role(Role::Menu)
            .w(px(300.))
            .p(px(5.))
            .text_size(look.size(13.5))
            .child(line(
                false,
                tr!("Project folder"),
                tr!("Changes your files"),
                cx,
            ))
            .child(line(
                true,
                tr!("New worktree"),
                tr!("A separate copy on its own branch"),
                cx,
            ))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("places-open", body, cx)
    }

    /// What can be done with the worktree of the open chat.
    fn of_worktree(&self, made: &MadeWorktree, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let line = || div().my(px(5.)).h(px(1.)).bg(look.line);
        let folder = shown_folder(&made.folder.display().to_string());
        let under = match made.away {
            true => tr!("The folder was removed. The next message makes it again").into(),
            false => folder,
        };
        let head = div()
            .px(px(9.))
            .py(px(5.))
            .line_height(relative(1.4))
            .child(div().truncate().child(made.branch.clone()))
            .child(
                div()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(under),
            );
        let there = made.folder.clone();
        let body = div()
            .id("worktree")
            .role(Role::Menu)
            .w(px(300.))
            .p(px(5.))
            .text_size(look.size(13.5))
            .child(head)
            .when(!made.away || made.can_take_back, |menu| menu.child(line()))
            .when(!made.away, |menu| {
                let bring = tr!("Bring changes into the project");
                menu.child(self.choice("bring", "git-merge", bring, cx).on_click(
                    cx.listener(|this, _, _, cx| this.with_worktree(Desk::bring_changes, cx)),
                ))
            })
            .when(made.can_take_back, |menu| {
                let back = tr!("Take the changes back");
                menu.child(
                    self.choice("take back", "undo", back, cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.with_worktree(
                                |desk| {
                                    if let Some(chat) = desk.open() {
                                        desk.take_changes_back(chat);
                                    }
                                },
                                cx,
                            );
                        })),
                )
            })
            .when(!made.away, |menu| {
                menu.child(
                    self.choice("open folder", "folder", tr!("Open the folder"), cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = None;
                            this.show_folder(&there, cx);
                            cx.notify();
                        })),
                )
                .child(line())
                .child(
                    self.choice("remove worktree", "trash", tr!("Remove the folder"), cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.removes = true;
                            cx.notify();
                        })),
                )
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("worktree-open", body, cx)
    }

    pub fn with_worktree(&mut self, act: impl FnOnce(&mut Desk), cx: &mut Context<Self>) {
        self.open = None;
        act(&mut self.desk);
        self.settle(cx);
        cx.notify();
    }

    fn sure_to_remove(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.wants_yes(
            tr!("Remove the folder?").into(),
            say::look(REMOVES_FOLDER),
            ("remove it", tr!("Remove")),
            |this, cx| this.with_worktree(Desk::remove_worktree, cx),
            cx,
        )
    }

    fn show_folder(&self, folder: &std::path::Path, cx: &mut Context<Self>) {
        // The folder of a sample is nowhere.
        if matches!(self.link, Link::Host(_)) {
            cx.open_with_system(folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_is_named_without_its_beginning() {
        assert_eq!(short("argentum/calm-otter"), "calm-otter");
        assert_eq!(short("argentum-calm-otter"), "calm-otter");
        assert_eq!(short("fix-login"), "fix-login");
        assert_eq!(short("argentum/"), "argentum/");
    }

    #[test]
    fn what_was_brought_is_counted() {
        let say = |files: &[&str], taken_back| {
            words(&BroughtChanges {
                session_id: SessionId::nil(),
                files: files.iter().map(|&file| file.to_owned()).collect(),
                taken_back,
            })
        };
        assert_eq!(say(&[], false), "Nothing new to bring");
        assert_eq!(say(&["src/a.rs"], false), "a.rs brought into the project");
        assert_eq!(say(&["a", "b"], true), "2 files taken back");
    }
}
