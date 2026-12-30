// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Every setting, once. The settings pages, their search, the CLI, Android and the
//! agent read this list, so a setting has one name, one range and one owner.
//!
//! The list says who may change what. It grants nothing: the runtime checks each
//! change again.

use std::collections::{BTreeMap, BTreeSet};

use argentum_domain::{helpers::HELPERS_CAPABILITY, UI_PANEL_WIDTH_RANGE, UI_SIDEBAR_WIDTH_RANGE};

use crate::{
    market::ENGINE,
    say::{self, Language, Said},
    words::{rank, terms},
};
use argentum_domain::{
    run_budget::{
        DEFAULT_COMPACT_PERCENT, DEFAULT_MAX_SECONDS, DEFAULT_MAX_TOKENS, MAX_COMPACT_PERCENT,
        MAX_MAX_SECONDS, MAX_MAX_TOKENS, MIN_COMPACT_PERCENT, MIN_MAX_SECONDS, MIN_MAX_TOKENS,
    },
    tool_limits::{
        READ_LINES_MAX, READ_LINES_MIN, SEARCH_FILES_MAX, SEARCH_FILES_MIN, WRITE_BYTES_MAX,
        WRITE_BYTES_MIN,
    },
    usage_settings::{StatusBarItem, UsageSettings, MAX_CURRENCY_CHARS},
    UiBackdrop, UiChatList, UiDensity, UiLanguage, UiMaterial, UiPanelSide, UiPanes, UiPatch,
    UiPreferences, UiPreset, UI_CHAT_WIDTH_RANGE, UI_FONT_PERCENT_RANGE, UI_PRESETS,
    UI_RADIUS_PERCENT_RANGE,
};

/// A page, or a page inside one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    General,
    Appearance,
    Models,
    Agent,
    Permissions,
    Usage,
    Devices,
    Projects,
    BringIn,
    Changes,
    Diagnostics,
    About,
    YourTheme,
    Shown,
    Widgets,
    Provider,
    AddProvider,
    LocalModels,
    Instructions,
    Memory,
    Corrections,
    Checks,
    Hooks,
    Voice,
    Tools,
    Approvals,
    Sources,
    Prices,
    ToolLimits,
}

impl Place {
    /// The pages of the first level, in order.
    pub const PAGES: [Self; 7] = [
        Self::General,
        Self::Appearance,
        Self::Models,
        Self::Agent,
        Self::Permissions,
        Self::Usage,
        Self::Devices,
    ];

    pub const INSIDE: [Self; 22] = [
        Self::Projects,
        Self::BringIn,
        Self::Changes,
        Self::Diagnostics,
        Self::About,
        Self::YourTheme,
        Self::Shown,
        Self::Widgets,
        Self::Provider,
        Self::AddProvider,
        Self::LocalModels,
        Self::Instructions,
        Self::Memory,
        Self::Corrections,
        Self::Checks,
        Self::Hooks,
        Self::Voice,
        Self::Tools,
        Self::Approvals,
        Self::Sources,
        Self::Prices,
        Self::ToolLimits,
    ];

    pub fn label(self) -> &'static str {
        self.name().now()
    }

    const fn name(self) -> Said {
        Said::new(match self {
            Self::General => said!("General"),
            Self::Appearance => said!("Appearance"),
            Self::Models => said!("Models"),
            Self::Agent => said!("Agent"),
            Self::Permissions => said!("Permissions"),
            Self::Usage => said!("Usage and limits"),
            Self::Devices => said!("Devices"),
            Self::Projects => said!("Projects"),
            Self::BringIn => said!("Bring in from another app"),
            Self::Changes => said!("Recent changes"),
            Self::Diagnostics => said!("Diagnostics"),
            Self::About => said!("About"),
            Self::YourTheme => said!("Your theme"),
            Self::Shown => said!("What is shown"),
            Self::Widgets => said!("Widgets"),
            Self::Provider => said!("Provider"),
            Self::AddProvider => said!("Add a provider"),
            Self::LocalModels => said!("Local models"),
            Self::Instructions => said!("Instructions"),
            Self::Memory => said!("Memory"),
            Self::Corrections => said!("Corrections"),
            Self::Checks => said!("Checks"),
            Self::Hooks => said!("Hooks"),
            Self::Voice => said!("Voice"),
            Self::Tools => said!("Every tool"),
            Self::Approvals => said!("Always allowed"),
            Self::Sources => said!("Usage sources"),
            Self::Prices => said!("Prices"),
            Self::ToolLimits => said!("Tool limits"),
        })
    }

    pub const fn parent(self) -> Option<Self> {
        match self {
            Self::General
            | Self::Appearance
            | Self::Models
            | Self::Agent
            | Self::Permissions
            | Self::Usage
            | Self::Devices => None,
            Self::Projects | Self::BringIn | Self::Changes | Self::Diagnostics | Self::About => {
                Some(Self::General)
            }
            Self::YourTheme | Self::Shown | Self::Widgets => Some(Self::Appearance),
            Self::Provider | Self::AddProvider | Self::LocalModels => Some(Self::Models),
            Self::Instructions
            | Self::Memory
            | Self::Corrections
            | Self::Checks
            | Self::Hooks
            | Self::Voice => Some(Self::Agent),
            Self::Tools | Self::Approvals => Some(Self::Permissions),
            Self::Sources | Self::Prices | Self::ToolLimits => Some(Self::Usage),
        }
    }

    /// The module a page belongs to. The page is there while the module is on.
    pub fn module(self) -> Option<&'static str> {
        match self {
            Self::Voice => Some("module.read-aloud"),
            Self::LocalModels => Some(ENGINE),
            Self::Corrections => Some("module.learn-corrections"),
            Self::Widgets => Some(crate::desk::widgets::WIDGETS),
            Self::Hooks => Some(crate::hooks::HOOKS),
            _ => None,
        }
    }

    /// The page of the first level this belongs to.
    pub const fn page(self) -> Self {
        match self.parent() {
            Some(page) => page,
            None => self,
        }
    }

    /// Other words people look for.
    pub const fn words(self) -> Said {
        Said::new(match self {
            Self::General => said!("updates version start"),
            Self::Appearance => said!("theme look colors colours dark light"),
            Self::Models => said!("provider ai llm"),
            Self::Agent => said!("behaviour skills"),
            Self::Permissions => said!("approvals security access mode"),
            Self::Usage => said!("cost money tokens budget spend"),
            Self::Devices => said!("phone android remote pair"),
            Self::Projects => said!("folder workspace directory open"),
            Self::BringIn => said!("import claude code codex opencode mcp skills"),
            Self::Changes => said!("undo history who changed"),
            Self::Diagnostics => said!("logs startup export session problem"),
            Self::About => said!("version licence license notices source"),
            Self::YourTheme => said!("colour color accent background custom"),
            Self::Shown => said!("hide show panels status bar plan modules layout"),
            Self::Widgets => said!("cards sidebar figures numbers charts agent made"),
            Self::Provider => said!("key address context balance"),
            Self::AddProvider => said!("api key openai anthropic gemini mistral custom endpoint"),
            Self::LocalModels => said!("llama.cpp gguf gpu offline hugging face engine"),
            Self::Instructions => said!("agents.md rules prompt"),
            Self::Memory => said!("notes remember facts"),
            Self::Corrections => said!("learn mistakes"),
            Self::Checks => said!("tests clippy verification verify evidence"),
            Self::Hooks => said!("own commands scripts before after tool format lint automation"),
            Self::Voice => said!("speak read aloud listen speech speed pitch"),
            Self::Tools => said!("files commands network git switch off"),
            Self::Approvals => said!("revoke standing remembered grants"),
            Self::Sources => said!("limits quota address team gateway"),
            Self::Prices => said!("cost per million tokens"),
            Self::ToolLimits => said!("lines read write search files size"),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Pixels,
    Tokens,
    Minutes,
    Lines,
    Files,
    /// How many of something, without a word for it.
    Count,
    Kilobytes,
    /// Steps up and down from normal.
    Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Switch,
    /// One of a few, always the same: the stored word and what people read.
    Choice(&'static [(&'static str, &'static str)]),
    Amount {
        min: i64,
        max: i64,
        step: i64,
        unit: Unit,
        /// What "no number" means, such as "From the model".
        empty: Option<&'static str>,
    },
    /// One of what this computer or the provider has, such as a font or a model.
    Pick {
        empty: Option<&'static str>,
    },
    Text {
        example: &'static str,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    On(bool),
    Amount(Option<i64>),
    /// A stored word, a name or an address. Empty when nothing is chosen.
    Is(String),
}

impl Value {
    pub fn is(word: &str) -> Self {
        Self::Is(word.to_owned())
    }

    pub fn on(&self) -> bool {
        matches!(self, Self::On(true))
    }

    pub fn word(&self) -> &str {
        match self {
            Self::Is(word) => word,
            _ => "",
        }
    }

    pub fn amount(&self) -> Option<i64> {
        match self {
            Self::Amount(amount) => *amount,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// The owner, or the agent after the approval its mode asks for.
    Agent,
    /// Only the owner.
    Owner,
}

/// Where a value counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Computer,
    Project,
}

#[derive(Clone, Copy, Debug)]
pub struct Setting {
    pub id: &'static str,
    pub place: Place,
    pub group: Said,
    pub label: Said,
    /// Other words people look for.
    pub words: Said,
    /// Only where a wrong choice costs money or sends data out.
    pub note: Said,
    pub kind: Kind,
    pub who: Who,
    pub reach: Reach,
    /// Shown only while this is on: another switch of the list, or a module.
    pub needs: Option<&'static str>,
}

const fn setting(
    id: &'static str,
    place: Place,
    group: &'static str,
    label: &'static str,
    words: &'static str,
    kind: Kind,
) -> Setting {
    Setting {
        id,
        place,
        group: Said::new(group),
        label: Said::new(label),
        words: Said::new(words),
        note: Said::new(""),
        kind,
        who: Who::Agent,
        reach: Reach::Computer,
        needs: None,
    }
}

impl Setting {
    const fn note(self, note: &'static str) -> Self {
        Self {
            note: Said::new(note),
            ..self
        }
    }

    const fn owner(self) -> Self {
        Self {
            who: Who::Owner,
            ..self
        }
    }

    const fn project(self) -> Self {
        Self {
            reach: Reach::Project,
            ..self
        }
    }

    const fn needs(self, id: &'static str) -> Self {
        Self {
            needs: Some(id),
            ..self
        }
    }
}

const fn amount(min: i64, max: i64, step: i64, unit: Unit) -> Kind {
    Kind::Amount {
        min,
        max,
        step,
        unit,
        empty: None,
    }
}

const fn from_model(min: i64, max: i64, step: i64, unit: Unit) -> Kind {
    Kind::Amount {
        min,
        max,
        step,
        unit,
        empty: Some(said!("From the model")),
    }
}

const SAME: Kind = Kind::Pick {
    empty: Some("Same as chat"),
};
const PICK: Kind = Kind::Pick { empty: None };
const LEVELS: Kind = Kind::Choice(&[
    ("off", "Off"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("max", "Max"),
]);
const LOCAL: &str = ENGINE;
const BAR: &str = "shown.status-bar";
const SW: Kind = Kind::Switch;

/// The project is in a Git repository.
pub const GIT: &str = "project.git";
/// What the text says under the question whether a worktree goes.
pub const REMOVES_FOLDER: &str = said!("The branch and its changes stay. Files that Git ignores, such as installed packages, are deleted.");

use Place::{
    Agent, Appearance, Devices, General, LocalModels, Models, Projects, Shown, ToolLimits, Usage,
    Voice,
};

pub const SETTINGS: &[Setting] = &[
    // General
    setting(
        "look.language",
        General,
        "",
        "Language",
        // Whoever cannot read the language that is chosen searches in another.
        "translation english deutsch sprache russian \u{440}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439} \u{44f}\u{437}\u{44b}\u{43a}",
        Kind::Choice(&[
            ("system", "System"),
            ("en", Language::English.own_name()),
            ("de", Language::German.own_name()),
            ("ru", Language::Russian.own_name()),
        ]),
    ),
    // Appearance
    setting(
        "look.theme",
        Appearance,
        "Theme",
        "Theme",
        "dark light colors colours",
        Kind::Choice(&[
            ("argentum", "Argentum"),
            ("silver", "Silver"),
            ("liquid-glass", "Liquid Glass"),
            ("liquid-glass-light", "Liquid Glass Light"),
            ("mica", "Mica"),
            ("mica-light", "Mica Light"),
            ("obsidian", "Obsidian"),
            ("graphite", "Graphite"),
            ("ember", "Ember"),
            ("catppuccin-mocha", "Catppuccin Mocha"),
            ("catppuccin-latte", "Catppuccin Latte"),
            ("tokyo-night", "Tokyo Night"),
            ("dracula", "Dracula"),
            ("nord", "Nord"),
            ("one-dark", "One Dark"),
            ("gruvbox", "Gruvbox"),
            ("rose-pine", "Ros\u{e9} Pine"),
            ("rose-pine-dawn", "Ros\u{e9} Pine Dawn"),
            ("everforest", "Everforest"),
            ("kanagawa", "Kanagawa"),
            ("solarized-dark", "Solarized Dark"),
            ("solarized-light", "Solarized Light"),
            ("github-light", "GitHub Light"),
        ]),
    ),
    // Only our renderer for Windows can blur, so elsewhere this would do nothing.
    #[cfg(windows)]
    setting(
        "look.panels",
        Appearance,
        "Style",
        "Panels",
        "material glass frosted blur transparent",
        Kind::Choice(&[
            ("solid", "Solid"),
            ("frosted", "Frosted"),
            ("glass", "Glass"),
        ]),
    ),
    setting(
        "look.background",
        Appearance,
        "Style",
        "Background",
        "backdrop wallpaper mica desktop gradient",
        Kind::Choice(&[
            ("plain", "Plain"),
            ("colors", "Colors"),
            #[cfg(windows)]
            ("desktop", "Desktop"),
        ]),
    ),
    setting(
        "look.panes",
        Appearance,
        "Style",
        "Sidebar and side panel",
        "floating cards edge layout",
        Kind::Choice(&[("joined", "Joined"), ("separate", "Separate")]),
    ),
    setting(
        "look.text-size",
        Appearance,
        "Text and space",
        "Text size",
        "font bigger smaller zoom",
        amount(
            UI_FONT_PERCENT_RANGE.0 as i64,
            UI_FONT_PERCENT_RANGE.1 as i64,
            5,
            Unit::Percent,
        ),
    ),
    setting(
        "look.density",
        Appearance,
        "Text and space",
        "Density",
        "spacing compact",
        Kind::Choice(&[
            ("compact", "Compact"),
            ("comfortable", "Comfortable"),
            ("spacious", "Spacious"),
        ]),
    ),
    setting(
        "look.corners",
        Appearance,
        "Text and space",
        "Corners",
        "round radius square",
        amount(
            UI_RADIUS_PERCENT_RANGE.0 as i64,
            UI_RADIUS_PERCENT_RANGE.1 as i64,
            10,
            Unit::Percent,
        ),
    ),
    setting(
        "look.chat-width",
        Appearance,
        "Text and space",
        "Chat width",
        "conversation wide narrow",
        amount(
            UI_CHAT_WIDTH_RANGE.0 as i64,
            UI_CHAT_WIDTH_RANGE.1 as i64,
            20,
            Unit::Pixels,
        ),
    ),
    setting("look.font", Appearance, "Fonts", "Text", "typeface", PICK),
    setting(
        "look.code-font",
        Appearance,
        "Fonts",
        "Code",
        "typeface monospace mono",
        PICK,
    ),
    setting(
        "look.chats",
        Appearance,
        "Layout",
        "Chat list",
        "sidebar sessions sort group folder project day",
        Kind::Choice(&[("folder", "By folder"), ("day", "By day")]),
    ),
    setting(
        "look.side-panel",
        Appearance,
        "Layout",
        "Side panel",
        "position",
        Kind::Choice(&[("left", "Left"), ("right", "Right")]),
    ),
    setting(
        "look.bubbles",
        Appearance,
        "Layout",
        "Filled message bubbles",
        "background own messages",
        SW,
    ),
    setting(
        "look.calm",
        Appearance,
        "Layout",
        "Reduce motion",
        "animation accessibility",
        SW,
    ),
    // What is shown
    setting(
        "shown.sessions",
        Shown,
        "Chat",
        "Chat list",
        "sessions sidebar",
        SW,
    ),
    setting(
        "shown.command-palette",
        Shown,
        "Chat",
        "Search and commands",
        "palette ctrl k",
        SW,
    ),
    setting(
        "shown.reasoning",
        Shown,
        "Chat",
        "Thinking and steps",
        "reasoning work",
        SW,
    ),
    setting(
        "shown.context-meter",
        Shown,
        "Chat",
        "Context ring",
        "meter tokens left",
        SW,
    ),
    setting("shown.goal", Shown, "Chat", "Goal", "target", SW),
    setting("shown.plan", Shown, "Side panel", "Plan", "stages", SW),
    setting(
        "shown.activity",
        Shown,
        "Side panel",
        "Work",
        "activity live",
        SW,
    ),
    setting(
        "shown.changes",
        Shown,
        "Side panel",
        "Changed files",
        "diff review restore",
        SW,
    ),
    setting(
        "shown.git",
        Shown,
        "Side panel",
        "Git changes",
        "diff status",
        SW,
    ),
    setting("shown.files", Shown, "Side panel", "Files", "browse", SW),
    setting(
        "shown.usage",
        Shown,
        "Side panel",
        "Usage",
        "tokens cost",
        SW,
    ),
    setting(
        "shown.requests",
        Shown,
        "Side panel",
        "Model requests",
        "context sent",
        SW,
    ),
    setting(
        "shown.trajectory",
        Shown,
        "Side panel",
        "Session record",
        "trajectory history",
        SW,
    ),
    setting(BAR, Shown, "Status bar", "Status bar", "bottom", SW),
    setting(
        "bar.context_left",
        Shown,
        "Status bar",
        "Context left",
        "",
        SW,
    )
    .needs(BAR),
    setting("bar.cost", Shown, "Status bar", "Chat cost", "money", SW).needs(BAR),
    setting(
        "bar.limits",
        Shown,
        "Status bar",
        "Provider limits",
        "quota",
        SW,
    )
    .needs(BAR),
    setting("bar.cache_hits", Shown, "Status bar", "Cache hits", "", SW).needs(BAR),
    // Models
    setting(
        "models.chat",
        Models,
        "For each task",
        "Chat",
        "default model",
        PICK,
    )
    .project(),
    setting(
        "models.thinking",
        Models,
        "For each task",
        "Thinking",
        "reasoning effort level",
        LEVELS,
    ),
    setting(
        "models.plans",
        Models,
        "For each task",
        "Plans",
        "plan first planner",
        SAME,
    )
    .owner()
    .project(),
    setting(
        "models.helpers",
        Models,
        "For each task",
        "Helpers",
        "subagents model delegate",
        SAME,
    )
    .owner()
    .project()
    .needs(HELPERS_CAPABILITY),
    setting(
        "models.helpers-at-once",
        Models,
        "For each task",
        "Helpers at the same time",
        "subagents parallel side by side",
        Kind::Choice(&[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")]),
    )
    .owner()
    .project()
    .needs(HELPERS_CAPABILITY),
    setting(
        "models.planning",
        Models,
        "For each task",
        "First request",
        "tier planning",
        SAME,
    )
    .project(),
    setting(
        "models.editing",
        Models,
        "For each task",
        "Later requests",
        "tier editing work",
        SAME,
    )
    .project(),
    setting(
        "models.summaries",
        Models,
        "For each task",
        "Summaries",
        "tier compaction",
        SAME,
    )
    .project(),
    setting(
        "models.titles",
        Models,
        "For each task",
        "Chat names",
        "tier titles",
        SAME,
    )
    .project()
    .needs("models.name-chats"),
    setting(
        "models.name-chats",
        Models,
        "Chats",
        "Name chats with a model",
        "titles automatic",
        SW,
    )
    .note("One extra request for each chat")
    .project(),
    setting(
        "models.recaps",
        Models,
        "Chats",
        "Recap after time away",
        "summary catch up come back where it stands",
        Kind::Choice(&[
            ("0", "Off"),
            ("1", "1 hour"),
            ("4", "4 hours"),
            ("24", "1 day"),
        ]),
    )
    .note("One extra request each time"),
    setting(
        "models.images",
        Models,
        "Chats",
        "Other models that read images",
        "vision pictures",
        Kind::Text {
            example: "model-a, model-b",
        },
    )
    .project()
    .needs("module.images"),
    // Its page has the models with a value of their own after it.
    setting(
        "models.compact",
        Models,
        "Chats",
        "Summarize older messages at",
        "compact context window full long",
        amount(
            MIN_COMPACT_PERCENT as i64,
            MAX_COMPACT_PERCENT as i64,
            5,
            Unit::Percent,
        ),
    )
    .note("How much of the context is used")
    .project(),
    // Local models
    setting(
        "local.preset",
        LocalModels,
        "Engine",
        "Graphics memory",
        "gpu cpu vram preset",
        Kind::Choice(&[
            ("", "Automatic"),
            ("cpu-only", "Processor only"),
            ("gpu-8gb", "8 GB"),
            ("gpu-12-16gb", "12 to 16 GB"),
            ("gpu-24gb-plus", "24 GB or more"),
        ]),
    )
    .project()
    .needs(LOCAL),
    setting(
        "local.kv-cache",
        LocalModels,
        "Fine tuning",
        "Context cache",
        "kv quantized",
        Kind::Choice(&[("", "Automatic"), ("f16", "Full"), ("q8_0", "Smaller")]),
    )
    .project()
    .needs(LOCAL),
    setting(
        "local.flash-attention",
        LocalModels,
        "Fine tuning",
        "Flash attention",
        "speed",
        Kind::Choice(&[("", "Automatic"), ("on", "On"), ("off", "Off")]),
    )
    .project()
    .needs(LOCAL),
    setting(
        "local.temperature",
        LocalModels,
        "Fine tuning",
        "Temperature",
        "sampler random",
        Kind::Text {
            example: "From the model",
        },
    )
    .project()
    .needs(LOCAL),
    setting(
        "local.top-p",
        LocalModels,
        "Fine tuning",
        "Top P",
        "sampler",
        Kind::Text {
            example: "From the model",
        },
    )
    .project()
    .needs(LOCAL),
    setting(
        "local.top-k",
        LocalModels,
        "Fine tuning",
        "Top K",
        "sampler",
        Kind::Text {
            example: "From the model",
        },
    )
    .project()
    .needs(LOCAL),
    setting(
        "local.repeat-penalty",
        LocalModels,
        "Fine tuning",
        "Repeat penalty",
        "sampler",
        Kind::Text {
            example: "From the model",
        },
    )
    .project()
    .needs(LOCAL),
    // Agent
    setting(
        "web.search-address",
        Agent,
        "Web",
        "Search server",
        "searxng web search address",
        Kind::Text {
            example: "https://search.example.com",
        },
    )
    .note("Receives the words that are searched for")
    .owner()
    .project()
    .needs("module.web-search/searxng"),
    setting(
        "web.local-addresses",
        Agent,
        "Web",
        "Reach local addresses",
        "loopback private network dev server",
        SW,
    )
    .owner()
    .project()
    .needs("module.web-fetch"),
    // Voice
    setting(
        "voice.name",
        Voice,
        "Speaking",
        "Voice",
        "warden titan speech",
        PICK,
    )
    .project()
    .needs("module.read-aloud"),
    setting(
        "voice.speed",
        Voice,
        "Speaking",
        "Speed",
        "faster slower",
        amount(-10, 10, 1, Unit::Step),
    )
    .project()
    .needs("module.read-aloud"),
    setting(
        "voice.pitch",
        Voice,
        "Speaking",
        "Pitch",
        "higher lower",
        amount(-10, 10, 1, Unit::Step),
    )
    .project()
    .needs("module.read-aloud"),
    setting(
        "voice.every-reply",
        Voice,
        "Speaking",
        "Read every reply",
        "aloud automatic",
        SW,
    )
    .project()
    .needs("module.read-aloud"),
    // Usage and limits
    setting(
        "usage.run-tokens",
        Usage,
        "A run stops at",
        "Tokens",
        "budget limit maximum",
        amount(
            MIN_MAX_TOKENS as i64,
            MAX_MAX_TOKENS as i64,
            1_000_000,
            Unit::Tokens,
        ),
    )
    .owner()
    .project(),
    setting(
        "usage.run-minutes",
        Usage,
        "A run stops at",
        "Time",
        "minutes hours budget limit maximum",
        amount(
            (MIN_MAX_SECONDS / 60) as i64,
            (MAX_MAX_SECONDS / 60) as i64,
            30,
            Unit::Minutes,
        ),
    )
    .owner()
    .project(),
    setting(
        "usage.currency",
        Usage,
        "Costs",
        "Currency",
        "dollar euro money",
        Kind::Text { example: "$" },
    ),
    setting(
        "usage.refresh",
        Usage,
        "Costs",
        "Read provider limits",
        "refresh quota",
        Kind::Choice(&[
            ("0", "After a run"),
            ("5", "5 min"),
            ("15", "15 min"),
            ("60", "1 h"),
        ]),
    ),
    setting(
        "tools.read-lines",
        ToolLimits,
        "",
        "Lines in one read",
        "file",
        from_model(
            READ_LINES_MIN as i64,
            READ_LINES_MAX as i64,
            200,
            Unit::Lines,
        ),
    )
    .owner(),
    setting(
        "tools.search-files",
        ToolLimits,
        "",
        "Files in one search",
        "",
        from_model(
            SEARCH_FILES_MIN as i64,
            SEARCH_FILES_MAX as i64,
            4_096,
            Unit::Files,
        ),
    )
    .owner(),
    setting(
        "tools.write-kilobytes",
        ToolLimits,
        "",
        "Size of one write",
        "bytes",
        from_model(
            (WRITE_BYTES_MIN / 1024) as i64,
            (WRITE_BYTES_MAX / 1024) as i64,
            64,
            Unit::Kilobytes,
        ),
    )
    .owner(),
    // Projects
    setting(
        "projects.new-chats",
        Projects,
        "Worktrees",
        "New chats work in",
        "git worktree branch copy folder parallel separate",
        Kind::Choice(&[("project", "Project folder"), ("worktree", "New worktree")]),
    )
    .owner()
    .project()
    .needs(GIT),
    // Devices
    setting(
        "devices.remote",
        Devices,
        "",
        "Let paired devices control Argentum",
        "phone remote",
        SW,
    )
    .owner(),
];

pub fn find(id: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|setting| setting.id == id)
}

impl Setting {
    pub fn default(&self) -> Value {
        let amount = |value: i64| Value::Amount(Some(value));
        match self.id {
            "models.thinking" => Value::is("high"),
            "models.chat" => Value::is(""),
            "models.recaps" => Value::is("4"),
            "models.helpers-at-once" => Value::is("3"),
            "projects.new-chats" => Value::is("project"),
            "models.compact" => amount(i64::from(DEFAULT_COMPACT_PERCENT)),
            "usage.run-tokens" => amount(DEFAULT_MAX_TOKENS as i64),
            "usage.run-minutes" => amount((DEFAULT_MAX_SECONDS / 60) as i64),
            "usage.currency" => Value::is("$"),
            "usage.refresh" => Value::is("15"),
            "voice.speed" | "voice.pitch" => amount(0),
            // The set a new project starts with has everything but the status bar.
            id if id.starts_with("shown.") => Value::On(id != BAR),
            id if id.starts_with("bar.") => {
                let item = id.strip_prefix("bar.").and_then(StatusBarItem::from_id);
                let first = UsageSettings::default().status_bar;
                Value::On(item.is_some_and(|item| first.contains(&item)))
            }
            id if id.starts_with("look.") => read_look(&UiPreferences::default(), id),
            _ => match self.kind {
                Kind::Switch => Value::On(false),
                Kind::Amount { .. } => Value::Amount(None),
                Kind::Choice(_) | Kind::Pick { .. } | Kind::Text { .. } => Value::is(""),
            },
        }
    }

    /// Fonts have a recommended one. Its name is not always among those a system
    /// lists, so it needs an entry of its own to go back to.
    pub fn is_font(&self) -> bool {
        matches!(self.id, "look.font" | "look.code-font")
    }

    /// Whether its values are models, each written as "provider/model".
    pub fn is_model(&self) -> bool {
        self.id.starts_with("models.") && matches!(self.kind, Kind::Pick { .. })
    }

    /// Whether a value fits this setting.
    pub fn takes(&self, value: &Value) -> Result<(), Refused> {
        match (self.kind, value) {
            (Kind::Switch, Value::On(_)) => Ok(()),
            (Kind::Choice(choices), Value::Is(word)) => choices
                .iter()
                .any(|(known, _)| known == word)
                .then_some(())
                .ok_or(Refused::NotAChoice),
            (Kind::Amount { empty: Some(_), .. }, Value::Amount(None)) => Ok(()),
            (Kind::Amount { min, max, .. }, Value::Amount(Some(amount))) => (min..=max)
                .contains(amount)
                .then_some(())
                .ok_or(Refused::OutOfRange { min, max }),
            // It stands in front of every amount, so there is always one, and a short one.
            (Kind::Text { .. }, Value::Is(text)) if self.id == "usage.currency" => {
                let fits = (1..=MAX_CURRENCY_CHARS).contains(&text.chars().count());
                (fits && !text.chars().any(char::is_control))
                    .then_some(())
                    .ok_or(Refused::Letters {
                        min: 1,
                        max: MAX_CURRENCY_CHARS,
                    })
            }
            (Kind::Pick { .. } | Kind::Text { .. }, Value::Is(text)) => {
                (text.chars().count() <= 300 && !text.chars().any(char::is_control))
                    .then_some(())
                    .ok_or(Refused::NotAChoice)
            }
            _ => Err(Refused::NotAChoice),
        }
    }

    /// A value in words, as rows and the list of changes show it.
    pub fn show(&self, value: &Value) -> String {
        if self.is_font() && *value == self.default() {
            return tr!("Recommended").to_owned();
        }
        match (self.kind, value) {
            (_, Value::On(on)) => if *on { tr!("On") } else { tr!("Off") }.to_owned(),
            (Kind::Choice(choices), Value::Is(word)) => {
                choices.iter().find(|(known, _)| known == word).map_or_else(
                    || word.clone(),
                    |(_, label)| match self.id {
                        // "Silver" is one theme in every language.
                        "look.theme" => (*label).to_owned(),
                        _ => say::look(label).to_owned(),
                    },
                )
            }
            (Kind::Pick { empty }, Value::Is(name)) if name.is_empty() => {
                empty.map_or(tr!("None"), say::text).to_owned()
            }
            (Kind::Text { example }, Value::Is(text)) if text.is_empty() => {
                if example.starts_with("From") {
                    say::text(example)
                } else {
                    tr!("None")
                }
                .to_owned()
            }
            (_, Value::Is(name)) => name.clone(),
            (Kind::Amount { empty, .. }, Value::Amount(None)) => {
                empty.map_or("", say::text).to_owned()
            }
            (Kind::Amount { unit, .. }, Value::Amount(Some(amount))) => unit.show(*amount),
            (_, Value::Amount(amount)) => amount.map_or_else(String::new, |n| n.to_string()),
        }
    }

    /// Reads what was typed as an amount: "2M", "10 000", "1.5 h", "85%". Nothing at
    /// all is the empty value where there is one.
    pub fn read(&self, typed: &str) -> Result<Value, Refused> {
        let Kind::Amount { unit, empty, .. } = self.kind else {
            let value = Value::Is(typed.trim().to_owned());
            return self.takes(&value).map(|()| value);
        };
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() && empty.is_some() {
            return Ok(Value::Amount(None));
        }
        let value = Value::Amount(Some(unit.read(&typed).ok_or(Refused::NotANumber)?));
        self.takes(&value).map(|()| value)
    }
}

/// 12,500: digits in groups of three.
pub fn grouped(number: i64) -> String {
    let digits = say::whole(number.unsigned_abs());
    if number < 0 {
        return format!("\u{2212}{digits}");
    }
    digits
}

impl Unit {
    pub fn show(self, amount: i64) -> String {
        match self {
            Self::Percent => format!("{amount}%"),
            Self::Pixels => tr!("{amount} px", amount),
            Self::Tokens if amount >= 1_000_000 && amount % 100_000 == 0 => {
                let (whole, part) = (amount / 1_000_000, amount % 1_000_000 / 100_000);
                if part == 0 {
                    tr!("{amount} million", amount = grouped(whole))
                } else {
                    tr!(
                        "{amount} million",
                        amount = say::tenth(whole as u64, part as u64)
                    )
                }
            }
            Self::Tokens => grouped(amount),
            Self::Minutes => match (amount / 1440, amount % 1440 / 60, amount % 60) {
                (0, 0, minutes) => tr!("{minutes} min", minutes),
                (0, hours, 0) => tr!("{hours} h", hours),
                (0, hours, minutes) => tr!("{hours} h {minutes} min", hours, minutes),
                (days, 0, 0) => tr!("{days} d", days),
                (days, hours, _) => tr!("{days} d {hours} h", days, hours),
            },
            Self::Lines | Self::Files | Self::Count => grouped(amount),
            Self::Kilobytes if amount >= 1024 && amount % 1024 == 0 => {
                tr!("{amount} MB", amount = amount / 1024)
            }
            Self::Kilobytes => tr!("{amount} KB", amount),
            Self::Step if amount == 0 => tr!("Normal").to_owned(),
            Self::Step if amount > 0 => format!("+{amount}"),
            Self::Step => format!("\u{2212}{}", -amount),
        }
    }

    /// What was typed, for example "32k", "32,768" or "1 million".
    pub fn read(self, typed: &str) -> Option<i64> {
        let negative = typed.starts_with(['-', '\u{2212}']);
        let typed = typed.trim_start_matches(['-', '\u{2212}', '+']);
        let digits: String = typed
            .chars()
            .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '\u{a0}'))
            .collect();
        let unit = typed[digits.len()..].trim().trim_end_matches('.');
        // A comma before three digits groups them. Before one or two it is a point.
        let mut number = digits.replace([' ', '\u{a0}'], "");
        if say::language() == say::Language::German {
            // And there a point does.
            number = match number.rsplit_once('.') {
                Some((_, after)) if after.len() == 3 => number.replace('.', ""),
                _ => number,
            };
        }
        if let Some((_, after)) = number.rsplit_once(',') {
            number = number.replace(',', if after.len() == 3 { "" } else { "." });
        }
        let number: f64 = number.parse().ok()?;
        // The words of every language count in every language.
        let times = match (self, unit) {
            (_, "") => 1.,
            (Self::Percent, "%") | (Self::Pixels, "px" | "\u{43f}\u{438}\u{43a}\u{441}") => 1.,
            (Self::Tokens | Self::Lines | Self::Files | Self::Count, "k") => 1e3,
            (Self::Tokens, "tsd" | "\u{442}\u{44b}\u{441}") => 1e3,
            (Self::Tokens, "m" | "million" | "mio" | "\u{43c}\u{43b}\u{43d}") => 1e6,
            (Self::Minutes, "m" | "min" | "minutes" | "\u{43c}\u{438}\u{43d}") => 1.,
            (Self::Minutes, "h" | "hour" | "hours" | "std" | "\u{447}") => 60.,
            (Self::Minutes, "d" | "day" | "days" | "t" | "\u{434}") => 1440.,
            (Self::Kilobytes, "kb" | "k" | "\u{43a}\u{431}") => 1.,
            (Self::Kilobytes, "mb" | "m" | "\u{43c}\u{431}") => 1024.,
            _ => return None,
        };
        let number = (number * times).round();
        (number.is_finite() && number < 9e15)
            .then_some(if negative { -number } else { number } as i64)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Unknown,
    NotAChoice,
    NotANumber,
    OutOfRange {
        min: i64,
        max: i64,
    },
    Letters {
        min: usize,
        max: usize,
    },
    /// The text would be hard to read.
    Contrast,
    /// Only the owner may change it.
    Owner,
}

/// The themes that can be shown here. Only Windows shows the desktop behind a window.
pub fn themes() -> impl Iterator<Item = &'static UiPreset> {
    UI_PRESETS
        .iter()
        .filter(|preset| cfg!(windows) || preset.style.backdrop != UiBackdrop::Desktop)
}

/// The appearance value a setting stands for.
pub fn read_look(look: &UiPreferences, id: &str) -> Value {
    let amount = |value: u16| Value::Amount(Some(i64::from(value)));
    match id {
        "look.theme" => Value::is(&look.preset),
        "look.text-size" => amount(look.font_percent),
        "look.density" => Value::is(look.density.id()),
        "look.corners" => amount(look.radius_percent),
        "look.chat-width" => amount(look.chat_width),
        "look.font" => Value::is(&look.font_ui),
        "look.code-font" => Value::is(&look.font_mono),
        "look.side-panel" => Value::is(match look.panel_side {
            UiPanelSide::Left => "left",
            UiPanelSide::Right => "right",
        }),
        "look.bubbles" => Value::On(look.user_bubbles),
        "look.panels" => Value::is(look.style().material.id()),
        "look.background" => Value::is(look.style().backdrop.id()),
        "look.panes" => Value::is(look.style().panes.id()),
        "look.language" => Value::is(look.language.unwrap_or(UiLanguage::System).id()),
        "look.chats" => Value::is(look.chat_list.unwrap_or(UiChatList::Folder).id()),
        "look.calm" => Value::On(look.reduced_motion),
        _ => Value::is(""),
    }
}

/// The same patch the CLI and the agent's tool send, so all go through one check.
pub fn look_patch(id: &str, value: &Value) -> Option<UiPatch> {
    let mut patch = UiPatch::default();
    let small = value.amount().and_then(|amount| u16::try_from(amount).ok());
    let word = || Some(value.word().to_owned());
    match id {
        "look.theme" => patch.preset = word(),
        "look.text-size" => patch.font_percent = Some(small?),
        "look.density" => {
            patch.density = Some(
                [
                    UiDensity::Compact,
                    UiDensity::Comfortable,
                    UiDensity::Spacious,
                ]
                .into_iter()
                .find(|density| density.id() == value.word())?,
            )
        }
        "look.corners" => patch.radius_percent = Some(small?),
        "look.chat-width" => patch.chat_width = Some(small?),
        "look.font" => patch.font_ui = word(),
        "look.code-font" => patch.font_mono = word(),
        "look.side-panel" => {
            patch.panel_side = Some(if value.word() == "left" {
                UiPanelSide::Left
            } else {
                UiPanelSide::Right
            })
        }
        "look.bubbles" => patch.user_bubbles = Some(value.on()),
        "look.panels" => patch.material = Some(UiMaterial::from_id(value.word())?),
        "look.background" => patch.backdrop = Some(UiBackdrop::from_id(value.word())?),
        "look.panes" => patch.panes = Some(UiPanes::from_id(value.word())?),
        "look.language" => patch.language = Some(UiLanguage::from_id(value.word())?),
        "look.chats" => patch.chat_list = Some(UiChatList::from_id(value.word())?),
        "look.calm" => patch.reduced_motion = Some(value.on()),
        _ => return None,
    }
    Some(patch)
}

/// What turns one look into another, or nothing when they are the same.
pub fn look_change(from: &UiPreferences, to: &UiPreferences) -> Option<UiPatch> {
    let mut patch = UiPatch::default();
    if from.preset != to.preset {
        // A new preset starts without colours of its own, so all of them follow it.
        patch.preset = Some(to.preset.clone());
        let all = to.colors.iter();
        patch.colors = all.map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
    } else {
        for (token, color) in &to.colors {
            if from.colors.get(token) != Some(color) {
                patch.colors.insert(token.clone(), Some(color.clone()));
            }
        }
        for token in from.colors.keys().filter(|t| !to.colors.contains_key(*t)) {
            patch.colors.insert(token.clone(), None);
        }
    }
    macro_rules! differs {
        ($($field:ident),* $(,)?) => {
            $(if from.$field != to.$field { patch.$field = Some(to.$field.clone()); })*
        };
    }
    differs!(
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
    );
    let (was, is) = (from.style(), to.style());
    if was.material != is.material {
        patch.material = Some(is.material);
    }
    if was.backdrop != is.backdrop {
        patch.backdrop = Some(is.backdrop);
    }
    if was.panes != is.panes {
        patch.panes = Some(is.panes);
    }
    if from.language != to.language {
        patch.language = Some(to.language.unwrap_or(UiLanguage::System));
    }
    if from.chat_list != to.chat_list {
        patch.chat_list = Some(to.chat_list.unwrap_or(UiChatList::Folder));
    }
    (patch != UiPatch::default()).then_some(patch)
}

/// A side of the window whose width can be dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Sidebar,
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Owner,
    Agent,
    /// The CLI, a phone, or whatever else works with the same data.
    Elsewhere,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Value(&'static str, Value),
    Theme(Worn),
}

impl State {
    /// In words, as they are now.
    fn show(&self) -> String {
        match self {
            Self::Value(id, value) => find(id).map_or_else(String::new, |one| one.show(value)),
            Self::Theme(worn) => worn.name(),
        }
    }

    /// Whether both are about the same setting.
    fn is_of(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Value(one, _), Self::Value(other, _)) => one == other,
            (Self::Theme(_), Self::Theme(_)) => true,
            _ => false,
        }
    }
}

/// The theme, the colours changed in it and the style chosen instead of its own.
#[derive(Clone, Debug, PartialEq)]
struct Worn {
    preset: String,
    colors: BTreeMap<String, String>,
    material: Option<UiMaterial>,
    backdrop: Option<UiBackdrop>,
    panes: Option<UiPanes>,
}

impl Worn {
    fn of(look: &UiPreferences) -> Self {
        Self {
            preset: look.preset.clone(),
            colors: look.colors.clone(),
            material: look.material,
            backdrop: look.backdrop,
            panes: look.panes,
        }
    }

    /// The name of the theme, or "Yours" when its colours were changed.
    fn name(&self) -> String {
        if self.colors.is_empty() {
            find("look.theme")
                .map_or_else(String::new, |theme| theme.show(&Value::is(&self.preset)))
        } else {
            tr!("Yours").to_owned()
        }
    }

    fn patch(self) -> UiPatch {
        let all = self.colors.into_iter();
        UiPatch {
            preset: Some(self.preset),
            colors: all.map(|(token, color)| (token, Some(color))).collect(),
            material: self.material,
            backdrop: self.backdrop,
            panes: self.panes,
            ..UiPatch::default()
        }
    }
}

/// The settings a theme brings values for.
const STYLE: [&str; 3] = ["look.panels", "look.background", "look.panes"];

/// One change, newest last.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub by: By,
    before: State,
    after: State,
}

impl Change {
    pub fn what(&self) -> &'static str {
        match &self.before {
            State::Value(id, _) => find(id).map_or("", |setting| setting.label.now()),
            State::Theme(_) => tr!("Theme"),
        }
    }

    pub fn from(&self) -> String {
        self.before.show()
    }

    pub fn to(&self) -> String {
        self.after.show()
    }
}

const KEPT_CHANGES: usize = 100;

/// The values, and what changed them.
#[derive(Clone, Debug, Default)]
pub struct Book {
    look: UiPreferences,
    values: BTreeMap<&'static str, Value>,
    modules: Vec<String>,
    /// Only these pages are there, when it is not empty.
    places: Vec<Place>,
    /// Settings that do nothing on this surface.
    left_out: &'static [&'static str],
    changes: Vec<Change>,
    /// What was read. The first value of a setting is no change.
    read: BTreeSet<&'static str>,
}

impl Book {
    pub fn new(look: UiPreferences) -> Self {
        Self {
            look,
            ..Self::default()
        }
    }

    pub fn look(&self) -> &UiPreferences {
        &self.look
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// The modules that are on. Settings of the others are not shown.
    pub fn set_modules(&mut self, modules: Vec<String>) {
        self.modules = modules;
    }

    pub fn has_module(&self, id: &str) -> bool {
        self.modules.iter().any(|module| module == id)
    }

    /// Whether the owner says that a model reads pictures.
    pub fn is_said_to_see(&self, model: &str) -> bool {
        let said = self.get("models.images");
        said.word().split(',').any(|one| one.trim() == model)
    }

    /// Whether a page is there: some belong to a module.
    pub fn has_place(&self, place: Place) -> bool {
        (self.places.is_empty() || self.places.contains(&place))
            && place.module().is_none_or(|module| self.has_module(module))
    }

    /// Leaves out every page but these.
    pub fn set_places(&mut self, places: &[Place]) {
        self.places = places.to_vec();
    }

    /// Leaves out settings that do nothing here.
    pub fn leave_out(&mut self, settings: &'static [&'static str]) {
        self.left_out = settings;
    }

    /// The parts that can be shown or not.
    pub fn parts(&self) -> impl Iterator<Item = &'static Setting> + '_ {
        let parts = SETTINGS.iter().filter(|one| one.id.starts_with("shown."));
        parts.filter(|one| !self.left_out.contains(&one.id))
    }

    /// Which of the sets is chosen, if it is one of them.
    pub fn shown_set(&self) -> Option<usize> {
        let same = |has: Has| self.parts().all(|one| self.get(one.id).on() == has(one));
        SETS.iter().position(|(_, has)| same(*has))
    }

    /// The look as it is stored. Not a change.
    pub fn set_look(&mut self, look: UiPreferences) {
        self.look = look;
    }

    /// Takes over what is stored. What someone else changed is listed like a change
    /// made here. One that was taken back is no change any more.
    pub fn adopt(
        &mut self,
        look: Option<&UiPreferences>,
        values: Vec<(&'static str, Value)>,
        by: By,
    ) {
        if let Some(look) = look {
            let before = std::mem::replace(&mut self.look, look.clone());
            if !self.read.insert("look") {
                if before.preset != look.preset || before.colors != look.colors {
                    let after = State::Theme(Worn::of(&self.look));
                    self.adopted(by, State::Theme(Worn::of(&before)), after);
                }
                let other = before.preset != look.preset;
                let all = SETTINGS.iter().filter(|setting| {
                    setting.id.starts_with("look.")
                        && setting.id != "look.theme"
                        // These came with the theme.
                        && !(other && STYLE.contains(&setting.id))
                });
                for setting in all {
                    let old = read_look(&before, setting.id);
                    let new = self.get(setting.id);
                    if old != new {
                        let (old, new) =
                            (State::Value(setting.id, old), State::Value(setting.id, new));
                        self.adopted(by, old, new);
                    }
                }
            }
        }
        for (id, value) in values {
            let Some(setting) = find(id) else {
                continue;
            };
            let old = self.get(id);
            let first = self.read.insert(setting.id);
            if old == value {
                continue;
            }
            // Shown as it is stored, also when it could not be chosen here.
            self.values.insert(setting.id, value.clone());
            if !first {
                let (old, new) = (
                    State::Value(setting.id, old),
                    State::Value(setting.id, value),
                );
                self.adopted(by, old, new);
            }
        }
    }

    fn adopted(&mut self, by: By, before: State, after: State) {
        let back = |change: &Change| change.before == after;
        match self.changes.iter().rposition(back) {
            Some(ix) => drop(self.changes.remove(ix)),
            None => self.note(by, before, after),
        }
    }

    /// Fills in a stored value. Not a change.
    pub fn load(&mut self, id: &str, value: Value) -> Result<(), Refused> {
        let setting = find(id).ok_or(Refused::Unknown)?;
        setting.takes(&value)?;
        self.put(setting, value)
    }

    pub fn get(&self, id: &str) -> Value {
        if id.starts_with("look.") {
            return read_look(&self.look, id);
        }
        self.values
            .get(id)
            .cloned()
            .unwrap_or_else(|| find(id).map_or_else(|| Value::is(""), Setting::default))
    }

    pub fn is_shown(&self, setting: &Setting) -> bool {
        !self.left_out.contains(&setting.id)
            && setting.needs.is_none_or(|id| match find(id) {
                Some(needed) => self.get(needed.id).on() && self.is_shown(needed),
                None => self.has_module(id),
            })
    }

    fn put(&mut self, setting: &'static Setting, value: Value) -> Result<(), Refused> {
        if let Some(patch) = look_patch(setting.id, &value) {
            self.look = self
                .look
                .with_patch(&patch)
                .map_err(|_| Refused::Contrast)?;
        } else {
            self.values.insert(setting.id, value);
        }
        Ok(())
    }

    pub fn set(&mut self, id: &str, value: Value, by: By) -> Result<(), Refused> {
        let setting = find(id).ok_or(Refused::Unknown)?;
        if by == By::Agent && setting.who == Who::Owner {
            return Err(Refused::Owner);
        }
        setting.takes(&value)?;
        let old = self.get(id);
        if old == value && !(id == "look.theme" && !self.look.colors.is_empty()) {
            return Ok(());
        }
        let state = |book: &Self| match setting.id {
            "look.theme" => State::Theme(Worn::of(&book.look)),
            id => State::Value(id, book.get(id)),
        };
        let before = state(self);
        self.put(setting, value)?;
        let after = state(self);
        self.note(by, before, after);
        Ok(())
    }

    /// Changes colours of the theme, all or none.
    pub fn set_colors(&mut self, colors: BTreeMap<String, String>, by: By) -> Result<(), Refused> {
        let before = State::Theme(Worn::of(&self.look));
        self.look = self
            .look
            .with_patch(&UiPatch {
                colors: colors
                    .into_iter()
                    .map(|(token, color)| (token, Some(color)))
                    .collect(),
                ..UiPatch::default()
            })
            .map_err(|_| Refused::Contrast)?;
        self.note(by, before, State::Theme(Worn::of(&self.look)));
        Ok(())
    }

    /// How wide a side of the window is, as it was dragged. Nobody looks for that among
    /// the changes of settings, so it is none of them.
    pub fn set_width(&mut self, side: Width, width: i64) {
        let within = |(least, most): (u16, u16)| {
            u16::try_from(width.clamp(least.into(), most.into())).unwrap_or(least)
        };
        match side {
            Width::Sidebar => self.look.sidebar_width = within(UI_SIDEBAR_WIDTH_RANGE),
            Width::Panel => self.look.panel_width = within(UI_PANEL_WIDTH_RANGE),
        }
    }

    /// The name of the theme, or "Yours" when its colours were changed.
    pub fn theme_name(&self) -> String {
        Worn::of(&self.look).name()
    }

    /// Moving a slider is one change, from where it began to where it ended.
    fn note(&mut self, by: By, before: State, after: State) {
        let same = |last: &&mut Change| last.by == by && last.before.is_of(&before);
        if let Some(last) = self.changes.last_mut().filter(same) {
            last.after = after;
            if last.before == last.after {
                self.changes.pop();
            }
            return;
        }
        self.changes.push(Change { by, before, after });
        if self.changes.len() > KEPT_CHANGES {
            self.changes.remove(0);
        }
    }

    /// Takes one change back. Only its own setting changes, also when others changed
    /// after it.
    pub fn undo(&mut self, ix: usize) -> Result<(), Refused> {
        let change = self.changes.get(ix).cloned().ok_or(Refused::Unknown)?;
        match change.before {
            State::Value(id, value) => {
                self.put(find(id).ok_or(Refused::Unknown)?, value)?;
            }
            State::Theme(worn) => {
                self.look = self
                    .look
                    .with_patch(&worn.patch())
                    .map_err(|_| Refused::Contrast)?;
            }
        }
        self.changes.remove(ix);
        Ok(())
    }

    /// Whether anything on a page, or inside it, differs from its default.
    pub fn is_changed(&self, page: Place) -> bool {
        (page == Place::Appearance && !self.look.colors.is_empty())
            || with_default(page)
                .any(|one| !self.left_out.contains(&one.id) && self.get(one.id) != one.default())
    }

    /// Every setting of a page back to its default, as separate changes.
    pub fn reset(&mut self, page: Place) {
        for setting in with_default(page) {
            if self.left_out.contains(&setting.id) {
                continue;
            }
            // A default always fits.
            let _ = self.set(setting.id, setting.default(), By::Owner);
        }
    }
}

/// The settings of a page that have something to go back to. The model of the chat has
/// not: without one, nothing answers.
fn with_default(page: Place) -> impl Iterator<Item = &'static Setting> {
    let settings = SETTINGS.iter().filter(|one| one.id != "models.chat");
    settings.filter(move |one| one.place.page() == page)
}

impl Refused {
    /// What is wrong with a value for this setting, in a few words.
    pub fn why(self, id: &str) -> String {
        match (self, find(id).map(|setting| setting.kind)) {
            (Self::OutOfRange { min, max }, Some(Kind::Amount { unit, .. })) => tr!(
                "From {least} to {most}",
                least = unit.show(min),
                most = unit.show(max)
            ),
            (Self::NotANumber, _) => tr!("Not a number").to_owned(),
            (Self::Letters { min: 0, max }, _) => tr!("Up to {max} characters", max),
            (Self::Letters { min, max }, _) => tr!("From {min} to {max} characters", min, max),
            (Self::Contrast, _) => tr!("Text would be hard to read").to_owned(),
            _ => tr!("Does not fit here").to_owned(),
        }
    }
}

/// Whether a set of what is shown has a part.
pub type Has = fn(&Setting) -> bool;

/// Sets of what is shown, from little to all of it.
pub const SETS: [(&str, Has); 3] = [
    (said!("Minimal"), |part| part.id == "shown.reasoning"),
    (said!("Standard"), |part| part.default().on()),
    (said!("Everything"), |_| true),
];

/// Something search can find.
#[derive(Clone, Copy, Debug)]
pub enum Hit {
    Setting(&'static Setting),
    Place(Place),
}

/// Every word has to match the start of a word somewhere in the name, its page or its
/// other names. Names count more than other names.
pub fn search(text: &str, book: &Book) -> Vec<Hit> {
    let terms = terms(text);
    if terms.is_empty() {
        return Vec::new();
    }
    let rank = |name: &str, around: &str| rank(&terms, name, around);
    let mut found: Vec<(usize, usize, Hit)> = Vec::new();
    for (ix, place) in Place::PAGES.iter().chain(&Place::INSIDE).enumerate() {
        // A provider is found under its own name, not under "Provider".
        if *place == Place::Provider || !book.has_place(*place) {
            continue;
        }
        if let Some(rank) = rank(
            place.label(),
            &format!("{} {}", place.name().both(), place.words().both()),
        ) {
            found.push((rank, ix, Hit::Place(*place)));
        }
    }
    for (ix, setting) in SETTINGS.iter().enumerate() {
        if !book.is_shown(setting) || !book.has_place(setting.place) {
            continue;
        }
        let around = format!(
            "{} {} {} {} {}",
            setting.label.english(),
            setting.words.both(),
            setting.group.both(),
            setting.place.name().both(),
            setting.place.page().name().both()
        );
        if let Some(rank) = rank(setting.label.now(), &around) {
            found.push((rank, 100 + ix, Hit::Setting(setting)));
        }
    }
    found.sort_by_key(|(rank, ix, _)| (*rank, *ix));
    found.into_iter().map(|(_, _, hit)| hit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::catalog;
    use argentum_domain::{
        usage_refresh::{DEFAULT_REFRESH_MINUTES, REFRESH_CHOICES},
        ThinkingMode, UI_PRESETS,
    };

    #[test]
    fn a_font_goes_back_to_the_recommended_one() {
        let mut book = Book::default();
        for id in ["look.font", "look.code-font"] {
            let font = find(id).unwrap();
            assert_eq!(font.show(&book.get(id)), "Recommended");
            book.set(id, Value::is("Georgia"), By::Owner).unwrap();
            assert_eq!(font.show(&book.get(id)), "Georgia");
            book.set(id, font.default(), By::Owner).unwrap();
            assert_eq!(book.get(id), font.default());
        }
        assert!(book.changes().is_empty());
    }

    #[test]
    fn every_setting_is_there_once_and_its_default_fits() {
        for (ix, setting) in SETTINGS.iter().enumerate() {
            assert!(
                SETTINGS[..ix].iter().all(|other| other.id != setting.id),
                "{}",
                setting.id
            );
            assert_eq!(setting.takes(&setting.default()), Ok(()), "{}", setting.id);
            assert!(!setting.label.english().ends_with('.') && !setting.label.english().is_empty());
            let same = |other: &&Setting| {
                other.place == setting.place
                    && other.group == setting.group
                    && other.label == setting.label
            };
            assert_eq!(SETTINGS.iter().filter(same).count(), 1, "{}", setting.id);
            if let Some(needs) = setting.needs {
                let (id, variant) = needs.split_once('/').unwrap_or((needs, ""));
                let is_module = catalog().iter().any(|item| {
                    item.id == id && (variant.is_empty() || item.variant(variant).is_some())
                });
                assert!(
                    is_module || needs == GIT || find(needs).is_some(),
                    "{needs}"
                );
            }
        }
        for place in Place::INSIDE {
            assert!(place.page().parent().is_none());
        }
    }

    #[test]
    fn the_list_agrees_with_what_is_stored() {
        let words = |id: &str| match find(id).expect(id).kind {
            Kind::Choice(choices) => choices.iter().map(|(word, _)| *word).collect::<Vec<_>>(),
            _ => panic!("{id}"),
        };
        let presets: Vec<_> = UI_PRESETS.iter().map(|preset| preset.id).collect();
        assert_eq!(words("look.theme"), presets);
        for word in words("models.thinking") {
            assert!(ThinkingMode::from_id(word).is_some(), "{word}");
        }
        let refresh = REFRESH_CHOICES.map(|minutes| minutes.to_string());
        assert_eq!(words("usage.refresh"), refresh);
        assert_eq!(
            find("usage.refresh").unwrap().default().word(),
            DEFAULT_REFRESH_MINUTES.to_string()
        );
        for item in StatusBarItem::ALL {
            // The message box shows these two in any case.
            let above = matches!(item, StatusBarItem::Model | StatusBarItem::Thinking);
            assert_eq!(find(&format!("bar.{}", item.id())).is_none(), above);
        }
    }

    #[test]
    fn appearance_goes_through_the_same_patch_as_the_agent() {
        let mut book = Book::default();
        let other = |setting: &Setting| match setting.kind {
            Kind::Switch => Value::On(!setting.default().on()),
            Kind::Choice(choices) => choices
                .iter()
                .map(|(word, _)| Value::is(word))
                .find(|value| *value != setting.default())
                .unwrap(),
            Kind::Amount { max, .. } => Value::Amount(Some(max)),
            Kind::Pick { .. } | Kind::Text { .. } => Value::is("Georgia"),
        };
        let look = SETTINGS.iter().filter(|s| s.id.starts_with("look."));
        for setting in look.clone() {
            let value = other(setting);
            assert_eq!(book.set(setting.id, value.clone(), By::Agent), Ok(()));
            assert_eq!(book.get(setting.id), value, "{}", setting.id);
        }
        assert!(book.is_changed(Place::Appearance));
        assert_eq!(book.changes().len(), look.count());
        while !book.changes().is_empty() {
            assert_eq!(book.undo(0), Ok(()));
        }
        assert_eq!(*book.look(), UiPreferences::default());
        book.set("look.corners", Value::Amount(Some(0)), By::Owner)
            .unwrap();
        book.reset(Place::Appearance);
        assert!(!book.is_changed(Place::Appearance));
    }

    #[test]
    fn a_slider_is_one_change_and_undo_leaves_the_rest() {
        let mut book = Book::default();
        for size in [105, 110, 115] {
            book.set("look.text-size", Value::Amount(Some(size)), By::Owner)
                .unwrap();
        }
        book.set("look.theme", Value::is("silver"), By::Agent)
            .unwrap();
        let change = &book.changes()[0];
        assert_eq!((change.from(), change.to()), ("100%".into(), "115%".into()));
        book.undo(0).unwrap();
        assert_eq!(book.get("look.text-size").amount(), Some(100));
        assert_eq!(book.get("look.theme").word(), "silver");
        // Moved and moved back: nothing happened.
        for size in [105, 100] {
            book.set("look.text-size", Value::Amount(Some(size)), By::Owner)
                .unwrap();
        }
        assert_eq!(book.changes().len(), 1);
    }

    #[test]
    fn the_agent_cannot_change_what_belongs_to_the_owner() {
        let mut book = Book::default();
        for setting in SETTINGS {
            let owner = setting.who == Who::Owner;
            // Another provider would read the chat with one for plans or for helpers.
            let guarded = [
                "usage.run-",
                "tools.",
                "devices.",
                "web.",
                "models.plans",
                "models.helpers",
                // The folder a chat may write to.
                "projects.",
            ]
            .iter()
            .any(|start| setting.id.starts_with(start));
            assert_eq!(owner, guarded, "{}", setting.id);
            let refused = book.set(setting.id, setting.default(), By::Agent);
            assert_eq!(refused == Err(Refused::Owner), owner, "{}", setting.id);
        }
        assert!(book.changes().is_empty());
    }

    #[test]
    fn amounts_are_read_as_people_write_them() {
        let read = |id: &str, text: &str| find(id).unwrap().read(text).map(|v| v.amount());
        assert_eq!(read("usage.run-tokens", "2M"), Ok(Some(2_000_000)));
        assert_eq!(read("usage.run-tokens", "12,500"), Ok(Some(12_500)));
        assert_eq!(read("usage.run-tokens", "1,5 m"), Ok(Some(1_500_000)));
        assert_eq!(read("usage.run-tokens", "10 000"), Ok(Some(10_000)));
        assert_eq!(read("usage.run-minutes", "1.5 h"), Ok(Some(90)));
        assert_eq!(read("tools.write-kilobytes", "1 MB"), Ok(Some(1024)));
        assert_eq!(read("tools.read-lines", ""), Ok(None));
        assert_eq!(read("voice.speed", "-3"), Ok(Some(-3)));
        assert_eq!(read("usage.run-tokens", ""), Err(Refused::NotANumber));
        assert_eq!(read("usage.run-tokens", "many"), Err(Refused::NotANumber));
        for (typed, fits) in [
            ("CHF ", true),
            ("\u{20ac}", true),
            ("", false),
            ("dollars", false),
        ] {
            let read = find("usage.currency").unwrap().read(typed);
            assert_eq!(read.is_ok(), fits, "{typed}");
        }
        assert_eq!(
            read("models.compact", "99%"),
            Err(Refused::OutOfRange { min: 20, max: 95 })
        );
        let show = |id: &str, amount| find(id).unwrap().show(&Value::Amount(amount));
        assert_eq!(show("usage.run-tokens", Some(10_000_000)), "10 million");
        assert_eq!(show("usage.run-tokens", Some(12_500)), "12,500");
        assert_eq!(show("usage.run-minutes", Some(120)), "2 h");
        assert_eq!(show("tools.read-lines", None), "From the model");
        // What is shown can be typed again, and so can the examples.
        for language in say::Language::ALL {
            say::speak_here(Some(language));
            for setting in SETTINGS {
                match setting.kind {
                    Kind::Amount { min, max, step, .. } => {
                        for amount in [min, min + step, max] {
                            let value = Value::Amount(Some(amount));
                            let shown = setting.show(&value);
                            let parts = tr!("{hours} h {minutes} min", hours = "", minutes = "");
                            let several = parts.split(' ').all(|part| shown.contains(part));
                            if shown != tr!("Normal") && !several {
                                assert_eq!(setting.read(&shown), Ok(value), "{shown}");
                            }
                        }
                    }
                    Kind::Text { example } if !example.starts_with("From") => {
                        let example = say::look(example);
                        assert!(setting.read(example).is_ok(), "{}: {example}", setting.id);
                    }
                    _ => {}
                }
            }
        }
        say::speak_here(None);
    }

    #[test]
    fn a_language_is_a_setting_like_the_others() {
        let mut book = Book::default();
        book.set("look.language", Value::is("ru"), By::Agent)
            .unwrap();
        assert_eq!(book.look().language, Some(UiLanguage::Russian));
        // A theme and a change of its colours leave it alone.
        book.set("look.theme", Value::is("ember"), By::Owner)
            .unwrap();
        assert_eq!(book.look().language, Some(UiLanguage::Russian));
        // The list of changes speaks the language of the window, whenever they were made.
        let said = |book: &Book| {
            let change = &book.changes()[0];
            (change.what(), change.from(), change.to())
        };
        assert_eq!(
            said(&book),
            (
                "Language",
                "System".into(),
                "\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}".into()
            )
        );
        say::speak_here(Some(say::Language::German));
        assert_eq!(
            said(&book),
            (
                "Sprache",
                "System".into(),
                "\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}".into()
            )
        );
        say::speak_here(None);
        book.undo(0).unwrap();
        assert_eq!(book.look().language, None);
        assert!(book
            .set("look.language", Value::is("fr"), By::Owner)
            .is_err());
    }

    #[test]
    fn what_others_change_is_listed_once_it_was_read() {
        let mut book = Book::default();
        let stored = |tokens: i64| vec![("usage.run-tokens", Value::Amount(Some(tokens)))];
        let mut look = UiPreferences {
            preset: "graphite".into(),
            ..UiPreferences::default()
        };
        book.adopt(Some(&look), stored(2_000_000), By::Elsewhere);
        assert_eq!(book.get("usage.run-tokens").amount(), Some(2_000_000));
        assert_eq!(book.get("look.theme").word(), "graphite");
        assert!(book.changes().is_empty());

        look.font_percent = 115;
        for (token, color) in [("accent", "#2F8F7B"), ("accent-text", "#000000")] {
            look.colors.insert(token.into(), color.into());
        }
        book.adopt(Some(&look), stored(2_000_000), By::Agent);
        let seen: Vec<_> = book.changes().iter().map(|c| (c.what(), c.by)).collect();
        assert_eq!(seen, [("Theme", By::Agent), ("Text size", By::Agent)]);
        book.undo(1).unwrap();
        assert_eq!(book.look().font_percent, 100);

        // Refused: what was stored comes back, and nothing changed.
        book.set(
            "usage.run-tokens",
            Value::Amount(Some(5_000_000)),
            By::Owner,
        )
        .unwrap();
        book.set("models.compact", Value::Amount(Some(50)), By::Owner)
            .unwrap();
        assert_eq!(book.changes().len(), 3);
        book.adopt(None, stored(2_000_000), By::Elsewhere);
        assert_eq!(book.changes().len(), 2);
        assert_eq!(book.changes()[1].what(), "Summarize older messages at");
    }

    #[test]
    fn a_look_is_stored_as_what_differs() {
        let from = UiPreferences::default();
        assert_eq!(look_change(&from, &from), None);
        let mut to = from.clone();
        to.font_percent = 110;
        for (token, color) in [("accent", "#2F8F7B"), ("accent-text", "#000000")] {
            to.colors.insert(token.into(), color.into());
        }
        let there = look_change(&from, &to).expect("a change");
        assert_eq!(there.preset, None);
        assert_eq!(from.with_patch(&there), Ok(to.clone()));
        let back = look_change(&to, &from).expect("a change");
        assert_eq!(to.with_patch(&back), Ok(from.clone()));

        // Another preset drops the colours, so the ones that stay are named.
        let mut other = to.clone();
        other.preset = "graphite".into();
        let patch = look_change(&to, &other).expect("a change");
        assert_eq!(patch.colors.len(), 2);
        assert_eq!(to.with_patch(&patch), Ok(other));
    }

    #[test]
    fn pages_that_are_left_out_are_not_found_either() {
        let mut book = Book::default();
        book.set_places(&[Place::Appearance, Place::YourTheme]);
        assert!(book.has_place(Place::Appearance) && !book.has_place(Place::Models));
        assert!(!search("font", &book).is_empty());
        assert!(search("compact context", &book).is_empty());
        assert!(search("memory", &book).is_empty());
    }

    #[test]
    fn search_finds_settings_by_what_people_call_them() {
        let mut book = Book::default();
        let first = |text: &str, book: &Book| match search(text, book).first() {
            Some(Hit::Setting(setting)) => setting.id.to_owned(),
            Some(Hit::Place(place)) => place.label().to_owned(),
            None => String::new(),
        };
        assert_eq!(first("text", &book), "look.text-size");
        assert_eq!(first("font bigger", &book), "look.text-size");
        assert_eq!(first("memory", &book), "Memory");
        assert_eq!(first("revoke", &book), "Always allowed");
        assert_eq!(first("compact context", &book), "models.compact");
        assert_eq!(first("nothing like this", &book), "");
        // What belongs to a module waits for it.
        assert_eq!(first("pitch", &book), "");
        assert_eq!(first("llama.cpp", &book), "");
        book.set_modules(vec!["module.read-aloud".to_owned(), ENGINE.to_owned()]);
        assert_eq!(first("pitch", &book), "voice.pitch");
        assert_eq!(first("llama.cpp", &book), "Local models");
    }
}
