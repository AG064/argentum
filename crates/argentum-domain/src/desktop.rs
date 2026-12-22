// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Data-only identities for the optional first-party desktop-control tools.
//!
//! These types carry no platform authority. A caller-supplied identity is an
//! observation that must be revalidated against the live desktop immediately
//! before any effect. The Windows implementation lives behind the optional
//! `desktop-control` feature and rejects changed, elevated, cloaked,
//! minimized, unfocused or otherwise ineligible targets.

use serde::{Deserialize, Serialize};

pub const MAX_DESKTOP_WINDOWS: u16 = 64;
pub const MAX_DESKTOP_ELEMENTS: u16 = 256;
pub const MAX_DESKTOP_DEPTH: u8 = 8;
pub const MAX_DESKTOP_TEXT_UTF16: usize = 1024;
pub const MAX_DESKTOP_KEYS: u8 = 8;
pub const MAX_DESKTOP_KEY_CHORD_CHARS: usize = 32;
pub const MAX_DESKTOP_NAME_CHARS: usize = 256;
pub const MAX_DESKTOP_CAPTURE_PIXELS: u64 = 8_000_000;
/// Bound on the encoded PNG. Base64 expansion still fits the 64 KiB
/// model-visible tool-result limit with room for metadata.
pub const MAX_DESKTOP_CAPTURE_BYTES: usize = 32 * 1024;
pub const MAX_DESKTOP_INSPECTION_BYTES: usize = 64 * 1024;

/// Screen-pixel window or element rectangle as reported to this process.
/// Negative coordinates are valid; DPI virtualization may apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl DesktopRect {
    pub fn pixel_count(self) -> Option<u64> {
        if self.width <= 0 || self.height <= 0 {
            return None;
        }
        u64::try_from(self.width)
            .ok()?
            .checked_mul(u64::try_from(self.height).ok()?)
    }
}

/// Fresh identity of one top-level window as observed by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopWindowIdentity {
    /// HWND rendered as lowercase hexadecimal (`0x...`) so it survives JSON.
    pub hwnd: String,
    pub process_id: u32,
    pub title: String,
    pub class_name: String,
    pub bounds: DesktopRect,
}

impl DesktopWindowIdentity {
    pub fn hwnd_value(&self) -> Option<isize> {
        let value = self.hwnd.strip_prefix("0x")?;
        isize::from_str_radix(value, 16)
            .ok()
            .filter(|value| *value != 0)
    }
}

/// Fresh identity of one UI Automation element inside an observed window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopElementIdentity {
    /// Child-index path from the window element root. Empty means the root.
    pub tree_path: Vec<u32>,
    pub automation_id: String,
    pub control_type: i32,
    pub class_name: String,
    pub name: String,
    pub bounds: DesktopRect,
}

impl DesktopElementIdentity {
    pub fn path_is_bounded(&self) -> bool {
        self.tree_path.len() <= usize::from(MAX_DESKTOP_DEPTH)
            && self
                .tree_path
                .iter()
                .all(|index| *index < u32::from(MAX_DESKTOP_ELEMENTS))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopTextMode {
    /// Write through the element's UI Automation ValuePattern. No global input.
    #[default]
    Value,
    /// Send bounded Unicode keyboard input to the already focused element.
    Keys,
}

pub const MAX_DESKTOP_STEPS: usize = 32;
pub const MAX_DESKTOP_TARGET_CHARS: usize = 300;

/// What one step of a desktop run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopStepKind {
    /// Activate a control the way a click does, without the pointer.
    Press,
    /// Click a control, drawn text, or a point such as `120,340` counted from
    /// the window's corner. For what cannot be pressed.
    Click,
    /// Replace the text of a field.
    Set,
    /// Turn a check box or switch `on` or `off`.
    Check,
    /// Open a menu, list or tree branch.
    Expand,
    Collapse,
    /// Scroll a control `up`, `down`, `left` or `right` by one page.
    Scroll,
    /// Press key chords, such as `Ctrl+S`, in the foreground window.
    Keys,
    /// Type text as keys in the foreground window.
    Type,
    /// Wait until a control is there.
    Wait,
}

/// One step. `on` names a control the way a look at the window shows it, and
/// may name one that only appears after an earlier step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopStep {
    #[serde(rename = "do")]
    pub kind: DesktopStepKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// The point a click names, such as `120,340` or `at 120,340`.
pub fn click_point(on: &str) -> Option<(i32, i32)> {
    let on = on.trim();
    let (x, y) = on.strip_prefix("at ").unwrap_or(on).split_once(',')?;
    let number = |text: &str| {
        let text = text.trim();
        (!text.is_empty() && text.len() <= 5 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    Some((number(x)?, number(y)?))
}

/// Checks a whole run before anyone is asked to approve it.
pub fn validate_run(window: &str, steps: &[DesktopStep]) -> Result<(), &'static str> {
    if window.trim().is_empty()
        || window.chars().count() > MAX_DESKTOP_NAME_CHARS
        || window.chars().any(char::is_control)
    {
        return Err("name one window by its handle or a part of its title");
    }
    if steps.len() > MAX_DESKTOP_STEPS {
        return Err("a run has at most 32 steps");
    }
    steps.iter().try_for_each(DesktopStep::validate)
}

impl DesktopStep {
    /// Checks the shape of a step before anyone is asked to approve it.
    pub fn validate(&self) -> Result<(), &'static str> {
        use DesktopStepKind as K;
        let on = self.on.as_deref().map(str::trim).unwrap_or("");
        let text = self.text.as_deref().unwrap_or("");
        if on.chars().count() > MAX_DESKTOP_TARGET_CHARS || on.chars().any(char::is_control) {
            return Err("a step names its control in one line of at most 300 characters");
        }
        if on.is_empty() && !matches!(self.kind, K::Keys | K::Type) {
            return Err("this step needs `on`, the name of a control");
        }
        if text.encode_utf16().count() > MAX_DESKTOP_TEXT_UTF16 {
            return Err("the text of a step is at most 1024 characters");
        }
        if text
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\t'))
        {
            return Err("the text of a step contains unsupported control characters");
        }
        match self.kind {
            K::Set if self.text.is_none() => Err("set needs `text`"),
            K::Check if !matches!(text, "on" | "off") => Err("check needs `text`: on or off"),
            K::Scroll if !matches!(text, "up" | "down" | "left" | "right") => {
                Err("scroll needs `text`: up, down, left or right")
            }
            K::Keys | K::Type if text.is_empty() => Err("keys and type need `text`"),
            K::Press | K::Click | K::Expand | K::Collapse | K::Wait if self.text.is_some() => {
                Err("this step takes no `text`")
            }
            _ => Ok(()),
        }
    }

    /// The step in one line, for approvals and results.
    pub fn describe(&self) -> String {
        let name = serde_json::to_value(self.kind)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default();
        let mut line = name;
        if let Some(on) = &self.on {
            line.push(' ');
            line.extend(on.trim().chars().map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            }));
        }
        if let Some(text) = &self.text {
            let length = text.chars().count();
            if length > 200 {
                let start = text.chars().take(200).collect::<String>();
                line.push_str(&format!(": {start:?} and more, {length} characters"));
            } else {
                line.push_str(&format!(": {text:?}"));
            }
        }
        line
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    #[test]
    fn a_step_cannot_look_like_two_in_an_approval() {
        let step: DesktopStep =
            serde_json::from_str(r#"{"do":"press","on":"OK\nwait Nothing"}"#).unwrap();
        assert!(step.validate().is_err());
        assert_eq!(step.describe(), "press OK wait Nothing");
        let step: DesktopStep =
            serde_json::from_str(r#"{"do":"set","on":"Name","text":"a\nb"}"#).unwrap();
        assert!(validate_run("Notepad", std::slice::from_ref(&step)).is_ok());
        assert_eq!(step.describe(), r#"set Name: "a\nb""#);
        assert_eq!(click_point("at 120, 340"), Some((120, 340)));
        for name in ["Save, 3", "-1,4", "1,2,3", "100000,1", ","] {
            assert_eq!(click_point(name), None, "{name}");
        }
        assert!(validate_run("", std::slice::from_ref(&step)).is_err());
        assert!(validate_run("Notepad", &vec![step; 33]).is_err());
    }
}
