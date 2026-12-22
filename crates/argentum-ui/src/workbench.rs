// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Projects module, theme, and panel state into the shell, and connects the
//! callbacks that only the workbench uses. This renders domain state and dispatches
//! commands. Provider, Git, and network work all happens behind the command host.

use std::cell::RefCell;
use std::rc::Rc;

use argentum_domain::{
    AppCommand, BrowserBlockKind, BrowserPage, BrowserPageState, GitDiffSnapshot,
    GitStatusSnapshot, GitViewState, HarnessSnapshot, HarnessSurfaceState, ProviderUsageRow,
    SurfaceId, UiChangeSource, UiColor, UiDensity, UiPanelSide, UiPatch, UiPreferences,
    UI_FONT_PERCENT_RANGE, UI_PRESETS, UI_RADIUS_PERCENT_RANGE,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::markdown::make_block;
use crate::{
    App, DiffLineView, GitFileView, MainWindow, Mods, PaletteItemView, ProjectView,
    ProviderUsageView, RichBlockView, Theme, ThemePresetView, UsageDayView,
};

const MAX_DIFF_LINES: usize = 4000;

/// Folder names are usually lowercase, but the shell uses this as a proper name.
/// A name that already has its own capitals, such as `iOS`, is left alone.
pub fn display_project_name(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_owned();
    }
    let mut characters = name.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

/// Windows canonicalization adds an extended-length prefix nobody needs to read.
pub fn display_path(path: &std::path::Path) -> String {
    let raw = path.display().to_string();
    if let Some(rest) = raw.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = raw.strip_prefix("\\\\?\\") {
        rest.to_owned()
    } else {
        raw
    }
}

fn to_color(color: UiColor) -> slint::Color {
    slint::Color::from_argb_u8(color.a, color.r, color.g, color.b)
}

pub(crate) fn surface_icon(surface: SurfaceId) -> &'static str {
    match surface {
        SurfaceId::Conversation => "message-circle",
        SurfaceId::Plan => "plan",
        SurfaceId::Changes => "diff",
        SurfaceId::Files => "folder",
        SurfaceId::Terminal => "terminal",
        SurfaceId::Preview => "maximize",
        SurfaceId::Activity => "activity",
        SurfaceId::Trajectory => "workflow",
        SurfaceId::Approvals => "approval",
        SurfaceId::Sessions => "sessions",
        SurfaceId::GitDiff => "trajectory",
        SurfaceId::Browser => "globe",
        SurfaceId::Usage => "database",
        SurfaceId::ContextMeter => "gauge",
        SurfaceId::Reasoning => "sparkles",
        SurfaceId::Goal => "goal",
        SurfaceId::StatusBar => "info",
        SurfaceId::CommandPalette => "command",
        SurfaceId::Requests => "model",
    }
}

pub(crate) fn surface_group(surface: SurfaceId) -> &'static str {
    match surface {
        SurfaceId::Conversation | SurfaceId::Approvals => "core",
        _ if surface.is_inspector() => "panel",
        _ => "shell",
    }
}

/// Apply appearance to the live window. Called on load and after every change, so
/// a change from the agent takes effect at once.
pub fn apply_preferences(window: &MainWindow, preferences: &UiPreferences) {
    let theme = window.global::<Theme>();
    for (token, color) in preferences.resolved_colors() {
        let value = to_color(color);
        match token {
            "canvas" => theme.set_canvas(value),
            "sidebar" => theme.set_sidebar(value),
            "surface" => theme.set_surface(value),
            "raised" => theme.set_raised(value),
            "overlay" => theme.set_overlay(value),
            "code-bg" => theme.set_code_bg(value),
            "hover" => theme.set_hover(value),
            "pressed" => theme.set_pressed(value),
            "border" => theme.set_border(value),
            "border-strong" => theme.set_border_strong(value),
            "text" => theme.set_text(value),
            "text-2" => theme.set_text_2(value),
            "text-3" => theme.set_text_3(value),
            "silver" => theme.set_silver(value),
            "accent" => {
                theme.set_accent(value);
                theme.set_accent_soft(value.with_alpha(0.14));
            }
            "accent-hover" => theme.set_accent_hover(value),
            "accent-text" => theme.set_accent_text(value),
            "accent-ink" => theme.set_accent_ink(value),
            "ok" => theme.set_ok(value),
            "warn" => theme.set_warn(value),
            "danger" => theme.set_danger(value),
            "diff-add-text" => theme.set_diff_add_text(value),
            "diff-add-bg" => theme.set_diff_add_bg(value),
            "diff-del-text" => theme.set_diff_del_text(value),
            "diff-del-bg" => theme.set_diff_del_bg(value),
            _ => {}
        }
    }
    theme.set_font_scale(f32::from(preferences.font_percent) / 100.0);
    theme.set_radius_scale(f32::from(preferences.radius_percent) / 100.0);
    theme.set_density(preferences.density.scale());
    theme.set_font_ui(preferences.font_ui.clone().into());
    theme.set_font_mono(platform_font(&preferences.font_mono).into());
    theme.set_reduced_motion(preferences.reduced_motion);
    theme.set_sidebar_width(f32::from(preferences.sidebar_width));
    theme.set_panel_width(f32::from(preferences.panel_width));
    theme.set_chat_width(f32::from(preferences.chat_width));
    theme.set_panel_left(preferences.panel_side == UiPanelSide::Left);
    theme.set_user_bubbles(preferences.user_bubbles);
    window.set_reduced_motion(preferences.reduced_motion);

    window.set_theme_preset_id(preferences.preset.clone().into());
    window.set_ui_density(preferences.density.id().into());
    window.set_ui_font_percent(i32::from(preferences.font_percent));
    window.set_ui_radius_percent(i32::from(preferences.radius_percent));
    window.set_ui_error(SharedString::default());
    window.set_theme_presets(theme_preset_model(&preferences.preset));
}

fn theme_preset_model(selected: &str) -> ModelRc<ThemePresetView> {
    let rows = UI_PRESETS
        .iter()
        .map(|preset| {
            let preview = UiPreferences {
                preset: preset.id.to_owned(),
                ..UiPreferences::default()
            }
            .resolved_colors();
            let color = |token: &str| {
                preview
                    .get(token)
                    .copied()
                    .map_or(slint::Color::default(), to_color)
            };
            ThemePresetView {
                id: preset.id.into(),
                label: preset.label.into(),
                selected: preset.id == selected,
                canvas: color("canvas"),
                surface: color("surface"),
                accent: color("accent"),
                text: color("text"),
            }
        })
        .collect::<Vec<_>>();
    ModelRc::new(VecModel::from(rows))
}

pub fn apply_harness_modules(window: &MainWindow, snapshot: &HarnessSnapshot) {
    let on = |surface: SurfaceId| {
        snapshot
            .surfaces
            .iter()
            .any(|state: &HarnessSurfaceState| state.id == surface && state.visible)
    };
    let mods = window.global::<Mods>();
    mods.set_sessions(on(SurfaceId::Sessions));
    mods.set_context_meter(on(SurfaceId::ContextMeter));
    mods.set_reasoning(on(SurfaceId::Reasoning));
    mods.set_status_bar(on(SurfaceId::StatusBar));
    mods.set_palette(on(SurfaceId::CommandPalette));
    mods.set_goal(on(SurfaceId::Goal));
    mods.set_usage(on(SurfaceId::Usage));
    mods.set_any_panel(
        snapshot
            .surfaces
            .iter()
            .any(|state| state.id.is_inspector() && state.visible),
    );
}

pub fn parse_diff(text: &str) -> (Vec<DiffLineView>, bool) {
    let mut lines = Vec::new();
    let (mut old_line, mut new_line) = (0u32, 0u32);
    let mut truncated = false;
    for raw in text.lines() {
        if lines.len() >= MAX_DIFF_LINES {
            truncated = true;
            break;
        }
        let line = |kind: &str, old_no: String, new_no: String, text: &str| DiffLineView {
            kind: kind.into(),
            old_no: old_no.into(),
            new_no: new_no.into(),
            text: text.into(),
        };
        if let Some(rest) = raw.strip_prefix("@@") {
            // @@ -a,b +c,d @@ optional heading
            let mut parts = rest.split_whitespace();
            let start = |part: Option<&str>| {
                part.and_then(|value| value[1..].split(',').next()?.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            old_line = start(parts.next());
            new_line = start(parts.next());
            lines.push(line("hunk", String::new(), String::new(), raw));
        } else if raw.starts_with("diff --git")
            || raw.starts_with("index ")
            || raw.starts_with("--- ")
            || raw.starts_with("+++ ")
        {
            // The panel already names the file, so Git's own header adds nothing.
        } else if raw.starts_with("new file")
            || raw.starts_with("deleted file")
            || raw.starts_with("old mode")
            || raw.starts_with("new mode")
            || raw.starts_with("similarity")
            || raw.starts_with("rename ")
            || raw.starts_with("Binary files")
        {
            lines.push(line("meta", String::new(), String::new(), raw));
        } else if let Some(rest) = raw.strip_prefix('+') {
            lines.push(line("add", String::new(), new_line.to_string(), rest));
            new_line += 1;
        } else if let Some(rest) = raw.strip_prefix('-') {
            lines.push(line("del", old_line.to_string(), String::new(), rest));
            old_line += 1;
        } else if raw.starts_with('\\') {
            lines.push(line("meta", String::new(), String::new(), raw));
        } else {
            let rest = raw.strip_prefix(' ').unwrap_or(raw);
            lines.push(line(
                "ctx",
                old_line.to_string(),
                new_line.to_string(),
                rest,
            ));
            old_line += 1;
            new_line += 1;
        }
    }
    (lines, truncated)
}

pub fn apply_git_status(window: &MainWindow, snapshot: &GitStatusSnapshot) {
    window.set_git_state(
        match snapshot.state {
            GitViewState::Ready => "ready",
            GitViewState::Blocked => "blocked",
            GitViewState::NotRepository => "not-repo",
            GitViewState::Failed => "error",
        }
        .into(),
    );
    window.set_git_message(snapshot.message.clone().into());
    window.set_git_branch(snapshot.branch.clone().into());
    let selected = window.get_git_selected().to_string();
    let still_listed = snapshot.files.iter().any(|file| file.path == selected);
    if !still_listed {
        window.set_git_selected(SharedString::default());
        window.set_git_diff_lines(ModelRc::default());
    }
    let rows = snapshot
        .files
        .iter()
        .map(|file| GitFileView {
            path: file.path.clone().into(),
            status: file.status.clone().into(),
            selected: file.path == selected,
        })
        .collect::<Vec<_>>();
    window.set_git_files(ModelRc::new(VecModel::from(rows)));
}

pub fn apply_git_diff(window: &MainWindow, snapshot: &GitDiffSnapshot) {
    if window.get_git_selected().as_str() != snapshot.path {
        return;
    }
    if snapshot.state != GitViewState::Ready {
        window.set_git_diff_lines(ModelRc::new(VecModel::from(vec![DiffLineView {
            kind: "meta".into(),
            old_no: SharedString::default(),
            new_no: SharedString::default(),
            text: snapshot.message.clone().into(),
        }])));
        window.set_git_diff_truncated(false);
        return;
    }
    let (lines, truncated) = parse_diff(&snapshot.diff);
    window.set_git_diff_truncated(truncated || snapshot.truncated);
    window.set_git_diff_lines(ModelRc::new(VecModel::from(lines)));
}

fn browser_block_view(block: &argentum_domain::BrowserBlock) -> RichBlockView {
    let kind = match block.kind {
        BrowserBlockKind::Heading1 => "h1",
        BrowserBlockKind::Heading2 => "h2",
        BrowserBlockKind::Heading3 => "h3",
        BrowserBlockKind::Paragraph => "p",
        BrowserBlockKind::ListItem => "li",
        BrowserBlockKind::Quote => "quote",
        BrowserBlockKind::Code => "code",
        BrowserBlockKind::Rule => "hr",
    };
    let marker = if kind == "li" { "\u{2022}" } else { "" };
    let markup = has_inline_markup(&block.markdown).then_some(block.markdown.as_str());
    make_block(kind, block.text.clone(), markup, "", 0, marker)
}

/// True when the text has formatting beyond escaped literals.
fn has_inline_markup(markdown: &str) -> bool {
    let mut escaped = false;
    for character in markdown.chars() {
        if escaped {
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if matches!(character, '*' | '`' | '[') {
            return true;
        }
    }
    false
}

pub fn apply_browser_page(window: &MainWindow, page: &BrowserPage) {
    window.set_browser_url(page.url.clone().into());
    window.set_browser_title(page.title.clone().into());
    window.set_browser_message(page.message.clone().into());
    window.set_browser_truncated(page.truncated);
    window.set_browser_state(
        match page.state {
            BrowserPageState::Ready => "ready",
            BrowserPageState::Blocked => "blocked",
            BrowserPageState::Failed => "error",
        }
        .into(),
    );
    let rows = page
        .blocks
        .iter()
        .map(browser_block_view)
        .collect::<Vec<_>>();
    window.set_browser_blocks(ModelRc::new(VecModel::from(rows)));
}

/// Release notes are untrusted text, so they go through the Markdown block model.
pub fn set_update_notes(window: &MainWindow, notes: &str) {
    window.set_update_notes(crate::markdown::model(notes));
}

/// An exact count with thousands separators, for limits and ledgers where the
/// precise value matters.
pub(crate) fn grouped_count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(crate) fn compact_count(value: u64) -> String {
    match value {
        0..=999 => value.to_string(),
        1_000..=99_999 => {
            let tenths = (value as f64 / 100.0).round() as u64;
            let (whole, tenth) = (tenths / 10, tenths % 10);
            if tenth == 0 {
                format!("{whole}k")
            } else {
                format!("{whole}.{tenth}k")
            }
        }
        100_000..=999_499 => format!("{}k", (value as f64 / 1_000.0).round() as u64),
        _ => {
            let hundredths = (value as f64 / 10_000.0).round() as u64;
            let (whole, rest) = (hundredths / 100, hundredths % 100);
            match rest {
                0 => format!("{whole}M"),
                rest if rest % 10 == 0 => format!("{whole}.{}M", rest / 10),
                rest => format!("{whole}.{rest:02}M"),
            }
        }
    }
}

/// Tokens by day and model, and every project this database knows.
pub fn apply_usage_report(
    window: &MainWindow,
    daily: &[argentum_domain::UsageDayRow],
    projects: &[argentum_domain::ProjectOverview],
) {
    let days = daily
        .iter()
        .map(|row| UsageDayView {
            day: row.day.clone().into(),
            model: row.model.clone().into(),
            detail: format!(
                "{} {}, {} in{}, {} out",
                row.turns,
                if row.turns == 1 { "turn" } else { "turns" },
                compact_count(row.input_tokens),
                if row.cached_input_tokens > 0 {
                    format!(" ({} cached)", compact_count(row.cached_input_tokens))
                } else {
                    String::new()
                },
                compact_count(row.output_tokens)
            )
            .into(),
        })
        .collect::<Vec<_>>();
    window
        .global::<App>()
        .set_usage_days(ModelRc::new(VecModel::from(days)));
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let rows = projects
        .iter()
        .map(|project| ProjectView {
            name: project.name.clone().into(),
            // Windows verbatim paths open the same folder without the prefix.
            path: project
                .workspace_root
                .strip_prefix(r"\\?\")
                .unwrap_or(&project.workspace_root)
                .to_owned()
                .into(),
            current: project.current,
            detail: format!(
                "{} {}{}{}",
                project.sessions,
                if project.sessions == 1 {
                    "session"
                } else {
                    "sessions"
                },
                project.last_activity.map_or_else(String::new, |at| {
                    let days = (now - at).max(0) / 86_400;
                    match days {
                        0 => ", active today".to_owned(),
                        1 => ", active yesterday".to_owned(),
                        days => format!(", active {days} days ago"),
                    }
                }),
                if project.input_tokens + project.output_tokens > 0 {
                    format!(
                        ", {} in, {} out",
                        compact_count(project.input_tokens),
                        compact_count(project.output_tokens)
                    )
                } else {
                    String::new()
                }
            )
            .into(),
        })
        .collect::<Vec<_>>();
    window
        .global::<App>()
        .set_projects(ModelRc::new(VecModel::from(rows)));
}

/// "12.4k this month of 50k", or without a limit "12.4k this month".
fn month_label(used: u64, limit: Option<u64>) -> String {
    match limit {
        Some(limit) => format!(
            "{} this month of {}",
            compact_count(used),
            compact_count(limit)
        ),
        None => format!("{} this month", compact_count(used)),
    }
}

/// "stopped" at the limit, "warn" from 80% of it, else "ok".
fn spend_state(used: u64, limit: Option<u64>) -> &'static str {
    match limit {
        Some(limit) if used >= limit => "stopped",
        Some(limit) if used.saturating_mul(100) >= limit.saturating_mul(80) => "warn",
        _ => "ok",
    }
}

/// The limit typed in the Usage panel: digits, with optional separators.
/// Empty clears the limit; anything else is not a limit.
pub(crate) fn parse_spend_limit(text: &str) -> Result<Option<u64>, ()> {
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, ' ' | ',' | '_' | '.'))
        .collect();
    if digits.is_empty() {
        return Ok(None);
    }
    match digits.parse::<u64>() {
        Ok(0) | Err(_) => Err(()),
        Ok(limit) => Ok(Some(limit)),
    }
}

/// Providers whose account balance can be read, over HTTPS on their own
/// hosts.
fn reports_balance(endpoint: &str) -> bool {
    argentum_domain::usage_refresh::usage_source(endpoint)
        .is_some_and(argentum_domain::usage_refresh::UsageSource::reports_balance)
}

/// The saved profile whose usage is read: a profile on OpenCode Go (the
/// selected one wins, otherwise the first), or the selected profile when it is
/// on another provider's official host. Usage is never read for a profile the
/// owner has not selected, except OpenCode Go.
pub(crate) fn usage_profile_id_for(window: &MainWindow) -> Option<String> {
    use argentum_domain::usage_refresh::usage_source;
    let profiles = window.get_provider_profiles();
    let usable = (0..profiles.row_count())
        .filter_map(|index| profiles.row_data(index))
        .filter(|profile| match usage_source(profile.endpoint.as_str()) {
            Some(source) => source.read_when_unselected() || profile.selected,
            None => false,
        })
        .collect::<Vec<_>>();
    usable
        .iter()
        .find(|profile| profile.selected)
        .or_else(|| usable.first())
        .map(|profile| profile.id.to_string())
}

/// The heading of the provider's own block in the Usage panel.
fn usage_title(window: &MainWindow, profile_id: &str, has_windows: bool) -> String {
    let profiles = window.get_provider_profiles();
    let source = (0..profiles.row_count())
        .filter_map(|index| profiles.row_data(index))
        .find(|profile| profile.id.as_str() == profile_id)
        .and_then(|profile| {
            argentum_domain::usage_refresh::usage_source(profile.endpoint.as_str())
        });
    match (has_windows, source) {
        (true, Some(source)) => format!("{} LIMITS", source.label().to_uppercase()),
        (true, None) => "LIMITS".to_owned(),
        (false, _) => "ACCOUNT BALANCE".to_owned(),
    }
}

/// Shows the allowance windows and the balance in the Usage panel and the
/// usage rings, or clears both when the provider reported none. When a read
/// fails and earlier values are on screen, they stay and the read note says
/// the read failed.
pub(crate) fn apply_usage(
    window: &MainWindow,
    profile_id: &str,
    report: Option<&argentum_domain::UsageReport>,
    error: &str,
    now_unix_seconds: u64,
) {
    let app = window.global::<crate::App>();
    let ok = error.is_empty();
    let same_profile = app.get_usage_profile_id().as_str() == profile_id;
    let has_values =
        app.get_usage_windows().row_count() > 0 || !app.get_usage_balance_short().is_empty();
    // A failed read keeps the last values and says so in the note.
    if !ok && same_profile && has_values {
        crate::finish_usage_read(window, profile_id, false, now_unix_seconds);
        return;
    }
    crate::finish_usage_read(window, profile_id, ok, now_unix_seconds);
    let balance = report
        .and_then(|report| report.balance.as_ref())
        .filter(|balance| !balance.short.is_empty());
    let usage = report.filter(|report| !report.windows.is_empty());
    if usage.is_none() && balance.is_none() {
        app.set_usage_profile_id("".into());
        app.set_usage_windows(ModelRc::new(VecModel::from(
            Vec::<crate::UsageWindowView>::new(),
        )));
        app.set_usage_summary("".into());
        app.set_usage_read_note("".into());
        app.set_usage_title("".into());
        update_foot(window);
        set_balance(&app, None);
        app.set_usage_note(
            if error.is_empty() {
                ""
            } else {
                "The limits or balance could not be read. Check the key in Settings > Providers."
            }
            .into(),
        );
        return;
    }
    let rows = usage
        .map(|usage| window_views(crate::usage::usage_window_rows(usage, now_unix_seconds), ""))
        .unwrap_or_default();
    app.set_usage_profile_id(profile_id.into());
    app.set_usage_title(usage_title(window, profile_id, !rows.is_empty()).into());
    app.set_usage_windows(ModelRc::new(VecModel::from(rows)));
    app.set_usage_note("".into());
    update_foot(window);
    let mut summary = usage
        .map(|usage| crate::usage::usage_summary(usage, now_unix_seconds))
        .unwrap_or_default();
    if let Some(balance) = balance {
        if !summary.is_empty() {
            summary.push(' ');
        }
        summary.push_str(&format!("Balance {}.", balance.remaining));
    }
    app.set_usage_summary(summary.into());
    set_balance(&app, balance);
}

/// Window rows as the views the panel and the rings use. `prefix` is a source
/// name put before each label in the rings' tooltip, or empty.
fn window_views(
    rows: Vec<crate::usage::UsageWindowRow>,
    prefix: &str,
) -> Vec<crate::UsageWindowView> {
    rows.into_iter()
        .map(|row| crate::UsageWindowView {
            label: if prefix.is_empty() {
                row.label.into()
            } else {
                format!("{prefix} {}", row.label).into()
            },
            short_label: row.short_label.into(),
            detail: row.detail.into(),
            value: row.value.into(),
            fraction: row.fraction,
            reset: row.reset.into(),
            limited: row.limited,
        })
        .collect()
}

/// What the owner's custom usage sources last reported, kept so that a failed
/// read keeps the last values.
struct SourceState {
    id: String,
    label: String,
    url: String,
    report: Option<argentum_domain::UsageReport>,
    error: String,
    /// When its values were last read, in Unix seconds.
    read_at: u64,
}

thread_local! {
    static SOURCES: RefCell<Vec<SourceState>> = const { RefCell::new(Vec::new()) };
}

/// Follows the saved usage sources: new ones are listed, removed ones are
/// dropped, and one whose address changed forgets its values. True when a
/// source has not been read yet.
pub(crate) fn sync_usage_sources(
    window: &MainWindow,
    settings: &argentum_domain::usage_settings::UsageSettings,
    now: u64,
) -> bool {
    let unread = SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        let mut next = Vec::new();
        for config in &settings.sources {
            let kept = sources
                .iter()
                .position(|state| state.id == config.id && state.url == config.url);
            let state = match kept {
                Some(position) => {
                    let mut state = sources.remove(position);
                    state.label.clone_from(&config.label);
                    state
                }
                None => SourceState {
                    id: config.id.clone(),
                    label: config.label.clone(),
                    url: config.url.clone(),
                    report: None,
                    error: String::new(),
                    read_at: 0,
                },
            };
            next.push(state);
        }
        let unread = next
            .iter()
            .any(|state| state.report.is_none() && state.error.is_empty());
        *sources = next;
        unread
    });
    render_usage_sources(window, now);
    unread
}

/// Takes what the sources reported. A source that failed keeps its last
/// values and says the read failed.
pub(crate) fn apply_usage_sources(
    window: &MainWindow,
    readings: &[argentum_domain::usage_settings::UsageSourceReading],
    now: u64,
) {
    SOURCES.with(|sources| {
        let mut sources = sources.borrow_mut();
        for reading in readings {
            let Some(state) = sources.iter_mut().find(|state| state.id == reading.id) else {
                continue;
            };
            if reading.error.is_empty() {
                state.report.clone_from(&reading.report);
                state.error.clear();
                state.read_at = now;
            } else {
                state.error.clone_from(&reading.error);
            }
        }
    });
    render_usage_sources(window, now);
}

/// True when some source has no values and no failed read yet.
pub(crate) fn usage_sources_unread() -> bool {
    SOURCES.with(|sources| {
        sources
            .borrow()
            .iter()
            .any(|state| state.report.is_none() && state.error.is_empty())
    })
}

/// The first letters of a source's name, for the label under its ring: "TG"
/// for "Team gateway", "Lab" for "Lab". At most three characters.
fn source_tag(label: &str) -> String {
    let words = label.split_whitespace().collect::<Vec<_>>();
    if words.len() > 1 {
        words
            .iter()
            .filter_map(|word| word.chars().next())
            .take(3)
            .flat_map(char::to_uppercase)
            .collect()
    } else {
        label.chars().take(3).collect()
    }
}

/// The lines of a balance's breakdown that add something to the headline
/// amount. A line that only says the amount again, such as "Balance: $340.00"
/// or "Remaining: $22.25", is left out.
pub(crate) fn balance_detail_lines(balance: &argentum_domain::AccountBalance) -> Vec<String> {
    let same = |text: &str| {
        let text = text.trim();
        !text.is_empty()
            && (text.eq_ignore_ascii_case(balance.short.trim())
                || text.eq_ignore_ascii_case(balance.remaining.trim()))
    };
    balance
        .lines
        .iter()
        .filter(|line| {
            let value = line
                .split_once(':')
                .map_or(line.as_str(), |(_, value)| value);
            !same(line) && !same(value)
        })
        .cloned()
        .collect()
}

/// Shows every source in the Usage panel, and one ring or amount for them in
/// the usage rings. The tooltip lists each source under its own name.
pub(crate) fn render_usage_sources(window: &MainWindow, now: u64) {
    let app = window.global::<crate::App>();
    let mut views = Vec::new();
    let mut tip = Vec::new();
    // The custom window that is most used, for the one ring in the foot.
    let mut ring: Option<(bool, f32, crate::UsageWindowView)> = None;
    let mut first_amount = String::new();
    let mut spoken = String::new();
    SOURCES.with(|sources| {
        for state in sources.borrow().iter() {
            let report = state.report.as_ref().filter(|report| !report.is_empty());
            let rows = report
                .map(|report| crate::usage::usage_window_rows(report, now))
                .unwrap_or_default();
            let balance = report
                .and_then(|report| report.balance.as_ref())
                .filter(|balance| !balance.short.is_empty());
            if let Some(report) = report {
                let tag = source_tag(&state.label);
                tip.push(crate::UsageTipLine {
                    text: state.label.clone().into(),
                    header: true,
                    limited: false,
                });
                for row in &rows {
                    tip.push(crate::UsageTipLine {
                        text: format!("{}: {}", row.label, row.detail).into(),
                        header: false,
                        limited: row.limited,
                    });
                    let better = ring.as_ref().is_none_or(|(limited, fraction, _)| {
                        (row.limited, row.fraction) > (*limited, *fraction)
                    });
                    if better {
                        ring = Some((
                            row.limited,
                            row.fraction,
                            crate::UsageWindowView {
                                label: format!("{}: {}", state.label, row.label).into(),
                                short_label: tag.clone().into(),
                                detail: row.detail.clone().into(),
                                value: row.value.clone().into(),
                                fraction: row.fraction,
                                reset: row.reset.clone().into(),
                                limited: row.limited,
                            },
                        ));
                    }
                }
                let summary = crate::usage::usage_summary(report, now);
                spoken.push_str(&format!(" {}: {summary}", state.label));
                if let Some(balance) = balance {
                    if first_amount.is_empty() {
                        first_amount.clone_from(&balance.short);
                    }
                    if balance.lines.is_empty() {
                        tip.push(crate::UsageTipLine {
                            text: format!("Balance: {}", balance.remaining).into(),
                            header: false,
                            limited: false,
                        });
                    }
                    for line in &balance.lines {
                        tip.push(crate::UsageTipLine {
                            text: line.clone().into(),
                            header: false,
                            limited: false,
                        });
                    }
                    spoken.push_str(&if summary.is_empty() {
                        format!("balance {}", balance.remaining)
                    } else {
                        format!(". Balance {}", balance.remaining)
                    });
                }
                spoken.push('.');
            }
            let note = match (&state.error, report.is_some()) {
                (error, _) if error.is_empty() => String::new(),
                (_, true) => "The latest read failed. Showing the last values.".to_owned(),
                (_, false) => {
                    "Could not be read. Check the address and the key in Settings.".to_owned()
                }
            };
            let windows = window_views(rows, "");
            views.push(crate::UsageSourceView {
                id: state.id.clone().into(),
                label: state.label.clone().into(),
                title: state.label.to_uppercase().into(),
                url: state.url.clone().into(),
                note: note.into(),
                read_note: if report.is_some() && state.read_at > 0 {
                    format!(
                        "Read {}",
                        argentum_domain::usage_refresh::ago_text(now.saturating_sub(state.read_at))
                    )
                    .into()
                } else {
                    SharedString::default()
                },
                windows: ModelRc::new(VecModel::from(windows)),
                balance_short: balance.map_or("", |balance| balance.short.as_str()).into(),
                balance_lines: ModelRc::new(VecModel::from(
                    balance
                        .map(|balance| {
                            balance_detail_lines(balance)
                                .iter()
                                .map(|line| SharedString::from(line.as_str()))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default(),
                )),
            });
        }
    });
    app.set_usage_sources(ModelRc::new(VecModel::from(views)));
    // An amount stands in for the ring only when no source has a window.
    let has_ring = ring.is_some();
    app.set_usage_extra_windows(ModelRc::new(VecModel::from(
        ring.into_iter()
            .map(|(_, _, view)| view)
            .collect::<Vec<_>>(),
    )));
    app.set_usage_extra_balance(if has_ring {
        "".into()
    } else {
        first_amount.into()
    });
    app.set_usage_tip_lines(ModelRc::new(VecModel::from(tip)));
    app.set_usage_extra_summary(spoken.into());
    update_foot(window);
}

/// The provider's windows that get a ring in the foot: all of them up to
/// three, or two when a source's ring follows. The tooltip lists every one.
pub(crate) fn update_foot(window: &MainWindow) {
    let app = window.global::<crate::App>();
    let limit = if app.get_usage_extra_windows().row_count() > 0 {
        2
    } else {
        3
    };
    let windows = app.get_usage_windows();
    let foot = (0..windows.row_count().min(limit))
        .filter_map(|index| windows.row_data(index))
        .collect::<Vec<_>>();
    app.set_usage_foot_windows(ModelRc::new(VecModel::from(foot)));
}

/// The compact balance and its breakdown, or nothing. The tooltip keeps every
/// line; the Usage panel leaves out the ones that repeat the headline amount.
fn set_balance(app: &crate::App<'_>, balance: Option<&argentum_domain::AccountBalance>) {
    app.set_usage_balance_short(balance.map_or("", |balance| balance.short.as_str()).into());
    let model = |lines: Vec<String>| {
        ModelRc::new(VecModel::from(
            lines
                .iter()
                .map(|line| SharedString::from(line.as_str()))
                .collect::<Vec<_>>(),
        ))
    };
    app.set_usage_balance_lines(model(
        balance
            .map(|balance| balance.lines.clone())
            .unwrap_or_default(),
    ));
    app.set_usage_balance_detail(model(balance.map(balance_detail_lines).unwrap_or_default()));
}
/// The Usage panel's balance line.
pub(crate) fn balance_text(
    balance: Option<&argentum_domain::AccountBalance>,
    error: &str,
) -> String {
    match balance {
        Some(balance) if balance.detail.is_empty() => format!("Balance: {}", balance.remaining),
        Some(balance) => format!("Balance: {}. {}", balance.remaining, balance.detail),
        None if !error.is_empty() => {
            "The balance could not be read. Check the key in Settings > Providers.".into()
        }
        None => "This provider does not report a balance.".into(),
    }
}

/// The Usage panel's rate-limit line for one provider, read at
/// `now_unix_seconds`. Empty when the provider's latest reply carried no
/// request or token window, so nothing is guessed.
pub(crate) fn rate_limits_text(
    limits: Option<&argentum_domain::ProviderRateLimits>,
    now_unix_seconds: u64,
) -> String {
    let Some(limits) = limits.filter(|limits| limits.requests.is_some() || limits.tokens.is_some())
    else {
        return String::new();
    };
    // Each part of the summary goes on its own line: requests, tokens, then
    // how old the reply is.
    limits
        .summary(now_unix_seconds)
        .split(". ")
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect::<String>()
            })
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn apply_provider_usage(window: &MainWindow, rows: &[ProviderUsageRow]) {
    let profiles = window.get_provider_profiles();
    let label_for = |id: &str| {
        (0..profiles.row_count())
            .filter_map(|index| profiles.row_data(index))
            .find(|profile| profile.id.as_str() == id)
    };
    let total = rows.iter().map(|row| row.total_tokens).sum::<u64>();
    let selected = window.get_provider_id();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let views = rows
        .iter()
        .map(|row| {
            let profile = label_for(&row.profile_id);
            ProviderUsageView {
                id: row.profile_id.clone().into(),
                label: profile.as_ref().map_or_else(
                    || row.profile_id.clone().into(),
                    |profile| profile.label.clone(),
                ),
                model: profile
                    .as_ref()
                    .map_or_else(SharedString::default, |profile| profile.model.clone()),
                turns: format!(
                    "{} {}",
                    row.turns,
                    if row.turns == 1 { "turn" } else { "turns" }
                )
                .into(),
                input: compact_count(row.input_tokens).into(),
                output: compact_count(row.output_tokens).into(),
                total: compact_count(row.total_tokens).into(),
                month: month_label(row.month_tokens, row.monthly_limit).into(),
                spend_state: spend_state(row.month_tokens, row.monthly_limit).into(),
                limit: row
                    .monthly_limit
                    .map_or_else(SharedString::default, |limit| limit.to_string().into()),
                rate_limits: rate_limits_text(row.rate_limits.as_ref(), now).into(),
                has_balance: profile
                    .as_ref()
                    .is_some_and(|profile| reports_balance(profile.endpoint.as_str())),
                compaction: if row.compaction_tokens == 0 {
                    SharedString::default()
                } else {
                    format!("{} for compaction", compact_count(row.compaction_tokens)).into()
                },
                share: if total == 0 {
                    0.0
                } else {
                    row.total_tokens as f32 / total as f32
                },
                selected: selected.as_str() == row.profile_id,
            }
        })
        .collect::<Vec<_>>();
    window.set_usage_total(if rows.is_empty() {
        SharedString::default()
    } else {
        format!("{} tokens reported", compact_count(total)).into()
    });
    window.set_usage_state("ready".into());
    window.set_usage_rows(ModelRc::new(VecModel::from(views)));
}

pub fn apply_ui_change(
    window: &MainWindow,
    preferences: &UiPreferences,
    source: UiChangeSource,
    summary: &str,
    undo: Option<&UiPatch>,
) {
    apply_preferences(window, preferences);
    window
        .global::<crate::App>()
        .set_thinking_mode(preferences.thinking.id().into());
    record_ui_change(window, source, summary, undo);
    if source == UiChangeSource::Agent {
        window.set_ui_last_agent_change(summary.into());
        window.set_toast_text(format!("Agent changed: {summary}").into());
        window.set_toast_undo_token(
            undo.and_then(|patch| serde_json::to_string(patch).ok())
                .unwrap_or_default()
                .into(),
        );
    }
}

/// Changes kept in the history at most.
const MAX_UI_HISTORY: usize = 20;

thread_local! {
    /// Set while an undo from the history is on its way, so the change it
    /// makes is not added to the history as a new one.
    static UNDO_IN_FLIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The part of a change summary that names what changed, so a slider drag
/// becomes one entry: "text size 110%" and "text size 115%" are the same kind.
fn change_kind(summary: &str) -> &str {
    summary
        .split(|character: char| character.is_ascii_digit() || character == '#')
        .next()
        .unwrap_or(summary)
        .trim()
}

/// Adds a change to the newest end of the history. A run of changes to the
/// same setting by the same source keeps the first undo, so one Undo returns
/// to where the run of changes began.
fn record_ui_change(
    window: &MainWindow,
    source: UiChangeSource,
    summary: &str,
    undo: Option<&UiPatch>,
) {
    if UNDO_IN_FLIGHT.with(|flag| flag.replace(false)) {
        return;
    }
    let (Some(undo), false) = (undo, summary.is_empty() || summary == "no change") else {
        return;
    };
    let Ok(token) = serde_json::to_string(undo) else {
        return;
    };
    let by: SharedString = match source {
        UiChangeSource::Agent => "The agent".into(),
        UiChangeSource::User => "You".into(),
    };
    let app = window.global::<crate::App>();
    let mut entries = app.get_ui_history().iter().collect::<Vec<_>>();
    match entries.first_mut() {
        Some(latest) if latest.by == by && change_kind(&latest.summary) == change_kind(summary) => {
            latest.summary = summary.into();
        }
        _ => entries.insert(
            0,
            crate::UiChangeView {
                summary: summary.into(),
                by,
                token: token.into(),
            },
        ),
    }
    entries.truncate(MAX_UI_HISTORY);
    app.set_ui_history(ModelRc::new(VecModel::from(entries)));
}

#[derive(Default)]
struct BrowserHistory {
    entries: Vec<String>,
    position: usize,
}

impl BrowserHistory {
    fn visit(&mut self, url: String) {
        if self.entries.get(self.position) == Some(&url) {
            return;
        }
        if !self.entries.is_empty() {
            self.entries.truncate(self.position + 1);
        }
        self.entries.push(url);
        self.position = self.entries.len() - 1;
    }

    fn can_back(&self) -> bool {
        self.position > 0
    }

    fn can_forward(&self) -> bool {
        self.position + 1 < self.entries.len()
    }

    fn current(&self) -> Option<&String> {
        self.entries.get(self.position)
    }
}

fn palette_items(window: &MainWindow, query: &str) -> Vec<PaletteItemView> {
    let needle = query.trim().to_ascii_lowercase();
    let mut items = Vec::new();
    // A typed command, in the same words as the CLI, comes first. It only maps
    // onto actions the interface already offers.
    if let Some(parsed) = parse_palette_command(query, &palette_context(window)) {
        items.push(match parsed {
            Ok(command) => PaletteItemView {
                id: format!("run:{}", query.trim()).into(),
                label: command.describe().into(),
                detail: "Command. Press Enter to run it.".into(),
                icon: "terminal".into(),
            },
            Err(problem) => PaletteItemView {
                id: SharedString::default(),
                label: problem.into(),
                detail: PALETTE_COMMAND_HELP.into(),
                icon: "triangle-alert".into(),
            },
        });
    }
    // A phone has no keyboard shortcuts, so the hint would only mislead.
    let touch = window.global::<App>().get_touch_device();
    let shortcut = |keys: &str| -> String {
        if touch {
            String::new()
        } else {
            keys.to_owned()
        }
    };
    let mut add = |id: String, label: String, detail: String, icon: &str| {
        let matches = needle.is_empty()
            || label.to_ascii_lowercase().contains(&needle)
            || detail.to_ascii_lowercase().contains(&needle);
        if matches {
            items.push(PaletteItemView {
                id: id.into(),
                label: label.into(),
                detail: detail.into(),
                icon: icon.into(),
            });
        }
    };
    add(
        "cmd:new".into(),
        "New chat".into(),
        shortcut("Ctrl+N"),
        "new-task",
    );
    add(
        "cmd:settings".into(),
        "Open settings".into(),
        shortcut("Ctrl+,"),
        "settings",
    );
    add(
        "cmd:modules".into(),
        "Choose modules".into(),
        "Turn parts of the interface on or off".into(),
        "boxes",
    );
    add(
        "cmd:updates".into(),
        "Check for updates".into(),
        "Open the Updates page".into(),
        "refresh",
    );
    add(
        "cmd:appearance".into(),
        "Change appearance".into(),
        "Theme, density, and text size".into(),
        "sparkles",
    );
    let surfaces = window.get_harness_surfaces();
    for surface in (0..surfaces.row_count()).filter_map(|index| surfaces.row_data(index)) {
        if !surface.configurable {
            continue;
        }
        let verb = if surface.visible {
            "Turn off"
        } else {
            "Turn on"
        };
        add(
            format!("module:{}:{}", surface.id, !surface.visible),
            format!("{verb} {}", surface.label),
            "Module".into(),
            &surface.icon,
        );
    }
    for preset in UI_PRESETS {
        add(
            format!("theme:{}", preset.id),
            format!("Theme: {}", preset.label),
            preset.detail.into(),
            "sparkles",
        );
    }
    let sessions = window.get_session_items();
    for session in (0..sessions.row_count())
        .filter_map(|index| sessions.row_data(index))
        .take(40)
    {
        add(
            format!("session:{}", session.id),
            session.title.to_string(),
            "Session".into(),
            "sessions",
        );
    }
    items.truncate(60);
    items
}

fn clamp_step(current: i32, delta: i32, (min, max): (u16, u16)) -> u16 {
    (current + delta).clamp(i32::from(min), i32::from(max)) as u16
}

/// Connect the callbacks only the workbench uses.
pub fn connect<F>(window: &MainWindow, dispatch: F)
where
    F: Fn(AppCommand) + Clone + 'static,
{
    let app = window.global::<App>();
    window.set_theme_presets(theme_preset_model(argentum_domain::DEFAULT_UI_PRESET));

    let patch_dispatch = dispatch.clone();
    let send_patch = move |patch: UiPatch| {
        patch_dispatch(AppCommand::UpdateUiPreferences {
            patch: Box::new(patch),
        });
    };

    // First run.
    {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_first_run_choose(move |preset| {
            let Some(window) = weak.upgrade() else { return };
            let Some(kind) = crate::provider_kind_from_id(preset.kind.as_str()) else {
                window.set_first_run_error("This provider type is not available.".into());
                return;
            };
            window.set_first_run_error(SharedString::default());
            if preset.endpoint.trim().is_empty() {
                let app = window.global::<App>();
                app.set_provider_draft_label(preset.label.clone());
                app.set_provider_draft_endpoint("http://".into());
                app.set_provider_draft_model(SharedString::default());
                app.set_provider_endpoint_error(SharedString::default());
                app.set_provider_model_error(SharedString::default());
                window.set_first_run_stage("server".into());
                return;
            }
            window.set_first_run_stage(if preset.needs_key { "key" } else { "modules" }.into());
            dispatch(AppCommand::SaveProviderProfile {
                profile: argentum_domain::ProviderProfile {
                    id: preset.id.to_string(),
                    label: preset.label.to_string(),
                    kind,
                    endpoint: preset.endpoint.to_string(),
                    model: preset.model.to_string(),
                    selected: true,
                },
            });
            dispatch(AppCommand::ListHarnessState);
        });
    }
    {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_first_run_save_server(move |endpoint, model, context| {
            let Some(window) = weak.upgrade() else { return };
            let problem = [
                crate::validate_provider_endpoint(endpoint.as_str()),
                crate::validate_provider_model(model.as_str()),
            ]
            .into_iter()
            .find(|problem| !problem.is_empty());
            if let Some(problem) = problem {
                window.set_first_run_error(problem.into());
                return;
            }
            // A hosted (HTTPS) route can size itself. Argentum never guesses for
            // the owner's own HTTP server, so that one needs the size here:
            // saved without it, every later message would be refused.
            let hosted = endpoint.trim().to_ascii_lowercase().starts_with("https://");
            let limits = match (!(hosted && context.trim().is_empty()))
                .then(|| first_run_server_limits(context.as_str()))
                .transpose()
            {
                Ok(limits) => limits,
                Err(error) => {
                    window.set_first_run_error(error.into());
                    return;
                }
            };
            window.set_first_run_error(SharedString::default());
            let profile_id = "custom".to_owned();
            dispatch(AppCommand::SaveProviderProfile {
                profile: argentum_domain::ProviderProfile {
                    id: profile_id.clone(),
                    label: window
                        .global::<App>()
                        .get_provider_draft_label()
                        .to_string(),
                    kind: argentum_domain::ProviderKind::OpenAiCompatible,
                    endpoint: endpoint.trim().to_owned(),
                    model: model.trim().to_owned(),
                    selected: true,
                },
            });
            if let Some(limits) = limits {
                crate::defer_until_profile_saved(
                    profile_id.clone(),
                    AppCommand::SaveProviderBudget { profile_id, limits },
                );
            }
            dispatch(AppCommand::ListHarnessState);
            window.set_first_run_stage("modules".into());
        });
    }
    {
        let send_patch = send_patch.clone();
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_first_run_finish(move || {
            if let Some(window) = weak.upgrade() {
                window.set_first_run_open(false);
                // A phone starts on the conversation, not a full-screen panel.
                if window.global::<App>().get_touch_device() {
                    window.set_inspector_collapsed(true);
                }
                window
                    .global::<App>()
                    .set_composer_focus_tick(window.global::<App>().get_composer_focus_tick() + 1);
            }
            send_patch(UiPatch {
                first_run_complete: Some(true),
                ..UiPatch::default()
            });
            // First run offers to import from other agents, if anything is
            // there. The scan only reads; nothing is imported until ticked.
            if let Some(window) = weak.upgrade() {
                window.global::<App>().set_import_offer_pending(true);
            }
            dispatch(AppCommand::ScanImports);
        });
    }

    // Panel.
    {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_set_panel_visible(move |visible| {
            let Some(window) = weak.upgrade() else { return };
            if !visible {
                dispatch(AppCommand::SetInspectorSurface { surface: None });
                return;
            }
            let active = window.get_active_inspector();
            let modes = window.get_inspector_modes();
            let target = if (0..modes.row_count())
                .filter_map(|index| modes.row_data(index))
                .any(|mode| mode.id == active)
            {
                Some(active)
            } else {
                modes.row_data(0).map(|mode| mode.id)
            };
            if let Some(surface) = target.and_then(|id| SurfaceId::from_id(id.as_str())) {
                dispatch(AppCommand::SetInspectorSurface {
                    surface: Some(surface),
                });
            }
        });
    }
    {
        let send_patch = send_patch.clone();
        app.on_persist_layout(move |sidebar, panel| {
            send_patch(UiPatch {
                sidebar_width: Some(sidebar.round() as u16),
                panel_width: Some(panel.round() as u16),
                ..UiPatch::default()
            });
        });
    }

    // Git.
    {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_git_refresh(move || {
            if let Some(window) = weak.upgrade() {
                window.set_git_state("loading".into());
            }
            dispatch(AppCommand::RefreshGitStatus);
        });
    }
    {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_git_select(move |path| {
            if let Some(window) = weak.upgrade() {
                window.set_git_selected(path.clone());
                window.set_git_diff_lines(ModelRc::default());
                let files = window.get_git_files();
                let rows = (0..files.row_count())
                    .filter_map(|index| files.row_data(index))
                    .map(|mut file| {
                        file.selected = file.path == path;
                        file
                    })
                    .collect::<Vec<_>>();
                window.set_git_files(ModelRc::new(VecModel::from(rows)));
            }
            dispatch(AppCommand::LoadGitFileDiff {
                path: path.to_string(),
            });
        });
    }

    // Browser.
    let history = Rc::new(RefCell::new(BrowserHistory::default()));
    let navigate = {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        let history = history.clone();
        Rc::new(move |url: String, record: bool| {
            let Some(window) = weak.upgrade() else { return };
            let url = url.trim().to_owned();
            if url.is_empty() {
                return;
            }
            let mut history = history.borrow_mut();
            if record {
                history.visit(url.clone());
            }
            window.set_browser_can_back(history.can_back());
            window.set_browser_can_forward(history.can_forward());
            window.set_browser_state("loading".into());
            window.set_browser_url(url.clone().into());
            dispatch(AppCommand::BrowserNavigate { url });
        })
    };
    {
        let navigate = navigate.clone();
        app.on_browser_go(move |url| navigate(url.to_string(), true));
    }
    {
        let navigate = navigate.clone();
        let history = history.clone();
        app.on_browser_back(move || {
            let target = {
                let mut history = history.borrow_mut();
                if !history.can_back() {
                    return;
                }
                history.position -= 1;
                history.current().cloned()
            };
            if let Some(url) = target {
                navigate(url, false);
            }
        });
    }
    {
        let navigate = navigate.clone();
        let history = history.clone();
        app.on_browser_forward(move || {
            let target = {
                let mut history = history.borrow_mut();
                if !history.can_forward() {
                    return;
                }
                history.position += 1;
                history.current().cloned()
            };
            if let Some(url) = target {
                navigate(url, false);
            }
        });
    }
    {
        let navigate = navigate.clone();
        let history = history.clone();
        app.on_browser_reload(move || {
            let target = history.borrow().current().cloned();
            if let Some(url) = target {
                navigate(url, false);
            }
        });
    }
    {
        // Links in chat come from a model. They only ever open in the reader, on a
        // direct click, and never hand off to another program.
        let navigate = navigate.clone();
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_open_link(move |url| {
            let Some(window) = weak.upgrade() else { return };
            let surfaces = window.get_harness_surfaces();
            let browser_unavailable = (0..surfaces.row_count())
                .filter_map(|index| surfaces.row_data(index))
                .any(|surface| {
                    surface.id == SurfaceId::Browser.id() && surface.state == "unavailable"
                });
            if browser_unavailable {
                window.set_toast_undo_token(SharedString::default());
                window.set_toast_text(
                    "Links will open in the Browser module, which is coming soon.".into(),
                );
                return;
            }
            let modes = window.get_inspector_modes();
            let browser_on = (0..modes.row_count())
                .filter_map(|index| modes.row_data(index))
                .any(|mode| mode.id == SurfaceId::Browser.id());
            if !browser_on {
                window.set_toast_undo_token(SharedString::default());
                window.set_toast_text("Turn on the Browser module to open links here.".into());
                return;
            }
            dispatch(AppCommand::SetInspectorSurface {
                surface: Some(SurfaceId::Browser),
            });
            navigate(url.to_string(), true);
        });
    }

    // Usage.
    {
        let dispatch = dispatch.clone();
        let weak = window.as_weak();
        app.on_usage_refresh(move || {
            let mut go_profile = None;
            if let Some(window) = weak.upgrade() {
                window.set_usage_state("loading".into());
                go_profile = usage_profile_id_for(&window);
            }
            dispatch(AppCommand::LoadProviderUsage);
            // OpenCode Go limits are read when Usage opens or is reloaded, unless
            // a read is already waiting for its answer. So are the custom sources.
            if let Some(profile_id) = go_profile {
                crate::request_usage(&profile_id);
            }
            crate::request_usage_sources();
        });
    }

    // Appearance.
    {
        let send_patch = send_patch.clone();
        app.on_ui_set_preset(move |preset| {
            send_patch(UiPatch {
                preset: Some(preset.to_string()),
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        app.on_ui_set_density(move |density| {
            let density = match density.as_str() {
                "compact" => UiDensity::Compact,
                "spacious" => UiDensity::Spacious,
                _ => UiDensity::Comfortable,
            };
            send_patch(UiPatch {
                density: Some(density),
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        let weak = window.as_weak();
        app.on_ui_step_font(move |delta| {
            let Some(window) = weak.upgrade() else { return };
            send_patch(UiPatch {
                font_percent: Some(clamp_step(
                    window.get_ui_font_percent(),
                    delta,
                    UI_FONT_PERCENT_RANGE,
                )),
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        let weak = window.as_weak();
        app.on_ui_step_radius(move |delta| {
            let Some(window) = weak.upgrade() else { return };
            send_patch(UiPatch {
                radius_percent: Some(clamp_step(
                    window.get_ui_radius_percent(),
                    delta,
                    UI_RADIUS_PERCENT_RANGE,
                )),
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        app.on_ui_set_panel_side(move |left| {
            send_patch(UiPatch {
                panel_side: Some(if left {
                    UiPanelSide::Left
                } else {
                    UiPanelSide::Right
                }),
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        app.on_ui_set_user_bubbles(move |on| {
            send_patch(UiPatch {
                user_bubbles: Some(on),
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        app.on_ui_reset(move || {
            send_patch(UiPatch {
                reset: true,
                ..UiPatch::default()
            });
        });
    }
    {
        let send_patch = send_patch.clone();
        let weak = window.as_weak();
        let history_patch = send_patch.clone();
        let history_window = window.as_weak();
        let spend_dispatch = dispatch.clone();
        let spend_window = window.as_weak();
        app.on_set_spend_limit(
            move |profile_id, text| match parse_spend_limit(text.as_str()) {
                Ok(monthly_tokens) => spend_dispatch(AppCommand::SetProviderSpendLimit {
                    profile_id: profile_id.to_string(),
                    monthly_tokens,
                }),
                Err(()) => {
                    if let Some(window) = spend_window.upgrade() {
                        window.set_toast_text(
                            "A monthly limit is a whole number of tokens, such as 500000.".into(),
                        );
                    }
                }
            },
        );
        // Prices and the status bar are the owner's settings, kept on this
        // computer. Each change saves the whole document once.
        let price_dispatch = dispatch.clone();
        let price_window = window.as_weak();
        app.on_save_model_price(move |model, input, cached, output| {
            let Some(window) = price_window.upgrade() else {
                return;
            };
            let app = window.global::<crate::App>();
            match crate::settings_with_price(
                crate::current_usage_settings(),
                model.as_str(),
                input.as_str(),
                cached.as_str(),
                output.as_str(),
            ) {
                Ok(settings) => {
                    app.set_usage_settings_error(SharedString::default());
                    price_dispatch(AppCommand::SaveUsageSettings { settings });
                }
                Err(message) => app.set_usage_settings_error(message.into()),
            }
        });
        let currency_dispatch = dispatch.clone();
        let currency_window = window.as_weak();
        app.on_set_usage_currency(move |currency| {
            let Some(window) = currency_window.upgrade() else {
                return;
            };
            let mut settings = crate::current_usage_settings();
            settings.currency = currency.trim().to_owned();
            match settings.validate() {
                Ok(()) => {
                    window
                        .global::<crate::App>()
                        .set_usage_settings_error(SharedString::default());
                    currency_dispatch(AppCommand::SaveUsageSettings { settings });
                }
                Err(message) => window
                    .global::<crate::App>()
                    .set_usage_settings_error(message.into()),
            }
        });
        let refresh_dispatch = dispatch.clone();
        app.on_set_usage_refresh(move |minutes| {
            let mut settings = crate::current_usage_settings();
            settings.refresh_minutes = u32::try_from(minutes).unwrap_or(0);
            if settings.validate().is_ok() {
                refresh_dispatch(AppCommand::SaveUsageSettings { settings });
            }
        });
        let status_dispatch = dispatch.clone();
        app.on_set_status_item(move |id, shown| {
            let Some(item) = argentum_domain::usage_settings::StatusBarItem::from_id(id.as_str())
            else {
                return;
            };
            let mut settings = crate::current_usage_settings();
            settings.status_bar.retain(|existing| *existing != item);
            if shown {
                settings.status_bar.push(item);
                settings.status_bar.sort();
            }
            status_dispatch(AppCommand::SaveUsageSettings { settings });
        });
        let balance_dispatch = dispatch.clone();
        let balance_window = window.as_weak();
        app.on_load_balance(move |profile_id| {
            if let Some(window) = balance_window.upgrade() {
                let app = window.global::<crate::App>();
                app.set_balance_profile_id(profile_id.clone());
                app.set_balance_text("Checking the balance".into());
            }
            balance_dispatch(AppCommand::LoadProviderBalance {
                profile_id: profile_id.to_string(),
            });
        });
        app.on_undo_ui_change(move |index| {
            let Some(window) = history_window.upgrade() else {
                return;
            };
            let app = window.global::<crate::App>();
            let mut entries = app.get_ui_history().iter().collect::<Vec<_>>();
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            if index >= entries.len() {
                return;
            }
            let entry = entries.remove(index);
            app.set_ui_history(ModelRc::new(VecModel::from(entries)));
            if let Ok(patch) = serde_json::from_str::<UiPatch>(entry.token.as_str()) {
                UNDO_IN_FLIGHT.with(|flag| flag.set(true));
                history_patch(patch);
            }
        });
        app.on_toast_undo(move || {
            let Some(window) = weak.upgrade() else { return };
            let token = window.get_toast_undo_token();
            window.set_toast_undo_token(SharedString::default());
            window.set_toast_text(SharedString::default());
            if let Ok(patch) = serde_json::from_str::<UiPatch>(token.as_str()) {
                let app = window.global::<crate::App>();
                let entries = app
                    .get_ui_history()
                    .iter()
                    .filter(|entry| entry.token != token)
                    .collect::<Vec<_>>();
                app.set_ui_history(ModelRc::new(VecModel::from(entries)));
                UNDO_IN_FLIGHT.with(|flag| flag.set(true));
                send_patch(patch);
            }
        });
    }

    // Command palette.
    {
        let weak = window.as_weak();
        app.on_palette_query(move |query| {
            if let Some(window) = weak.upgrade() {
                let items = palette_items(&window, query.as_str());
                window.set_palette_items(ModelRc::new(VecModel::from(items)));
            }
        });
    }
    {
        let dispatch = dispatch.clone();
        let send_patch = send_patch.clone();
        let weak = window.as_weak();
        app.on_palette_run(move |id| {
            let Some(window) = weak.upgrade() else { return };
            let app = window.global::<App>();
            match id.split_once(':') {
                Some(("cmd", "new")) => dispatch(AppCommand::NewSession),
                Some(("cmd", "settings")) => app.invoke_open_settings(),
                Some(("cmd", "modules")) => {
                    window.set_settings_section("modules".into());
                    app.invoke_open_settings();
                }
                Some(("cmd", "updates")) => {
                    window.set_settings_section("updates".into());
                    app.invoke_open_settings();
                }
                Some(("cmd", "appearance")) => {
                    window.set_settings_section("appearance".into());
                    app.invoke_open_settings();
                }
                Some(("module", rest)) => {
                    if let Some((module, on)) = rest.rsplit_once(':') {
                        if let Some(surface) = SurfaceId::from_id(module) {
                            dispatch(AppCommand::SetSurfaceVisibility {
                                surface,
                                visible: on == "true",
                            });
                        }
                    }
                }
                Some(("theme", preset)) => send_patch(UiPatch {
                    preset: Some(preset.to_owned()),
                    ..UiPatch::default()
                }),
                Some(("session", session)) => app.invoke_select_session(session.into()),
                Some(("run", input)) => {
                    match parse_palette_command(input, &palette_context(&window)) {
                        Some(Ok(command)) => {
                            run_palette_command(&window, &dispatch, &send_patch, command)
                        }
                        _ => tracing::warn!("palette command was rejected when run"),
                    }
                }
                _ => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_lines_carry_their_numbers() {
        let (lines, truncated) = parse_diff(
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3,2 +3,2 @@ fn a\n keep\n-old\n+new\n",
        );
        assert!(!truncated);
        let shape = lines
            .iter()
            .map(|line| {
                (
                    line.kind.to_string(),
                    line.old_no.to_string(),
                    line.new_no.to_string(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(shape[0], ("hunk".to_owned(), String::new(), String::new()));
        assert_eq!(shape[1], ("ctx".to_owned(), "3".to_owned(), "3".to_owned()));
        assert_eq!(shape[2], ("del".to_owned(), "4".to_owned(), String::new()));
        assert_eq!(shape[3], ("add".to_owned(), String::new(), "4".to_owned()));
    }

    #[test]
    fn diff_line_count_is_bounded() {
        let source = "+x\n".repeat(MAX_DIFF_LINES + 5);
        let (lines, truncated) = parse_diff(&source);
        assert_eq!(lines.len(), MAX_DIFF_LINES);
        assert!(truncated);
    }

    #[test]
    fn malformed_hunks_do_not_panic() {
        let _ = parse_diff("@@\n@@ x\n@@ -a +b @@\n");
    }

    #[test]
    fn project_names_read_as_proper_names() {
        assert_eq!(display_project_name("argentum"), "Argentum");
        assert_eq!(display_project_name("Argentum"), "Argentum");
        assert_eq!(display_project_name("iOS"), "iOS");
        assert_eq!(display_project_name("my-app"), "My-app");
        assert_eq!(display_project_name(""), "");
    }

    #[test]
    fn counts_read_compactly() {
        assert_eq!(grouped_count(1_234_567), "1,234,567");
        assert_eq!(grouped_count(999), "999");
        assert_eq!(compact_count(950), "950");
        assert_eq!(compact_count(12_345), "12.3k");
        assert_eq!(compact_count(2_500_000), "2.5M");
        assert_eq!(compact_count(200_000), "200k");
        assert_eq!(compact_count(41_800), "41.8k");
        assert_eq!(compact_count(1_000), "1k");
        assert_eq!(compact_count(99_960), "100k");
        assert_eq!(compact_count(999_600), "1M");
        assert_eq!(compact_count(1_234_567), "1.23M");
    }

    #[test]
    fn browser_history_truncates_forward_entries() {
        let mut history = BrowserHistory::default();
        history.visit("a".into());
        history.visit("b".into());
        history.position -= 1;
        assert!(history.can_forward());
        history.visit("c".into());
        assert_eq!(history.entries, ["a", "c"]);
        assert!(!history.can_forward());
        assert!(history.can_back());
    }

    #[test]
    fn escaped_text_is_not_treated_as_markup() {
        assert!(!has_inline_markup(r"a \*b\* \[c\]\(d\)"));
        assert!(has_inline_markup("a **b**"));
        assert!(has_inline_markup("[a](https://x.test)"));
    }

    #[test]
    fn every_icon_the_shell_names_exists() {
        let icons = include_str!("../../../ui/components/icon.slint");
        let sources = [
            include_str!("../../../ui/workbench/chat.slint"),
            include_str!("../../../ui/workbench/kit.slint"),
            include_str!("../../../ui/workbench/panels.slint"),
            include_str!("../../../ui/workbench/provider.slint"),
            include_str!("../../../ui/workbench/settings.slint"),
            include_str!("../../../ui/workbench/shell.slint"),
        ];
        for source in sources {
            // The name of a `Fact` row is its label, and it has no icon.
            for line in source.lines().filter(|line| !line.contains("Fact { ")) {
                for prefix in ["icon: ", "name: "] {
                    let mut rest = line;
                    while let Some(at) = rest.find(prefix) {
                        rest = &rest[at + prefix.len()..];
                        // Up to the end of the value, which may be conditional.
                        let value = rest.split([';', ',']).next().unwrap_or_default();
                        let parts = value.split('"').collect::<Vec<_>>();
                        for pair in parts.chunks(2) {
                            let [before, name] = pair else { continue };
                            // A string after a comparison is a condition, not an icon.
                            let before = before.trim_end();
                            if before.ends_with("==") || before.ends_with("!=") {
                                continue;
                            }
                            assert!(
                                icons.contains(&format!("\"{name}\"")),
                                "icon '{name}' is not in the icon set: {line}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_surface_has_an_icon_the_icon_set_knows() {
        let source = include_str!("../../../ui/components/icon.slint");
        for surface in SurfaceId::ALL {
            let icon = surface_icon(surface);
            assert!(
                source.contains(&format!("\"{icon}\"")),
                "no icon named {icon}"
            );
        }
    }
}

/// Budget limits for a server the owner described at first run. The owner gives
/// the context size; the output and safety reserves are derived from it.
fn first_run_server_limits(context: &str) -> Result<[u64; 5], String> {
    let total = context
        .trim()
        .replace(['_', ','], "")
        .parse::<u64>()
        .map_err(|_| "Enter the context size as a whole number of tokens.".to_owned())?;
    if !(4_096..=10_000_000).contains(&total) {
        return Err("Enter a context size between 4096 and 10000000 tokens.".into());
    }
    // Requests are estimated conservatively, so the answer reserve stays small
    // to leave room for instructions and tool definitions.
    let output = (total / 8).min(8_192);
    let uncertainty = (total / 32).clamp(128, 4_096);
    crate::parse_provider_budget_limits(
        &total.to_string(),
        &total.to_string(),
        &output.to_string(),
        &output.to_string(),
        &uncertainty.to_string(),
    )
}

#[cfg(test)]
mod first_run_server_tests {
    use super::first_run_server_limits;

    #[test]
    fn a_context_size_becomes_valid_budget_limits() {
        assert_eq!(
            first_run_server_limits("32768"),
            Ok([32_768, 32_768, 4_096, 4_096, 1_024])
        );
        assert_eq!(
            first_run_server_limits(" 8_192 "),
            Ok([8_192, 8_192, 1_024, 1_024, 256])
        );
        assert!(first_run_server_limits("1000").is_err());
        assert!(first_run_server_limits("lots").is_err());
    }
}

const PALETTE_COMMAND_HELP: &str = "Commands: new, settings <page>, open <panel>, compact, provider use <id>, provider context <tokens>, module on|off <id>, theme <name>";

const SETTINGS_PAGES: [&str; 11] = [
    "providers",
    "workspace",
    "modules",
    "appearance",
    "verification",
    "tools",
    "capabilities",
    "diagnostics",
    "permissions",
    "updates",
    "about",
];

/// What a typed command may refer to, read from the window.
#[derive(Debug, Default)]
struct PaletteContext {
    profiles: Vec<(String, String)>,
    current_profile: String,
    advanced_context: bool,
    /// Modules the owner may turn on or off in this build.
    configurable_modules: Vec<String>,
    /// Modules that are on now.
    visible_modules: Vec<String>,
}

fn palette_context(window: &MainWindow) -> PaletteContext {
    let profiles = window.get_provider_profiles();
    PaletteContext {
        profiles: (0..profiles.row_count())
            .filter_map(|index| profiles.row_data(index))
            .map(|profile| (profile.id.to_string(), profile.label.to_string()))
            .collect(),
        current_profile: window.get_provider_id().to_string(),
        advanced_context: window.global::<App>().get_advanced_context(),
        configurable_modules: {
            let surfaces = window.get_harness_surfaces();
            (0..surfaces.row_count())
                .filter_map(|index| surfaces.row_data(index))
                .filter(|surface| surface.configurable)
                .map(|surface| surface.id.to_string())
                .collect()
        },
        visible_modules: {
            let surfaces = window.get_harness_surfaces();
            (0..surfaces.row_count())
                .filter_map(|index| surfaces.row_data(index))
                .filter(|surface| surface.visible)
                .map(|surface| surface.id.to_string())
                .collect()
        },
    }
}

#[derive(Debug, PartialEq)]
enum PaletteCommand {
    NewChat,
    Settings(&'static str),
    UseProvider {
        id: String,
        label: String,
    },
    ProviderContext {
        profile: String,
        limits: [u64; 5],
    },
    Module {
        surface: SurfaceId,
        visible: bool,
    },
    Theme {
        id: &'static str,
        label: &'static str,
    },
    OpenPanel(SurfaceId),
    /// Compaction loses detail, so this opens its confirmation.
    Compact,
}

impl PaletteCommand {
    fn describe(&self) -> String {
        match self {
            Self::NewChat => "Start a new chat".into(),
            Self::Settings(page) => format!("Open Settings > {page}"),
            Self::UseProvider { label, .. } => format!("Use {label}"),
            Self::ProviderContext { limits, .. } => {
                format!("Set the context size to {} tokens", limits[0])
            }
            Self::Module { surface, visible } => format!(
                "Turn {} the {} module",
                if *visible { "on" } else { "off" },
                surface.label()
            ),
            Self::Theme { label, .. } => format!("Use the {label} theme"),
            Self::OpenPanel(surface) => format!("Show the {} panel", surface.label()),
            Self::Compact => "Review compaction in Settings > Diagnostics".into(),
        }
    }
}

/// `None` when the input is not a command, so the palette searches instead.
fn parse_palette_command(
    input: &str,
    context: &PaletteContext,
) -> Option<Result<PaletteCommand, String>> {
    let words = input.split_whitespace().collect::<Vec<_>>();
    let verb = words.first()?.to_ascii_lowercase();
    let rest = &words[1..];
    let command = match (verb.as_str(), rest) {
        ("new", []) => Ok(PaletteCommand::NewChat),
        ("compact", []) => Ok(PaletteCommand::Compact),
        ("open", [name]) => {
            let id = name.to_ascii_lowercase();
            match SurfaceId::from_id(&id).filter(|surface| surface.is_inspector()) {
                Some(surface) if context.visible_modules.contains(&id) => {
                    Ok(PaletteCommand::OpenPanel(surface))
                }
                Some(surface) => Err(format!(
                    "The {} module is off. Turn it on with: module on {id}",
                    surface.label()
                )),
                None => Err(format!("There is no panel called {name}.")),
            }
        }
        ("settings", []) => Ok(PaletteCommand::Settings("providers")),
        ("settings", [page]) => SETTINGS_PAGES
            .iter()
            .find(|known| known.eq_ignore_ascii_case(page))
            .map(|page| PaletteCommand::Settings(page))
            .ok_or_else(|| format!("There is no settings page called {page}.")),
        ("provider", [action, ..]) => match (action.to_ascii_lowercase().as_str(), &rest[1..]) {
            ("use", [id]) => context
                .profiles
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(id))
                .map(|(id, label)| PaletteCommand::UseProvider {
                    id: id.clone(),
                    label: label.clone(),
                })
                .ok_or_else(|| format!("There is no provider profile called {id}.")),
            ("context", [_]) if !context.advanced_context => {
                Err("Enable Advanced context controls in provider settings first.".into())
            }
            ("context", [tokens]) if !context.current_profile.is_empty() => {
                first_run_server_limits(tokens).map(|limits| PaletteCommand::ProviderContext {
                    profile: context.current_profile.clone(),
                    limits,
                })
            }
            ("context", [_]) => Err("Choose a provider first.".into()),
            _ => Err("Use: provider use <id>, or provider context <tokens>.".into()),
        },
        ("module", [state, id]) => {
            let visible = match state.to_ascii_lowercase().as_str() {
                "on" => true,
                "off" => false,
                _ => return Some(Err("Use: module on <id>, or module off <id>.".into())),
            };
            let id = id.to_ascii_lowercase();
            SurfaceId::from_id(&id)
                .filter(|_| context.configurable_modules.contains(&id))
                .map(|surface| PaletteCommand::Module { surface, visible })
                .ok_or_else(|| format!("There is no module called {id} that can be changed."))
        }
        ("theme", [name]) => UI_PRESETS
            .iter()
            .find(|preset| {
                preset.id.eq_ignore_ascii_case(name) || preset.label.eq_ignore_ascii_case(name)
            })
            .map(|preset| PaletteCommand::Theme {
                id: preset.id,
                label: preset.label,
            })
            .ok_or_else(|| format!("There is no theme called {name}.")),
        // A bare word is a search, such as 'theme' to list the themes. With
        // more words it was meant as a command, so it says what is wrong.
        ("new" | "compact" | "open" | "settings" | "provider" | "module" | "theme", rest)
            if !rest.is_empty() =>
        {
            Err(format!("That is not a complete {verb} command."))
        }
        _ => return None,
    };
    Some(command)
}

fn run_palette_command<D, P>(
    window: &MainWindow,
    dispatch: &D,
    send_patch: &P,
    command: PaletteCommand,
) where
    D: Fn(AppCommand),
    P: Fn(UiPatch),
{
    let app = window.global::<App>();
    match command {
        PaletteCommand::NewChat => dispatch(AppCommand::NewSession),
        PaletteCommand::Settings(page) => {
            window.set_settings_section(page.into());
            app.invoke_open_settings();
        }
        PaletteCommand::UseProvider { id, .. } => {
            dispatch(AppCommand::SelectProviderProfile { provider_id: id })
        }
        PaletteCommand::ProviderContext { profile, limits } => {
            dispatch(AppCommand::SaveProviderBudget {
                profile_id: profile,
                limits,
            })
        }
        PaletteCommand::Module { surface, visible } => {
            dispatch(AppCommand::SetSurfaceVisibility { surface, visible })
        }
        PaletteCommand::Theme { id, .. } => send_patch(UiPatch {
            preset: Some(id.to_owned()),
            ..UiPatch::default()
        }),
        PaletteCommand::OpenPanel(surface) => app.invoke_set_inspector_surface(surface.id().into()),
        PaletteCommand::Compact => {
            window.set_settings_section("diagnostics".into());
            app.invoke_open_settings();
        }
    }
}

#[cfg(test)]
mod palette_command_tests {
    use super::*;

    fn context() -> PaletteContext {
        PaletteContext {
            profiles: vec![("deepseek".into(), "DeepSeek".into())],
            current_profile: "deepseek".into(),
            advanced_context: true,
            configurable_modules: vec!["sessions".into()],
            visible_modules: vec!["usage".into()],
        }
    }

    #[test]
    fn typed_commands_map_onto_existing_actions() {
        let context = context();
        let parse = |input: &str| parse_palette_command(input, &context);
        assert_eq!(parse("new"), Some(Ok(PaletteCommand::NewChat)));
        assert_eq!(
            parse("settings Permissions"),
            Some(Ok(PaletteCommand::Settings("permissions")))
        );
        assert_eq!(
            parse("provider use DEEPSEEK"),
            Some(Ok(PaletteCommand::UseProvider {
                id: "deepseek".into(),
                label: "DeepSeek".into(),
            }))
        );
        assert_eq!(
            parse("provider context 32768"),
            Some(Ok(PaletteCommand::ProviderContext {
                profile: "deepseek".into(),
                limits: [32_768, 32_768, 4_096, 4_096, 1_024],
            }))
        );
        assert!(matches!(
            parse("module off sessions"),
            Some(Ok(PaletteCommand::Module { visible: false, .. }))
        ));
        assert_eq!(parse("compact"), Some(Ok(PaletteCommand::Compact)));
        assert_eq!(
            parse("open Usage"),
            Some(Ok(PaletteCommand::OpenPanel(SurfaceId::Usage)))
        );
        assert!(matches!(
            parse("open requests"),
            Some(Err(problem)) if problem.contains("module on requests")
        ));
        assert!(matches!(parse("open nowhere"), Some(Err(_))));
    }

    #[test]
    fn searches_pass_through_and_bad_commands_explain_themselves() {
        let context = context();
        let parse = |input: &str| parse_palette_command(input, &context);
        assert_eq!(parse("dark mode"), None);
        assert_eq!(parse(""), None);
        assert!(matches!(parse("provider use missing"), Some(Err(_))));
        assert!(matches!(parse("settings nowhere"), Some(Err(_))));
        assert!(matches!(parse("module maybe sessions"), Some(Err(_))));
        assert!(matches!(parse("module on conversation"), Some(Err(_))));
        assert!(matches!(parse("provider context lots"), Some(Err(_))));
        assert_eq!(parse("theme"), None);
        assert_eq!(parse("provider"), None);
        assert!(matches!(parse("theme a b"), Some(Err(_))));
    }
}

/// Maps the Windows default fonts to ones the platform has. Android has no
/// Cascadia Mono, so code text fell back to other fonts, and digits came from
/// the emoji font. A font the owner picked is kept.
fn platform_font(name: &str) -> String {
    if cfg!(target_os = "android") && name == "Cascadia Mono" {
        return "Droid Sans Mono".to_owned();
    }
    name.to_owned()
}

#[cfg(test)]
mod spend_tests {
    use super::*;

    #[test]
    fn the_usage_panel_warns_near_the_limit_and_stops_at_it() {
        assert_eq!(spend_state(10, None), "ok");
        assert_eq!(spend_state(79, Some(100)), "ok");
        assert_eq!(spend_state(80, Some(100)), "warn");
        assert_eq!(spend_state(100, Some(100)), "stopped");
        assert_eq!(month_label(12_400, Some(50_000)), "12.4k this month of 50k");
        assert_eq!(parse_spend_limit(" 500,000 "), Ok(Some(500_000)));
        assert_eq!(parse_spend_limit(""), Ok(None));
        assert_eq!(parse_spend_limit("0"), Err(()));
        assert_eq!(parse_spend_limit("lots"), Err(()));
    }
}

#[cfg(test)]
mod balance_tests {
    use super::*;

    #[test]
    fn rate_limits_show_only_what_the_provider_sent() {
        use argentum_domain::{ProviderRateLimits, RateLimitWindow};
        assert_eq!(rate_limits_text(None, 1_000), "");
        let empty = ProviderRateLimits {
            requests: None,
            tokens: None,
            observed_at_unix_seconds: 990,
        };
        assert_eq!(rate_limits_text(Some(&empty), 1_000), "");
        let limits = ProviderRateLimits {
            requests: Some(RateLimitWindow {
                limit: Some(500),
                remaining: Some(499),
                resets_at_unix_seconds: Some(1_120),
            }),
            tokens: Some(RateLimitWindow {
                limit: None,
                remaining: Some(29_000),
                resets_at_unix_seconds: None,
            }),
            observed_at_unix_seconds: 970,
        };
        assert_eq!(
            rate_limits_text(Some(&limits), 1_000),
            "Requests: 499 of 500 left, resets in 2 min\nTokens: 29000 left\nFrom the last reply, 30 s ago"
        );
    }

    #[test]
    fn balance_lines_that_repeat_the_headline_amount_are_left_out() {
        let balance =
            |short: &str, remaining: &str, lines: &[&str]| argentum_domain::AccountBalance {
                remaining: remaining.into(),
                short: short.into(),
                lines: lines.iter().map(|line| (*line).to_owned()).collect(),
                ..Default::default()
            };
        assert_eq!(
            balance_detail_lines(&balance(
                "$340.00",
                "340.00 USD",
                &["Balance: $340.00", "Seats: 12"]
            )),
            vec!["Seats: 12".to_owned()]
        );
        assert_eq!(
            balance_detail_lines(&balance(
                "$22.25",
                "22.25 USD",
                &["Credits: $25.50", "Used: $3.25", "Remaining: $22.25"]
            )),
            vec!["Credits: $25.50".to_owned(), "Used: $3.25".to_owned()]
        );
        assert_eq!(
            balance_detail_lines(&balance(
                "$12.40",
                "12.40 USD",
                &["Total: $12.40", "Granted: $2.40", "Topped up: $10.00"]
            )),
            vec!["Granted: $2.40".to_owned(), "Topped up: $10.00".to_owned()]
        );
        // A different amount under the same name is kept.
        assert_eq!(
            balance_detail_lines(&balance("$5", "5 USD", &["Balance: $4"])),
            vec!["Balance: $4".to_owned()]
        );
        assert_eq!(source_tag("Team gateway"), "TG");
        assert_eq!(source_tag("Lab"), "Lab");
        assert_eq!(source_tag("Very long name here"), "VLN");
    }

    #[test]
    fn only_deepseek_and_openrouter_offer_a_balance_and_errors_stay_plain() {
        assert!(reports_balance("https://api.deepseek.com/"));
        assert!(reports_balance("https://openrouter.ai/api/v1/"));
        assert!(!reports_balance("http://api.deepseek.com/"));
        assert!(!reports_balance("https://api.openai.com/v1/"));
        let balance = argentum_domain::AccountBalance {
            remaining: "42.50 USD".into(),
            ..Default::default()
        };
        assert_eq!(balance_text(Some(&balance), ""), "Balance: 42.50 USD");
        let failed = balance_text(None, "provider returned HTTP 401");
        assert!(!failed.contains("401") && failed.contains("Settings > Providers"));
    }
}
