// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Presentation preferences for the native shell.
//!
//! This is presentation state only. Nothing here can grant authority, and the
//! same validated [`UiPatch`] path serves the settings page, the CLI, and the
//! agent's `ui_update` tool. Values are bounded and checked for legibility, so a
//! patch from any source cannot make the interface unreadable. Approval prompts
//! use fixed colors of each app and are out of reach of this module.

mod presets;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const UI_PREFERENCES_VERSION: u16 = 1;
pub const DEFAULT_UI_PRESET: &str = "argentum";

pub const UI_FONT_PERCENT_RANGE: (u16, u16) = (80, 140);
pub const UI_RADIUS_PERCENT_RANGE: (u16, u16) = (0, 200);
pub const UI_SIDEBAR_WIDTH_RANGE: (u16, u16) = (200, 420);
pub const UI_PANEL_WIDTH_RANGE: (u16, u16) = (320, 860);
pub const UI_CHAT_WIDTH_RANGE: (u16, u16) = (520, 1200);
const MAX_FONT_NAME_BYTES: usize = 64;
const MAX_COLOR_OVERRIDES: usize = 64;

const MIN_BODY_CONTRAST: f64 = 4.5;
const MIN_QUIET_CONTRAST: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Compact,
    Comfortable,
    Spacious,
}

impl UiDensity {
    pub const fn scale(self) -> f32 {
        match self {
            Self::Compact => 0.86,
            Self::Comfortable => 1.0,
            Self::Spacious => 1.16,
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
            Self::Spacious => "spacious",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiPanelSide {
    Left,
    Right,
}

/// A color token the interface exposes for customization.
pub struct UiColorToken {
    pub id: &'static str,
    pub role: &'static str,
}

pub const UI_COLOR_TOKENS: &[UiColorToken] = &[
    UiColorToken {
        id: "canvas",
        role: "Main window background",
    },
    UiColorToken {
        id: "sidebar",
        role: "Sidebar and status bar background",
    },
    UiColorToken {
        id: "surface",
        role: "Composer and card background",
    },
    UiColorToken {
        id: "raised",
        role: "User message and raised element background",
    },
    UiColorToken {
        id: "overlay",
        role: "Popover and dialog background",
    },
    UiColorToken {
        id: "code-bg",
        role: "Code block and input background",
    },
    UiColorToken {
        id: "hover",
        role: "Hover wash, usually translucent",
    },
    UiColorToken {
        id: "pressed",
        role: "Pressed wash, usually translucent",
    },
    UiColorToken {
        id: "border",
        role: "Default hairline",
    },
    UiColorToken {
        id: "border-strong",
        role: "Emphasized hairline",
    },
    UiColorToken {
        id: "text",
        role: "Primary text",
    },
    UiColorToken {
        id: "text-2",
        role: "Secondary text",
    },
    UiColorToken {
        id: "text-3",
        role: "Quiet text such as hints and timestamps",
    },
    UiColorToken {
        id: "silver",
        role: "Neutral icon and meter highlight",
    },
    UiColorToken {
        id: "accent",
        role: "Primary action and live state",
    },
    UiColorToken {
        id: "accent-hover",
        role: "Primary action hover",
    },
    UiColorToken {
        id: "accent-text",
        role: "Text on the accent color",
    },
    UiColorToken {
        id: "accent-ink",
        role: "Accent used as text or icon on dark surfaces",
    },
    UiColorToken {
        id: "ok",
        role: "Success state",
    },
    UiColorToken {
        id: "warn",
        role: "Warning state",
    },
    UiColorToken {
        id: "danger",
        role: "Error state",
    },
    UiColorToken {
        id: "diff-add-text",
        role: "Added line text",
    },
    UiColorToken {
        id: "diff-add-bg",
        role: "Added line background",
    },
    UiColorToken {
        id: "diff-del-text",
        role: "Removed line text",
    },
    UiColorToken {
        id: "diff-del-bg",
        role: "Removed line background",
    },
];

type PresetColors = &'static [(&'static str, &'static str)];

macro_rules! words {
    ($(#[$about:meta])* $name:ident { $($(#[$each:meta])* $one:ident = $id:literal),+ $(,)? }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name { $($(#[$each])* #[serde(rename = $id)] $one),+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$one),+];

            pub const fn id(self) -> &'static str {
                match self { $(Self::$one => $id),+ }
            }

            pub fn from_id(id: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|one| one.id() == id)
            }
        }
    };
}

words! {
    /// What the panels of the window are made of.
    UiMaterial {
        Solid = "solid",
        /// What floats over other things blurs them.
        Frosted = "frosted",
        /// Every panel is a clear pane that bends what is behind its edge.
        Glass = "glass",
    }
}

words! {
    /// What is behind the panels.
    UiBackdrop {
        Plain = "plain",
        /// Soft fields of color, worked out from the theme.
        Colors = "colors",
        /// The desktop, blurred by Windows 11. Elsewhere it is plain.
        Desktop = "desktop",
    }
}

words! {
    /// How the list of chats and the side panel stand beside the conversation.
    UiPanes {
        /// They lie on the window, and the open chat flows into the conversation.
        Joined = "joined",
        /// As cards of their own.
        Separate = "separate",
    }
}

words! {
    /// How the list of chats is sorted.
    UiChatList {
        /// Under the folder that each chat works in.
        Folder = "folder",
        /// All of them together, the newest first.
        Day = "day",
    }
}

words! {
    /// The language of the window.
    UiLanguage {
        /// The first language of the system that the window speaks.
        System = "system",
        English = "en",
        German = "de",
        Russian = "ru",
    }
}

/// A project of the owner's list with its newest chats, for a list that shows several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectChats {
    pub name: String,
    pub workspace_root: String,
    /// Those that something was written to and that were not put away.
    pub chats: Vec<crate::SessionSummary>,
}

/// How a theme is built, besides its colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiStyle {
    pub material: UiMaterial,
    pub backdrop: UiBackdrop,
    pub panes: UiPanes,
}

pub struct UiPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub detail: &'static str,
    pub colors: PresetColors,
    pub style: UiStyle,
}

const ARGENTUM_COLORS: PresetColors = &[
    ("canvas", "#0B0B0D"),
    ("sidebar", "#111114"),
    ("surface", "#151519"),
    ("raised", "#1A1A1E"),
    ("overlay", "#1E1E23"),
    ("code-bg", "#0E0E11"),
    ("hover", "#FFFFFF0F"),
    ("pressed", "#FFFFFF1A"),
    ("border", "#FFFFFF14"),
    ("border-strong", "#FFFFFF2B"),
    ("text", "#EDEDEF"),
    ("text-2", "#A6A6AD"),
    ("text-3", "#87878F"),
    ("silver", "#C9CCD1"),
    ("accent", "#D2202E"),
    ("accent-hover", "#E8323F"),
    ("accent-text", "#FFFFFF"),
    ("accent-ink", "#F0646E"),
    ("ok", "#8FB996"),
    ("warn", "#D9B36A"),
    ("danger", "#F0646E"),
    ("diff-add-text", "#A9D0AF"),
    ("diff-add-bg", "#8FB9961A"),
    ("diff-del-text", "#F0949B"),
    ("diff-del-bg", "#D2202E1F"),
];

const OBSIDIAN_COLORS: PresetColors = &[
    ("canvas", "#000000"),
    ("sidebar", "#000000"),
    ("surface", "#0C0C0E"),
    ("raised", "#141417"),
    ("overlay", "#17171B"),
    ("code-bg", "#08080A"),
    ("hover", "#FFFFFF0F"),
    ("pressed", "#FFFFFF1A"),
    ("border", "#FFFFFF17"),
    ("border-strong", "#FFFFFF30"),
    ("text", "#EFEFF1"),
    ("text-2", "#A6A6AD"),
    ("text-3", "#818189"),
    ("silver", "#C9CCD1"),
    ("accent", "#D2202E"),
    ("accent-hover", "#E8323F"),
    ("accent-text", "#FFFFFF"),
    ("accent-ink", "#F0646E"),
    ("ok", "#8FB996"),
    ("warn", "#D9B36A"),
    ("danger", "#F0646E"),
    ("diff-add-text", "#A9D0AF"),
    ("diff-add-bg", "#8FB9961A"),
    ("diff-del-text", "#F0949B"),
    ("diff-del-bg", "#D2202E1F"),
];

const GRAPHITE_COLORS: PresetColors = &[
    ("canvas", "#18181B"),
    ("sidebar", "#121214"),
    ("surface", "#222226"),
    ("raised", "#2A2A2F"),
    ("overlay", "#2D2D33"),
    ("code-bg", "#141416"),
    ("hover", "#FFFFFF12"),
    ("pressed", "#FFFFFF21"),
    ("border", "#FFFFFF1A"),
    ("border-strong", "#FFFFFF33"),
    ("text", "#F0F0F2"),
    ("text-2", "#B4B4BB"),
    ("text-3", "#95959D"),
    ("silver", "#D4D6DA"),
    ("accent", "#C91F2C"),
    ("accent-hover", "#DE2F3C"),
    ("accent-text", "#FFFFFF"),
    ("accent-ink", "#F4767F"),
    ("ok", "#9CC4A3"),
    ("warn", "#DFBB75"),
    ("danger", "#F4767F"),
    ("diff-add-text", "#B3D7B9"),
    ("diff-add-bg", "#9CC4A31F"),
    ("diff-del-text", "#F59DA3"),
    ("diff-del-bg", "#C91F2C29"),
];

const EMBER_COLORS: PresetColors = &[
    ("canvas", "#0E0A0A"),
    ("sidebar", "#090606"),
    ("surface", "#181111"),
    ("raised", "#211718"),
    ("overlay", "#261A1B"),
    ("code-bg", "#120C0C"),
    ("hover", "#FFE6E612"),
    ("pressed", "#FFE6E61F"),
    ("border", "#FFE6E617"),
    ("border-strong", "#FFE6E630"),
    ("text", "#F2ECEC"),
    ("text-2", "#B5A9A9"),
    ("text-3", "#908383"),
    ("silver", "#D6CCCC"),
    ("accent", "#E0202C"),
    ("accent-hover", "#F53845"),
    ("accent-text", "#FFFFFF"),
    ("accent-ink", "#FF7A82"),
    ("ok", "#9CBF9B"),
    ("warn", "#E0B56A"),
    ("danger", "#FF7A82"),
    ("diff-add-text", "#B3D0B0"),
    ("diff-add-bg", "#9CBF9B1A"),
    ("diff-del-text", "#FFA0A6"),
    ("diff-del-bg", "#E0202C26"),
];

const SILVER_COLORS: PresetColors = &[
    ("canvas", "#F6F6F7"),
    ("sidebar", "#ECECEE"),
    ("surface", "#FFFFFF"),
    ("raised", "#E7E7EA"),
    ("overlay", "#FFFFFF"),
    ("code-bg", "#F0F0F2"),
    ("hover", "#0000000D"),
    ("pressed", "#00000017"),
    ("border", "#00000017"),
    ("border-strong", "#00000030"),
    ("text", "#17171A"),
    ("text-2", "#55555C"),
    ("text-3", "#66666E"),
    ("silver", "#5A5C62"),
    ("accent", "#C41C29"),
    ("accent-hover", "#AD1722"),
    ("accent-text", "#FFFFFF"),
    ("accent-ink", "#B01824"),
    ("ok", "#2F7D3D"),
    ("warn", "#8A6312"),
    ("danger", "#B01824"),
    ("diff-add-text", "#1F6B2C"),
    ("diff-add-bg", "#2F7D3D1F"),
    ("diff-del-text", "#A0141F"),
    ("diff-del-bg", "#C41C291A"),
];

const fn style(material: UiMaterial, backdrop: UiBackdrop, panes: UiPanes) -> UiStyle {
    UiStyle {
        material,
        backdrop,
        panes,
    }
}

const METAL: UiStyle = style(UiMaterial::Frosted, UiBackdrop::Colors, UiPanes::Joined);
const RAISED: UiStyle = style(UiMaterial::Frosted, UiBackdrop::Plain, UiPanes::Joined);
const FLAT: UiStyle = style(UiMaterial::Solid, UiBackdrop::Plain, UiPanes::Joined);
const GLASS: UiStyle = style(UiMaterial::Glass, UiBackdrop::Colors, UiPanes::Joined);
const MICA: UiStyle = style(UiMaterial::Frosted, UiBackdrop::Desktop, UiPanes::Joined);

pub const UI_PRESETS: &[UiPreset] = &[
    UiPreset {
        id: DEFAULT_UI_PRESET,
        label: "Argentum",
        detail: "Near-black with the logotype's red.",
        colors: ARGENTUM_COLORS,
        style: METAL,
    },
    UiPreset {
        id: "silver",
        label: "Silver",
        detail: "Light theme.",
        colors: SILVER_COLORS,
        style: METAL,
    },
    UiPreset {
        id: "liquid-glass",
        label: "Liquid Glass",
        detail: "Clear panes that bend what is behind them.",
        colors: presets::LIQUID_GLASS,
        style: GLASS,
    },
    UiPreset {
        id: "liquid-glass-light",
        label: "Liquid Glass Light",
        detail: "Clear panes on a bright background.",
        colors: presets::LIQUID_GLASS_LIGHT,
        style: GLASS,
    },
    UiPreset {
        id: "mica",
        label: "Mica",
        detail: "Your desktop shines through.",
        colors: presets::MICA,
        style: MICA,
    },
    UiPreset {
        id: "mica-light",
        label: "Mica Light",
        detail: "Your desktop shines through, light.",
        colors: presets::MICA_LIGHT,
        style: MICA,
    },
    UiPreset {
        id: "obsidian",
        label: "Obsidian",
        detail: "True black for OLED screens.",
        colors: OBSIDIAN_COLORS,
        style: FLAT,
    },
    UiPreset {
        id: "graphite",
        label: "Graphite",
        detail: "Softer dark gray.",
        colors: GRAPHITE_COLORS,
        style: RAISED,
    },
    UiPreset {
        id: "ember",
        label: "Ember",
        detail: "Warm black with a brighter red.",
        colors: EMBER_COLORS,
        style: METAL,
    },
    UiPreset {
        id: "catppuccin-mocha",
        label: "Catppuccin Mocha",
        detail: "Soft dark pastels.",
        colors: presets::CATPPUCCIN_MOCHA,
        style: RAISED,
    },
    UiPreset {
        id: "catppuccin-latte",
        label: "Catppuccin Latte",
        detail: "Soft light pastels.",
        colors: presets::CATPPUCCIN_LATTE,
        style: RAISED,
    },
    UiPreset {
        id: "tokyo-night",
        label: "Tokyo Night",
        detail: "Dark blue with neon.",
        colors: presets::TOKYO_NIGHT,
        style: RAISED,
    },
    UiPreset {
        id: "dracula",
        label: "Dracula",
        detail: "Dark with purple.",
        colors: presets::DRACULA,
        style: RAISED,
    },
    UiPreset {
        id: "nord",
        label: "Nord",
        detail: "Cold blue and gray.",
        colors: presets::NORD,
        style: RAISED,
    },
    UiPreset {
        id: "one-dark",
        label: "One Dark",
        detail: "Balanced dark gray.",
        colors: presets::ONE_DARK,
        style: RAISED,
    },
    UiPreset {
        id: "gruvbox",
        label: "Gruvbox",
        detail: "Warm and retro.",
        colors: presets::GRUVBOX,
        style: RAISED,
    },
    UiPreset {
        id: "rose-pine",
        label: "Ros\u{e9} Pine",
        detail: "Muted and natural.",
        colors: presets::ROSE_PINE,
        style: RAISED,
    },
    UiPreset {
        id: "rose-pine-dawn",
        label: "Ros\u{e9} Pine Dawn",
        detail: "Muted light.",
        colors: presets::ROSE_PINE_DAWN,
        style: RAISED,
    },
    UiPreset {
        id: "everforest",
        label: "Everforest",
        detail: "Quiet green.",
        colors: presets::EVERFOREST,
        style: RAISED,
    },
    UiPreset {
        id: "kanagawa",
        label: "Kanagawa",
        detail: "Ink and waves.",
        colors: presets::KANAGAWA,
        style: RAISED,
    },
    UiPreset {
        id: "solarized-dark",
        label: "Solarized Dark",
        detail: "Deep teal.",
        colors: presets::SOLARIZED_DARK,
        style: RAISED,
    },
    UiPreset {
        id: "solarized-light",
        label: "Solarized Light",
        detail: "Warm paper.",
        colors: presets::SOLARIZED_LIGHT,
        style: RAISED,
    },
    UiPreset {
        id: "github-light",
        label: "GitHub Light",
        detail: "Clean white.",
        colors: presets::GITHUB_LIGHT,
        style: RAISED,
    },
];

/// The persisted appearance document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiPreferences {
    pub thinking: ThinkingMode,
    pub version: u16,
    pub preset: String,
    pub colors: BTreeMap<String, String>,
    pub font_percent: u16,
    pub radius_percent: u16,
    pub density: UiDensity,
    pub font_ui: String,
    pub font_mono: String,
    pub sidebar_width: u16,
    pub panel_width: u16,
    pub chat_width: u16,
    pub panel_side: UiPanelSide,
    pub user_bubbles: bool,
    pub reduced_motion: bool,
    pub first_run_complete: bool,
    /// Only what differs from the theme is stored, so versions that do not know these
    /// can read the rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<UiMaterial>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<UiBackdrop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panes: Option<UiPanes>,
    /// Nothing follows the system.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<UiLanguage>,
    /// Nothing sorts by folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_list: Option<UiChatList>,
}

/// How much reasoning to request from a provider that supports it.
///
/// `Off` turns thinking off. The others are effort levels a model may report as
/// supported. DeepSeek documents `low`, `high` and `max` at
/// <https://api-docs.deepseek.com/api/create-chat-completion>. OpenAI documents
/// `none`, `low`, `medium`, `high`, `xhigh` and `max` for the GPT-5.6 models at
/// <https://developers.openai.com/api/docs/models/gpt-5.6>.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingMode {
    Off,
    Low,
    Medium,
    #[default]
    High,
    Max,
}

impl ThinkingMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Max => "max",
        }
    }

    /// The short name the composer shows.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Max => "Max",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "off" => Some(Self::Off),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    /// An effort level a provider reports for a model. `none` and unknown values
    /// are not effort levels, so they map to nothing.
    pub fn from_effort_level(level: &str) -> Option<Self> {
        match level {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "max" => Some(Self::Max),
            _ => None,
        }
    }

    /// The mode after `self` when the owner taps the composer chip: Off, then each
    /// supported level in order, then Off again. A mode the model does not support
    /// moves to the next one it does.
    pub fn next_for(self, levels: &[Self]) -> Self {
        let mut choices = levels
            .iter()
            .copied()
            .filter(|level| *level != Self::Off)
            .collect::<Vec<_>>();
        choices.sort();
        choices.dedup();
        choices
            .into_iter()
            .find(|level| *level > self)
            .unwrap_or(Self::Off)
    }
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            thinking: ThinkingMode::default(),
            version: UI_PREFERENCES_VERSION,
            preset: DEFAULT_UI_PRESET.to_owned(),
            colors: BTreeMap::new(),
            font_percent: 100,
            radius_percent: 100,
            density: UiDensity::Comfortable,
            font_ui: "Segoe UI Variable".to_owned(),
            font_mono: "Cascadia Mono".to_owned(),
            sidebar_width: 264,
            panel_width: 460,
            chat_width: 760,
            panel_side: UiPanelSide::Right,
            user_bubbles: true,
            reduced_motion: false,
            first_run_complete: false,
            material: None,
            backdrop: None,
            panes: None,
            language: None,
            chat_list: None,
        }
    }
}

/// A partial change. `None` leaves a field alone. A color value of `null` removes
/// that override and returns the token to the preset's value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_percent: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius_percent: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub density: Option<UiDensity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_ui: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_mono: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_width: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_width: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel_side: Option<UiPanelSide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_bubbles: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduced_motion: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_run_complete: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<UiMaterial>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<UiBackdrop>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panes: Option<UiPanes>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<UiLanguage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_list: Option<UiChatList>,
    /// Optional modules to turn on or off, by stable surface ID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, bool>,
    /// A named module set such as `focused`, `standard`, `review`, `trace`, or `full`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module_profile: Option<String>,
    /// Return every appearance value to its default before applying the rest.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum UiPreferencesError {
    #[error("unknown theme preset '{0}'")]
    UnknownPreset(String),
    #[error("unknown color token '{0}'")]
    UnknownToken(String),
    #[error("color for '{0}' must be #RRGGBB or #RRGGBBAA")]
    InvalidColor(String),
    #[error("too many color overrides")]
    TooManyColors,
    #[error("{field} must be between {min} and {max}")]
    OutOfRange {
        field: &'static str,
        min: u16,
        max: u16,
    },
    #[error("font name for {0} must be 1 to 64 printable characters")]
    InvalidFont(&'static str),
    #[error(
        "'{foreground}' on '{background}' has contrast {actual:.2}:1, below the required {required:.1}:1"
    )]
    Illegible {
        foreground: &'static str,
        background: &'static str,
        actual: f64,
        required: f64,
    },
}

/// Parsed sRGB color with alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl UiColor {
    pub fn parse(value: &str) -> Option<Self> {
        let hex = value.strip_prefix('#')?;
        if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).ok();
        Some(Self {
            r: channel(0)?,
            g: channel(2)?,
            b: channel(4)?,
            a: if hex.len() == 8 { channel(6)? } else { 255 },
        })
    }

    fn over(self, base: Self) -> Self {
        let alpha = f64::from(self.a) / 255.0;
        let mix = |top: u8, bottom: u8| {
            (f64::from(top) * alpha + f64::from(bottom) * (1.0 - alpha)).round() as u8
        };
        Self {
            r: mix(self.r, base.r),
            g: mix(self.g, base.g),
            b: mix(self.b, base.b),
            a: 255,
        }
    }

    fn luminance(self) -> f64 {
        let linear = |channel: u8| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// Foreground and background pairs that must stay legible.
const LEGIBILITY_RULES: &[(&str, &str, f64)] = &[
    ("text", "canvas", MIN_BODY_CONTRAST),
    ("text", "sidebar", MIN_BODY_CONTRAST),
    ("text", "surface", MIN_BODY_CONTRAST),
    ("text", "raised", MIN_BODY_CONTRAST),
    ("text", "overlay", MIN_BODY_CONTRAST),
    ("text", "code-bg", MIN_BODY_CONTRAST),
    ("text-2", "canvas", MIN_BODY_CONTRAST),
    ("text-2", "surface", MIN_BODY_CONTRAST),
    ("text-2", "overlay", MIN_BODY_CONTRAST),
    ("text-3", "canvas", MIN_QUIET_CONTRAST),
    ("text-3", "sidebar", MIN_QUIET_CONTRAST),
    ("text-3", "surface", MIN_QUIET_CONTRAST),
    ("accent-text", "accent", MIN_BODY_CONTRAST),
    ("accent", "canvas", MIN_QUIET_CONTRAST),
    ("accent-ink", "canvas", MIN_QUIET_CONTRAST),
    ("danger", "canvas", MIN_QUIET_CONTRAST),
    ("diff-add-text", "canvas", MIN_BODY_CONTRAST),
    ("diff-del-text", "canvas", MIN_BODY_CONTRAST),
];

fn check_range(
    field: &'static str,
    value: u16,
    (min, max): (u16, u16),
) -> Result<(), UiPreferencesError> {
    if value < min || value > max {
        return Err(UiPreferencesError::OutOfRange { field, min, max });
    }
    Ok(())
}

fn check_font(field: &'static str, value: &str) -> Result<(), UiPreferencesError> {
    if value.trim().is_empty()
        || value.len() > MAX_FONT_NAME_BYTES
        || value.chars().any(char::is_control)
    {
        return Err(UiPreferencesError::InvalidFont(field));
    }
    Ok(())
}

impl UiPreferences {
    /// The effective color of each token, preset first and overrides on top.
    fn theme(&self) -> &'static UiPreset {
        UI_PRESETS
            .iter()
            .find(|preset| preset.id == self.preset)
            .unwrap_or(&UI_PRESETS[0])
    }

    /// The style of the theme, with what the owner chose instead.
    pub fn style(&self) -> UiStyle {
        let own = self.theme().style;
        UiStyle {
            material: self.material.unwrap_or(own.material),
            backdrop: self.backdrop.unwrap_or(own.backdrop),
            panes: self.panes.unwrap_or(own.panes),
        }
    }

    pub fn resolved_colors(&self) -> BTreeMap<&'static str, UiColor> {
        let preset = self.theme();
        let mut colors = BTreeMap::new();
        for (token, value) in preset.colors {
            if let Some(color) = UiColor::parse(value) {
                colors.insert(*token, color);
            }
        }
        for token in UI_COLOR_TOKENS {
            if let Some(color) = self.colors.get(token.id).and_then(|v| UiColor::parse(v)) {
                colors.insert(token.id, color);
            }
        }
        colors
    }

    pub fn validate(&self) -> Result<(), UiPreferencesError> {
        if !UI_PRESETS.iter().any(|preset| preset.id == self.preset) {
            return Err(UiPreferencesError::UnknownPreset(self.preset.clone()));
        }
        if self.colors.len() > MAX_COLOR_OVERRIDES {
            return Err(UiPreferencesError::TooManyColors);
        }
        for (token, value) in &self.colors {
            if !UI_COLOR_TOKENS.iter().any(|known| known.id == token) {
                return Err(UiPreferencesError::UnknownToken(token.clone()));
            }
            if UiColor::parse(value).is_none() {
                return Err(UiPreferencesError::InvalidColor(token.clone()));
            }
        }
        check_range("font_percent", self.font_percent, UI_FONT_PERCENT_RANGE)?;
        check_range(
            "radius_percent",
            self.radius_percent,
            UI_RADIUS_PERCENT_RANGE,
        )?;
        check_range("sidebar_width", self.sidebar_width, UI_SIDEBAR_WIDTH_RANGE)?;
        check_range("panel_width", self.panel_width, UI_PANEL_WIDTH_RANGE)?;
        check_range("chat_width", self.chat_width, UI_CHAT_WIDTH_RANGE)?;
        check_font("font_ui", &self.font_ui)?;
        check_font("font_mono", &self.font_mono)?;

        let colors = self.resolved_colors();
        let canvas = colors.get("canvas").copied().unwrap_or(UiColor {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        });
        let solid = |token: &str| colors.get(token).copied().unwrap_or(canvas).over(canvas);
        for (foreground, background, required) in LEGIBILITY_RULES {
            let actual = solid(foreground).contrast(solid(background));
            if actual < *required {
                return Err(UiPreferencesError::Illegible {
                    foreground,
                    background,
                    actual,
                    required: *required,
                });
            }
        }
        Ok(())
    }

    /// Apply a patch. The result is returned only when the whole document is valid,
    /// so a rejected patch changes nothing.
    pub fn with_patch(&self, patch: &UiPatch) -> Result<Self, UiPreferencesError> {
        let mut next = if patch.reset {
            Self {
                first_run_complete: self.first_run_complete,
                // What it says is no part of how it looks.
                language: self.language,
                ..Self::default()
            }
        } else {
            self.clone()
        };
        if let Some(preset) = &patch.preset {
            next.preset = preset.clone();
            // A new preset starts clean, unless this patch also sets overrides.
            next.colors.clear();
            (next.material, next.backdrop, next.panes) = (None, None, None);
        }
        for (token, value) in &patch.colors {
            match value {
                Some(value) => {
                    next.colors.insert(token.clone(), value.clone());
                }
                None => {
                    next.colors.remove(token);
                }
            }
        }
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(if let Some(value) = &patch.$field { next.$field = value.clone(); })*
            };
        }
        take!(
            font_percent,
            radius_percent,
            density,
            font_ui,
            font_mono,
            sidebar_width,
            panel_width,
            chat_width,
            panel_side,
            user_bubbles,
            reduced_motion,
            first_run_complete,
        );
        let own = next.theme().style;
        if let Some(value) = patch.material {
            next.material = (value != own.material).then_some(value);
        }
        if let Some(value) = patch.backdrop {
            next.backdrop = (value != own.backdrop).then_some(value);
        }
        if let Some(value) = patch.panes {
            next.panes = (value != own.panes).then_some(value);
        }
        if let Some(value) = patch.language {
            next.language = (value != UiLanguage::System).then_some(value);
        }
        if let Some(value) = patch.chat_list {
            next.chat_list = (value != UiChatList::Folder).then_some(value);
        }
        next.version = UI_PREFERENCES_VERSION;
        next.validate()?;
        Ok(next)
    }
}

impl UiPatch {
    /// A plain sentence naming what the patch changes, for approval prompts and
    /// notices. Built from validated field names, never from free model text.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.reset {
            parts.push("reset appearance to defaults".to_owned());
        }
        if let Some(profile) = &self.module_profile {
            parts.push(format!("modules to the {profile} set"));
        }
        for (module, enabled) in &self.modules {
            parts.push(format!(
                "{} {module}",
                if *enabled { "turn on" } else { "turn off" }
            ));
        }
        if let Some(preset) = &self.preset {
            parts.push(format!("theme to {preset}"));
        }
        for (token, value) in &self.colors {
            match value {
                Some(value) => parts.push(format!("{token} to {value}")),
                None => parts.push(format!("{token} back to the theme default")),
            }
        }
        if let Some(value) = self.font_percent {
            parts.push(format!("text size to {value}%"));
        }
        if let Some(value) = self.radius_percent {
            parts.push(format!("corner roundness to {value}%"));
        }
        if let Some(value) = self.density {
            parts.push(format!("density to {}", value.id()));
        }
        if let Some(value) = &self.font_ui {
            parts.push(format!("interface font to {value}"));
        }
        if let Some(value) = &self.font_mono {
            parts.push(format!("code font to {value}"));
        }
        if let Some(value) = self.sidebar_width {
            parts.push(format!("sidebar width to {value}px"));
        }
        if let Some(value) = self.panel_width {
            parts.push(format!("panel width to {value}px"));
        }
        if let Some(value) = self.chat_width {
            parts.push(format!("conversation width to {value}px"));
        }
        if let Some(value) = self.panel_side {
            parts.push(
                match value {
                    UiPanelSide::Left => "side panel to the left",
                    UiPanelSide::Right => "side panel to the right",
                }
                .to_owned(),
            );
        }
        if let Some(value) = self.user_bubbles {
            parts.push(format!(
                "message bubbles {}",
                if value { "on" } else { "off" }
            ));
        }
        if let Some(value) = self.reduced_motion {
            parts.push(format!(
                "reduced motion {}",
                if value { "on" } else { "off" }
            ));
        }
        if let Some(value) = self.material {
            parts.push(format!("panels to {}", value.id()));
        }
        if let Some(value) = self.backdrop {
            parts.push(format!("background to {}", value.id()));
        }
        if let Some(value) = self.panes {
            parts.push(format!("panes to {}", value.id()));
        }
        if let Some(value) = self.language {
            let name = match value {
                UiLanguage::System => "that of the system",
                UiLanguage::English => "English",
                UiLanguage::German => "German",
                UiLanguage::Russian => "Russian",
            };
            parts.push(format!("language to {name}"));
        }
        if let Some(value) = self.chat_list {
            parts.push(format!("chat list to {}", value.id()));
        }
        if parts.is_empty() {
            "no change".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiChangeSource {
    User,
    Agent,
}

/// What a provider says is left on the owner's account, as it reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountBalance {
    /// "110.00 USD".
    pub remaining: String,
    /// More the provider said, such as how much of the credit was used.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The amount in the currency's own symbol for a small place: "$12.40".
    /// Several currencies are joined with a middle dot.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short: String,
    /// The full breakdown, one line each: "Total: $110.00", "Granted: $10.00".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
}

/// What kind of allowance window a reading is. The kind gives a window its
/// default name when its source gave none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageWindowKind {
    /// A short rolling window, such as the 5-hour window of a coding plan.
    #[serde(alias = "rolling")]
    Session,
    Weekly,
    Monthly,
    /// Any other allowance, named by its source.
    Other,
}

impl UsageWindowKind {
    /// The window's default name as the owner reads it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Session => "Session",
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
            Self::Other => "Allowance",
        }
    }

    /// A short tag that fits under a small ring: "Se", "Wk", "Mo" or "Al".
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Session => "Se",
            Self::Weekly => "Wk",
            Self::Monthly => "Mo",
            Self::Other => "Al",
        }
    }
}

/// The most characters a source may give a window label.
pub const MAX_USAGE_LABEL_CHARS: usize = 40;

/// One allowance window, as its source reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWindow {
    pub kind: UsageWindowKind,
    /// The window's name, such as "5-hour". Empty means the kind's own name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// A tag for under a small ring, such as "5h". Empty means one made from
    /// the label, or the kind's own tag when there is no label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short_label: String,
    /// Share of the allowance used, 0 to 100.
    pub percent: u8,
    /// True when the service says requests are being refused until the reset.
    pub limited: bool,
    /// Unix seconds when the window resets, when the service said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at_unix_seconds: Option<u64>,
}

impl UsageWindow {
    /// A window named by its kind.
    pub fn new(kind: UsageWindowKind, percent: u8) -> Self {
        Self {
            kind,
            label: String::new(),
            short_label: String::new(),
            percent,
            limited: false,
            resets_at_unix_seconds: None,
        }
    }

    /// A window with its own name and tag.
    pub fn named(mut self, label: &str, short_label: &str) -> Self {
        self.label = label.to_owned();
        self.short_label = short_label.to_owned();
        self
    }

    /// The window's name: "5-hour", "Weekly" or the source's own label.
    pub fn name(&self) -> String {
        if self.label.is_empty() {
            self.kind.label().to_owned()
        } else {
            self.label.clone()
        }
    }

    /// The tag under a small ring. Without a given tag, a label of one word
    /// gives its first three letters and a longer one gives its initials.
    pub fn short_name(&self) -> String {
        if !self.short_label.is_empty() {
            return self.short_label.clone();
        }
        if self.label.is_empty() {
            return self.kind.short_label().to_owned();
        }
        let words = self.label.split_whitespace().collect::<Vec<_>>();
        if words.len() > 1 {
            words
                .iter()
                .filter_map(|word| word.chars().next())
                .take(3)
                .collect::<String>()
                .to_uppercase()
        } else {
            self.label.chars().take(3).collect()
        }
    }

    /// "21d", "2d 4h", "3h", "3h 20m", "12m" or "under a minute" until the reset, read at
    /// `now_unix_seconds`. `None` when the service gave no reset time. A reset
    /// already passed reads "now".
    pub fn resets_in_text(&self, now_unix_seconds: u64) -> Option<String> {
        let seconds = self
            .resets_at_unix_seconds?
            .saturating_sub(now_unix_seconds);
        let (days, hours, minutes) = (
            seconds / 86_400,
            seconds % 86_400 / 3_600,
            seconds % 3_600 / 60,
        );
        Some(if self.resets_at_unix_seconds? <= now_unix_seconds {
            "now".to_owned()
        } else if days > 0 && hours == 0 {
            format!("{days}d")
        } else if days > 0 {
            format!("{days}d {hours}h")
        } else if hours > 0 && minutes == 0 {
            format!("{hours}h")
        } else if hours > 0 {
            format!("{hours}h {minutes}m")
        } else if minutes > 0 {
            format!("{minutes}m")
        } else {
            "under a minute".to_owned()
        })
    }

    /// What the window says without its name: "40% used, resets in 2d 4h" or
    /// "limit reached, resets in 3h 20m".
    pub fn detail(&self, now_unix_seconds: u64) -> String {
        let reset = self
            .resets_in_text(now_unix_seconds)
            .map(|text| format!(", resets in {text}"))
            .unwrap_or_default();
        if self.limited {
            format!("limit reached{reset}")
        } else {
            format!("{}% used{reset}", self.percent)
        }
    }

    /// One line: "Weekly 40% used, resets in 2d 4h" or "Monthly limit reached, resets in 3h 20m".
    pub fn summary(&self, now_unix_seconds: u64) -> String {
        format!("{} {}", self.name(), self.detail(now_unix_seconds))
    }
}

/// What one usage source reported: allowance windows, an account balance, or
/// both. Every provider and every custom source answers in this one shape.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageReport {
    /// The windows in the order the source gave them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<UsageWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<AccountBalance>,
}

impl UsageReport {
    /// True when there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
            && self
                .balance
                .as_ref()
                .is_none_or(|balance| balance.short.is_empty())
    }

    /// The windows on one short line for a status line, joined by a middle dot:
    /// "5h 42%", "wk 18%", "mo 6%".
    /// A window that refuses requests reads "limit" in place of its share.
    /// Empty when the service reported no windows.
    pub fn compact(&self) -> String {
        self.windows
            .iter()
            .map(|window| {
                let tag = window.short_name().to_lowercase();
                if window.limited {
                    format!("{tag} limit")
                } else {
                    format!("{tag} {}%", window.percent)
                }
            })
            .collect::<Vec<_>>()
            .join(" \u{b7} ")
    }
}

/// One rate-limit window a provider reported in its reply headers. Only what
/// the reply carried is set; nothing is estimated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimitWindow {
    /// The most the provider allows in the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// What is left in the window when the reply was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining: Option<u64>,
    /// Unix seconds when the window resets, when the reply said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at_unix_seconds: Option<u64>,
}

/// The rate limits a provider reported in its most recent reply, with the
/// time that reply arrived. Read from headers the owner already receives;
/// kept in memory only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderRateLimits {
    /// Requests allowed per window, as the provider counts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requests: Option<RateLimitWindow>,
    /// Tokens allowed per window, as the provider counts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<RateLimitWindow>,
    /// Unix seconds when the reply carrying these values arrived.
    pub observed_at_unix_seconds: u64,
}

impl ProviderRateLimits {
    /// The limits as one line for the owner, read at `now_unix_seconds`.
    pub fn summary(&self, now_unix_seconds: u64) -> String {
        let mut parts = Vec::new();
        if let Some(window) = &self.requests {
            parts.push(rate_window_summary("Requests", window, now_unix_seconds));
        }
        if let Some(window) = &self.tokens {
            parts.push(rate_window_summary("Tokens", window, now_unix_seconds));
        }
        let age = now_unix_seconds.saturating_sub(self.observed_at_unix_seconds);
        parts.push(format!("from the last reply, {} ago", rate_duration(age)));
        parts.join(". ")
    }
}

fn rate_window_summary(name: &str, window: &RateLimitWindow, now_unix_seconds: u64) -> String {
    let left = match (window.remaining, window.limit) {
        (Some(remaining), Some(limit)) => format!("{remaining} of {limit} left"),
        (Some(remaining), None) => format!("{remaining} left"),
        (None, Some(limit)) => format!("limit {limit}"),
        (None, None) => "no count".to_owned(),
    };
    let reset = match window.resets_at_unix_seconds {
        Some(at) if at > now_unix_seconds => {
            format!(", resets in {}", rate_duration(at - now_unix_seconds))
        }
        Some(_) => ", reset time passed".to_owned(),
        None => String::new(),
    };
    format!("{name}: {left}{reset}")
}

/// A short duration such as "45 s", "3 min" or "2 h 5 min".
fn rate_duration(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds} s")
    } else if seconds < 3_600 {
        format!("{} min", seconds / 60)
    } else {
        format!("{} h {} min", seconds / 3_600, (seconds % 3_600) / 60)
    }
}

/// Token totals reported by one provider profile in this project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderUsageRow {
    pub profile_id: String,
    pub turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Every token reported for this profile, compaction included.
    pub total_tokens: u64,
    /// The part of `total_tokens` that context compaction used.
    #[serde(default)]
    pub compaction_tokens: u64,
    /// Tokens reported since the start of this calendar month (UTC).
    #[serde(default)]
    pub month_tokens: u64,
    /// The owner's monthly token limit for this profile, if one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_limit: Option<u64>,
    /// The provider's own rate limits from its most recent reply, when this
    /// process has received one from the profile's endpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limits: Option<ProviderRateLimits>,
}

/// Reported tokens for one UTC day and model in this workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDayRow {
    pub day: String,
    pub model: String,
    pub turns: u64,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
}

/// One project this database knows, for switching and for usage across projects.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectOverview {
    pub name: String,
    pub workspace_root: String,
    pub sessions: u64,
    /// Unix seconds of the latest session activity, if any.
    pub last_activity: Option<i64>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitViewState {
    Ready,
    /// The project's authority policy does not allow an external process.
    Blocked,
    NotRepository,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileStatus {
    pub path: String,
    /// One letter: M, A, D, R, ?, or U.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusSnapshot {
    pub state: GitViewState,
    pub message: String,
    pub branch: String,
    pub files: Vec<GitFileStatus>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffSnapshot {
    pub state: GitViewState,
    pub message: String,
    pub path: String,
    pub diff: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserBlockKind {
    Heading1,
    Heading2,
    Heading3,
    Paragraph,
    ListItem,
    Quote,
    Code,
    Rule,
}

/// One block of a page as reader text. `markdown` carries escaped inline
/// formatting and absolute http(s) links only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserBlock {
    pub kind: BrowserBlockKind,
    pub markdown: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserPageState {
    Ready,
    Blocked,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserPage {
    pub state: BrowserPageState,
    pub message: String,
    pub url: String,
    /// The address as it was asked for. The page may have moved from there.
    #[serde(default)]
    pub asked: String,
    pub title: String,
    pub blocks: Vec<BrowserBlock>,
    pub truncated: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thinking_modes_cycle_through_the_levels_a_model_supports() {
        use ThinkingMode::{High, Low, Max, Off};
        let deepseek = [Low, High, Max];
        assert_eq!(Off.next_for(&deepseek), Low);
        assert_eq!(Low.next_for(&deepseek), High);
        assert_eq!(High.next_for(&deepseek), Max);
        assert_eq!(Max.next_for(&deepseek), Off);
        let narrow = [Max, High, High];
        assert_eq!(Off.next_for(&narrow), High);
        assert_eq!(Low.next_for(&narrow), High);
        assert_eq!(Max.next_for(&narrow), Off);
        assert_eq!(High.next_for(&[]), Off);
        let openai = [Low, ThinkingMode::Medium, High, Max];
        assert_eq!(Low.next_for(&openai), ThinkingMode::Medium);
        assert_eq!(ThinkingMode::Medium.next_for(&deepseek), High);
        for mode in [Off, Low, ThinkingMode::Medium, High, Max] {
            assert_eq!(ThinkingMode::from_id(mode.id()), Some(mode));
            assert_eq!(
                serde_json::to_value(mode).unwrap(),
                serde_json::json!(mode.id())
            );
        }
        assert_eq!(ThinkingMode::from_effort_level("low"), Some(Low));
        assert_eq!(
            ThinkingMode::from_effort_level("medium"),
            Some(ThinkingMode::Medium)
        );
        assert_eq!(ThinkingMode::from_effort_level("xhigh"), None);
        assert_eq!(ThinkingMode::from_effort_level("none"), None);
        assert_eq!(ThinkingMode::from_effort_level("off"), None);
        assert_eq!(High.label(), "High");
    }

    #[test]
    fn usage_windows_read_short_and_long() {
        let window = |kind, percent, limited, resets_in: Option<u64>| {
            let mut window = UsageWindow::new(kind, percent);
            if kind == UsageWindowKind::Session {
                window = window.named("5-hour", "5h");
            }
            window.limited = limited;
            window.resets_at_unix_seconds = resets_in.map(|seconds| 1_000 + seconds);
            window
        };
        let usage = UsageReport {
            windows: vec![
                window(UsageWindowKind::Session, 42, false, Some(2 * 3600 + 600)),
                window(
                    UsageWindowKind::Weekly,
                    18,
                    false,
                    Some(4 * 86_400 + 3 * 3600),
                ),
                window(UsageWindowKind::Monthly, 6, false, None),
            ],
            balance: None,
        };
        assert_eq!(usage.windows[0].name(), "5-hour");
        assert_eq!(usage.windows[0].short_name(), "5h");
        assert_eq!(usage.windows[1].name(), "Weekly");
        assert_eq!(usage.windows[1].short_name(), "Wk");
        assert_eq!(usage.windows[0].detail(1_000), "42% used, resets in 2h 10m");
        assert_eq!(
            usage.windows[1].summary(1_000),
            "Weekly 18% used, resets in 4d 3h"
        );
        assert_eq!(usage.windows[2].detail(1_000), "6% used");
        let monthly = window(UsageWindowKind::Monthly, 6, false, Some(21 * 86_400));
        assert_eq!(monthly.detail(1_000), "6% used, resets in 21d");
        let hourly = window(UsageWindowKind::Session, 6, false, Some(3 * 3600));
        assert_eq!(hourly.detail(1_000), "6% used, resets in 3h");
        assert_eq!(usage.compact(), "5h 42% \u{b7} wk 18% \u{b7} mo 6%");
        let blocked = UsageReport {
            windows: vec![window(UsageWindowKind::Weekly, 100, true, Some(60))],
            balance: None,
        };
        assert_eq!(blocked.compact(), "wk limit");
        assert_eq!(
            blocked.windows[0].detail(1_000),
            "limit reached, resets in 1m"
        );
        assert_eq!(UsageReport::default().compact(), "");
        assert!(UsageReport::default().is_empty());
        assert!(!usage.is_empty());
    }

    #[test]
    fn a_source_label_gives_a_window_its_name_and_a_short_tag() {
        let named = |label: &str| UsageWindow::new(UsageWindowKind::Other, 5).named(label, "");
        assert_eq!(named("Token pass").name(), "Token pass");
        assert_eq!(named("Token pass").short_name(), "TP");
        assert_eq!(named("Credits").short_name(), "Cre");
        assert_eq!(named("Build minutes left").short_name(), "BML");
        assert_eq!(
            UsageWindow::new(UsageWindowKind::Other, 5).name(),
            "Allowance"
        );
        // The old wire name of the 5-hour kind still reads.
        let kind: UsageWindowKind = serde_json::from_str("\"rolling\"").unwrap();
        assert_eq!(kind, UsageWindowKind::Session);
    }

    #[test]
    fn a_style_is_stored_only_where_it_differs_from_the_theme() {
        let start = UiPreferences::default();
        assert_eq!(start.style().material, UiMaterial::Frosted);
        let glass = UiPatch {
            material: Some(UiMaterial::Glass),
            ..UiPatch::default()
        };
        let own = start.with_patch(&glass).expect("a style");
        assert_eq!(own.style().material, UiMaterial::Glass);
        assert!(serde_json::to_string(&own).expect("text").contains("glass"));
        assert_eq!(glass.describe(), "panels to glass");
        // Back to what the theme has, nothing is stored that older versions refuse.
        let back = UiPatch {
            material: Some(UiMaterial::Frosted),
            ..UiPatch::default()
        };
        let back = own.with_patch(&back).expect("a style");
        assert_eq!(back, start);
        assert!(!serde_json::to_string(&back)
            .expect("text")
            .contains("material"));
        // Another theme brings its own style.
        let theme = UiPatch {
            preset: Some("obsidian".into()),
            ..UiPatch::default()
        };
        let theme = own.with_patch(&theme).expect("a theme");
        assert_eq!(theme.style().material, UiMaterial::Solid);
        assert_eq!(theme.style().panes, UiPanes::Joined);
    }

    #[test]
    fn every_preset_is_complete_and_legible() {
        for preset in UI_PRESETS {
            assert_eq!(preset.colors.len(), UI_COLOR_TOKENS.len(), "{}", preset.id);
            for token in UI_COLOR_TOKENS {
                assert!(
                    preset.colors.iter().any(|(id, _)| *id == token.id),
                    "{} is missing {}",
                    preset.id,
                    token.id
                );
            }
            let preferences = UiPreferences {
                preset: preset.id.to_owned(),
                ..UiPreferences::default()
            };
            preferences
                .validate()
                .unwrap_or_else(|error| panic!("{}: {error}", preset.id));
        }
    }

    #[test]
    fn invisible_text_is_rejected_and_changes_nothing() {
        let current = UiPreferences::default();
        let patch = UiPatch {
            colors: BTreeMap::from([("text".to_owned(), Some("#0B0B0D".to_owned()))]),
            ..UiPatch::default()
        };
        assert!(matches!(
            current.with_patch(&patch),
            Err(UiPreferencesError::Illegible {
                foreground: "text",
                ..
            })
        ));
        assert_eq!(current, UiPreferences::default());
    }

    #[test]
    fn translucent_text_cannot_slip_past_the_contrast_check() {
        let patch = UiPatch {
            colors: BTreeMap::from([("text".to_owned(), Some("#FFFFFF08".to_owned()))]),
            ..UiPatch::default()
        };
        assert!(UiPreferences::default().with_patch(&patch).is_err());
    }

    #[test]
    fn unknown_tokens_and_bad_values_are_rejected() {
        let current = UiPreferences::default();
        let unknown = UiPatch {
            colors: BTreeMap::from([("approval".to_owned(), Some("#000000".to_owned()))]),
            ..UiPatch::default()
        };
        assert!(matches!(
            current.with_patch(&unknown),
            Err(UiPreferencesError::UnknownToken(_))
        ));
        let bad_color = UiPatch {
            colors: BTreeMap::from([("accent".to_owned(), Some("red".to_owned()))]),
            ..UiPatch::default()
        };
        assert!(matches!(
            current.with_patch(&bad_color),
            Err(UiPreferencesError::InvalidColor(_))
        ));
        let small = UiPatch {
            font_percent: Some(10),
            ..UiPatch::default()
        };
        assert!(matches!(
            current.with_patch(&small),
            Err(UiPreferencesError::OutOfRange { .. })
        ));
        let font = UiPatch {
            font_ui: Some("bad\nfont".to_owned()),
            ..UiPatch::default()
        };
        assert!(matches!(
            current.with_patch(&font),
            Err(UiPreferencesError::InvalidFont(_))
        ));
    }

    #[test]
    fn a_new_preset_clears_overrides_and_null_removes_one() {
        let themed = UiPreferences::default()
            .with_patch(&UiPatch {
                colors: BTreeMap::from([("accent".to_owned(), Some("#E0202C".to_owned()))]),
                ..UiPatch::default()
            })
            .expect("override");
        assert_eq!(themed.colors.len(), 1);
        let removed = themed
            .with_patch(&UiPatch {
                colors: BTreeMap::from([("accent".to_owned(), None)]),
                ..UiPatch::default()
            })
            .expect("remove");
        assert!(removed.colors.is_empty());
        let switched = themed
            .with_patch(&UiPatch {
                preset: Some("graphite".to_owned()),
                ..UiPatch::default()
            })
            .expect("preset");
        assert!(switched.colors.is_empty());
    }

    #[test]
    fn reset_keeps_first_run_state() {
        let done = UiPreferences {
            first_run_complete: true,
            font_percent: 130,
            ..UiPreferences::default()
        };
        let reset = done
            .with_patch(&UiPatch {
                reset: true,
                ..UiPatch::default()
            })
            .expect("reset");
        assert_eq!(reset.font_percent, 100);
        assert!(reset.first_run_complete);
    }

    #[test]
    fn a_chat_list_is_kept_until_it_is_the_usual_one_again() {
        let usual = UiPreferences::default();
        let choose = |chat_list| UiPatch {
            chat_list: Some(chat_list),
            ..UiPatch::default()
        };
        assert_eq!(choose(UiChatList::Day).describe(), "chat list to day");
        let by_day = usual.with_patch(&choose(UiChatList::Day)).unwrap();
        let stored = serde_json::to_value(&by_day).unwrap();
        assert_eq!(stored["chat_list"], "day");
        let back = by_day.with_patch(&choose(UiChatList::Folder)).unwrap();
        assert_eq!(back, usual);
        // What an older version can still read.
        let stored = serde_json::to_value(&back).unwrap();
        assert!(stored.get("chat_list").is_none());
    }

    #[test]
    fn a_language_is_kept_until_the_system_decides_again() {
        let usual = UiPreferences::default();
        let stored = serde_json::to_value(&usual).unwrap();
        // What an older version wrote, and what it can still read.
        assert!(stored.get("language").is_none());
        assert_eq!(
            serde_json::from_value::<UiPreferences>(stored).unwrap(),
            usual
        );

        let choose = |language| UiPatch {
            language: Some(language),
            ..UiPatch::default()
        };
        assert_eq!(choose(UiLanguage::German).describe(), "language to German");
        let german = usual.with_patch(&choose(UiLanguage::German)).unwrap();
        let stored = serde_json::to_value(&german).unwrap();
        assert_eq!(stored["language"], "de");
        assert_eq!(
            serde_json::from_value::<UiPreferences>(stored).unwrap(),
            german
        );

        // Another look is no other language.
        let reset = UiPatch {
            reset: true,
            ..UiPatch::default()
        };
        let reset = german.with_patch(&reset).unwrap();
        assert_eq!(reset.language, Some(UiLanguage::German));
        assert_eq!(
            german.with_patch(&choose(UiLanguage::System)).unwrap(),
            usual
        );
    }

    #[test]
    fn patch_description_names_changes_without_free_text() {
        let patch = UiPatch {
            preset: Some("ember".to_owned()),
            font_percent: Some(110),
            ..UiPatch::default()
        };
        assert_eq!(patch.describe(), "theme to ember, text size to 110%");
        assert_eq!(UiPatch::default().describe(), "no change");
    }

    #[test]
    fn unknown_patch_fields_are_rejected_at_the_wire() {
        let error = serde_json::from_str::<UiPatch>(r#"{"authority":"grant"}"#);
        assert!(error.is_err());
    }
}
