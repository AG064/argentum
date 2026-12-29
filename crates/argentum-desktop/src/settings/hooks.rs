// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Hooks: the owner's own commands around the agent's work, in the order they run.

use argentum_view::{
    domain::{
        AppCommand,
        hooks::{AgentHook, DEFAULT_HOOK_TIMEOUT_MS, HookPoint},
    },
    forms::Form,
    hooks::{follows, time, tool, when},
};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px, relative};

use super::Settings;
use crate::{kit::Named, theme::theme};

impl Settings {
    pub(super) fn hooks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let adding = self.adding(Form::Hook, tr!("Add a command"), cx);
        let mut sections = vec![self.section("", adding, cx)];
        for point in HookPoint::ALL {
            let hooks = self.known.hooks.iter().filter(|hook| hook.point == point);
            let rows: Vec<AnyElement> = hooks.map(|hook| self.hook(hook, cx)).collect();
            if rows.is_empty() {
                continue;
            }
            let note = follows(point);
            let note = (!note.is_empty()).then(|| {
                div()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(note)
                    .into_any_element()
            });
            sections.push(self.section_with(when(point), note, rows, cx));
        }
        sections
    }

    fn hook(&self, hook: &AgentHook, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let line = SharedString::from(hook.line());
        let limit = (hook.timeout_ms != DEFAULT_HOOK_TIMEOUT_MS)
            .then(|| tr!("At most {time}", time = time(hook.timeout_ms)));
        let about = hook.tool.as_deref().map(|id| tool(id).to_owned());
        let about = [about, limit].into_iter().flatten().collect::<Vec<_>>();
        let gone = hook.clone();
        div()
            .w_full()
            .min_h(look.space(50.))
            .pl(px(16.))
            .pr(px(10.))
            .py(look.space(9.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .id(SharedString::from(format!("hook {}", hook.id)))
                    .named(line.clone())
                    .flex_1()
                    .min_w_0()
                    .font_family(look.mono.clone())
                    .font_weight(look.mono_weight)
                    .text_size(look.size(13.))
                    .line_height(relative(1.45))
                    .child(line.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(about.join(", ")),
            )
            .child(self.bin(
                format!("remove hook {}", hook.id),
                tr!("Remove {line}", line),
                cx,
                move |this, _, cx| {
                    this.remove(
                        tr!("Command removed"),
                        AppCommand::RemoveAgentHook {
                            hook_id: gone.id.clone(),
                        },
                        AppCommand::AddAgentHook { hook: gone.clone() },
                        cx,
                    );
                },
            ))
            .into_any_element()
    }
}
