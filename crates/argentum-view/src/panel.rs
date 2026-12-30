// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the panel beside a chat shows: the work of its runs, the files it changed,
//! the files of the project and what the model has to read.
//!
//! Numbers come from what was recorded. What was not recorded is left out instead of
//! being guessed.

use argentum_domain::{
    context_budget::{RequestAccounting, WIRE_BYTES_PER_ESTIMATED_TOKEN_TIMES_TWO},
    session_work::{CompactionMark, RequestWork, RunWork, SessionWork, SideWork, WorkKind},
    usage_settings::{estimated_cost, TokenCounts, UsageSettings},
    FileChangeId, FileChangeKind, FileChangeRecord, FileSnapshotRef, RunId, SessionModelUsage,
};

use crate::{
    follow::called,
    say::{self, of_step, Said},
    turn::{took, Call, Look, Outcome},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Work,
    Changes,
    Files,
    Context,
    /// Web pages. It has a module of its own instead of a setting.
    Reader,
    /// There while one of them stands in the panel.
    Widgets,
}

impl Tab {
    pub const ALL: [Self; 6] = [
        Self::Work,
        Self::Changes,
        Self::Files,
        Self::Context,
        Self::Reader,
        Self::Widgets,
    ];

    pub fn label(self) -> &'static str {
        self.name().now()
    }

    pub const fn name(self) -> Said {
        Said::new(match self {
            Self::Work => said!("Work"),
            Self::Changes => said!("Changes"),
            Self::Files => said!("Files"),
            Self::Context => said!("Context"),
            Self::Reader => said!("Reader"),
            Self::Widgets => said!("Widgets"),
        })
    }

    /// The settings that show it. It is there while one of them is on.
    pub const fn shown_by(self) -> &'static [&'static str] {
        match self {
            Self::Work => &["shown.activity"],
            Self::Changes => &["shown.changes", "shown.git"],
            Self::Files => &["shown.files"],
            Self::Context => &["shown.usage", "shown.requests"],
            Self::Reader | Self::Widgets => &[],
        }
    }
}

/// What the time of a run went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sort {
    Model,
    Reading,
    Editing,
    Commands,
    Other,
    Waiting,
}

impl Sort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Model => tr!("Model"),
            Self::Reading => tr!("Reading"),
            Self::Editing => tr!("Editing"),
            Self::Commands => tr!("Commands"),
            Self::Other => tr!("Other tools"),
            Self::Waiting => tr!("Waiting for you"),
        }
    }

    /// Where two things happen at once, the one that says more counts.
    const fn rank(self) -> u8 {
        match self {
            Self::Model => 0,
            Self::Waiting => 2,
            _ => 1,
        }
    }
}

/// One line of a run's time.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// What was done, short: "Read import.rs".
    pub name: String,
    /// The same with the whole path.
    pub whole: String,
    pub sort: Sort,
    /// Its place in the whole, from 0 to 1.
    pub from: f32,
    pub width: f32,
    pub ms: u64,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pace {
    pub run: RunId,
    /// Which run of the chat this is, counted from 1.
    pub place: usize,
    pub of: usize,
    pub live: bool,
    pub ms: u64,
    /// How long each kind of work took, without counting a moment twice.
    pub shares: Vec<(Sort, u64)>,
    pub pieces: Vec<Piece>,
}

/// What kind of work a step is, and what it does to what. `what` is the whole path or
/// only its end.
fn named(call: &Call, whole: bool) -> (Sort, String) {
    let end = |path: &str| {
        let last = path
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next();
        match last {
            Some(last) if !whole && !last.is_empty() => last.to_owned(),
            _ => path.to_owned(),
        }
    };
    match call {
        Call::Look(Look::Read, what) => (Sort::Reading, tr!("Read {what}", what = end(what))),
        Call::Look(Look::List, what) => (Sort::Reading, tr!("List {what}", what = end(what))),
        // Only a path gets shorter. What was looked for stays as it is.
        Call::Look(Look::Web, what) => (Sort::Reading, tr!("Read {what}", what)),
        Call::Look(Look::Search, what) => (Sort::Reading, tr!("Search {what}", what)),
        Call::Look(Look::WebSearch, what) => {
            (Sort::Reading, tr!("Search the web for {what}", what))
        }
        Call::Run(command) => (
            Sort::Commands,
            command.lines().next().unwrap_or_default().trim().to_owned(),
        ),
        Call::Edit(path) => (Sort::Editing, tr!("Edit {what}", what = end(path))),
        Call::Help(title) => (Sort::Other, tr!("Helper: {what}", what = title)),
        Call::Check(what) => (Sort::Other, of_step(what)),
        Call::App(name, detail) | Call::Other(name, detail) => (
            Sort::Other,
            match detail.as_str() {
                "" => name.clone(),
                detail => format!("{name}, {detail}"),
            },
        ),
    }
}

/// The short and the whole words of a step.
fn words(call: &Call) -> (String, String) {
    (named(call, false).1, named(call, true).1)
}

/// The time of one run, or of the newest one.
pub fn pace(work: &SessionWork, run: Option<RunId>) -> Option<Pace> {
    let at = match run {
        Some(run) => work.runs.iter().position(|known| known.run_id == run)?,
        None => work.runs.len().checked_sub(1)?,
    };
    let run = &work.runs[at];
    Some(Pace {
        run: run.run_id,
        place: at + 1,
        of: work.runs.len(),
        live: !run.ended,
        ms: run.total_ms,
        shares: shares(run),
        pieces: pieces(run),
    })
}

fn sort_of(what: &WorkKind) -> Sort {
    match what {
        WorkKind::Model | WorkKind::Summary => Sort::Model,
        WorkKind::Waiting => Sort::Waiting,
        WorkKind::Tool(trace) => named(&called(trace), true).0,
    }
}

fn pieces(run: &RunWork) -> Vec<Piece> {
    let whole = run.total_ms.max(1) as f32;
    let place = |ms: u64| (ms as f32 / whole).clamp(0., 1.);
    run.pieces
        .iter()
        .map(|piece| {
            let own = |words: &str| (words.to_owned(), words.to_owned());
            let ((name, whole), outcome) = match &piece.what {
                WorkKind::Model => (own(tr!("Model")), Outcome::Done),
                WorkKind::Summary => (own(tr!("Summary of earlier messages")), Outcome::Done),
                WorkKind::Waiting => (own(tr!("Waiting for you")), Outcome::Done),
                WorkKind::Tool(trace) => (words(&called(trace)), crate::follow::outcome(trace)),
            };
            Piece {
                name,
                whole,
                sort: sort_of(&piece.what),
                from: place(piece.from_ms),
                width: place(piece.to_ms) - place(piece.from_ms),
                ms: piece.to_ms.saturating_sub(piece.from_ms),
                outcome,
            }
        })
        .collect()
}

fn shares(run: &RunWork) -> Vec<(Sort, u64)> {
    let mut edges: Vec<u64> = run
        .pieces
        .iter()
        .flat_map(|piece| [piece.from_ms, piece.to_ms])
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let mut sums: std::collections::BTreeMap<Sort, u64> = std::collections::BTreeMap::new();
    for pair in edges.windows(2) {
        let sort = run
            .pieces
            .iter()
            .filter(|piece| piece.from_ms <= pair[0] && piece.to_ms >= pair[1])
            .map(|piece| sort_of(&piece.what))
            .max_by_key(|sort| (sort.rank(), std::cmp::Reverse(*sort)));
        if let Some(sort) = sort {
            *sums.entry(sort).or_default() += pair[1] - pair[0];
        }
    }
    sums.into_iter().collect()
}

/// A file as it was changed by a chat or by one run, all edits taken together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub path: String,
    pub kind: FileChangeKind,
    pub added: u32,
    pub removed: u32,
    /// The first and the last change. Going back to before the first takes all of it back.
    pub first: FileChangeId,
    pub last: FileChangeId,
}

fn same(one: Option<&FileSnapshotRef>, other: Option<&FileSnapshotRef>) -> bool {
    one.map(|snapshot| &snapshot.digest) == other.map(|snapshot| &snapshot.digest)
}

/// The files behind these changes, which come oldest first. A file that is again as it
/// was before is not among them.
pub fn changed<'a>(changes: impl IntoIterator<Item = &'a FileChangeRecord>) -> Vec<Changed> {
    let mut files: Vec<(&FileChangeRecord, &FileChangeRecord, u32, u32)> = Vec::new();
    for change in changes {
        let known = files
            .iter_mut()
            .find(|(first, ..)| first.relative_path == change.relative_path);
        match known {
            // From here on it starts anew.
            Some(file) if same(file.0.before.as_ref(), file.1.after.as_ref()) => {
                *file = (change, change, change.additions, change.removals);
            }
            Some(file) => {
                file.1 = change;
                file.2 = file.2.saturating_add(change.additions);
                file.3 = file.3.saturating_add(change.removals);
            }
            None => files.push((change, change, change.additions, change.removals)),
        }
    }
    files
        .into_iter()
        .filter(|(first, last, ..)| !same(first.before.as_ref(), last.after.as_ref()))
        .map(|(first, last, added, removed)| Changed {
            path: first.relative_path.clone(),
            kind: match (&first.before, &last.after) {
                (None, _) => FileChangeKind::Added,
                (Some(_), None) => FileChangeKind::Deleted,
                (Some(_), Some(_)) => FileChangeKind::Modified,
            },
            added,
            removed,
            first: first.id,
            last: last.id,
        })
        .collect()
}

/// What fills the context of the next request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Summary,
    Chat,
    Tools,
    Instructions,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Self::Summary => tr!("Summary"),
            Self::Chat => tr!("Chat"),
            Self::Tools => tr!("Tools"),
            Self::Instructions => tr!("Instructions and memory"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filled {
    pub used: u64,
    /// What one request may hold.
    pub window: u64,
    /// The parts in tokens, largest first. Together they are what is used.
    pub parts: Vec<(Part, u64)>,
    /// Older messages stand in the request as a summary.
    pub summed_up: bool,
    /// Older messages that are neither in the request nor in the summary.
    pub left_out: u64,
    /// What each message takes with all that was done for it, in tokens, oldest first.
    pub runs: Vec<(RunId, u64)>,
}

impl Filled {
    /// `summary` is how many bytes of the request are the summary, and `runs` how many
    /// each run takes.
    pub fn new(
        request: &RequestAccounting,
        summary: u64,
        left_out: u64,
        runs: &[(RunId, u64)],
    ) -> Self {
        let named = |name: &str| request.message_components.get(name).copied();
        let tools = request.serialized_catalog_bytes;
        let system = named("host_guidance_and_fresh_instructions").unwrap_or(0);
        // The data of a picture says nothing about what it takes, so it stands here
        // with as many bytes as text of its tokens has.
        let pictures = request.pictures();
        let messages = request
            .serialized_message_bytes
            .saturating_sub(system)
            .saturating_sub(pictures.bytes)
            .saturating_add(pictures.tokens * WIRE_BYTES_PER_ESTIMATED_TOKEN_TIMES_TWO / 2);
        let summary = summary.min(messages);
        let bytes = [
            (Part::Summary, summary),
            (Part::Chat, messages - summary),
            (Part::Tools, tools),
            (Part::Instructions, system),
        ];
        let whole: u64 = bytes.iter().map(|(_, bytes)| bytes).sum();
        let mut parts: Vec<_> = bytes
            .into_iter()
            .map(|(part, bytes)| {
                let share = u128::from(bytes) * u128::from(request.accounted_input);
                (part, (share / u128::from(whole.max(1))) as u64)
            })
            .filter(|(_, tokens)| *tokens > 0)
            .collect();
        parts.sort_by_key(|(_, tokens)| std::cmp::Reverse(*tokens));
        let chat = parts.iter().find(|(part, _)| *part == Part::Chat);
        let chat = u128::from(chat.map_or(0, |(_, tokens)| *tokens));
        let all: u128 = runs.iter().map(|(_, bytes)| u128::from(*bytes)).sum();
        let runs = runs
            .iter()
            .map(|(run, bytes)| (*run, (u128::from(*bytes) * chat / all.max(1)) as u64))
            .collect();
        Self {
            used: request.accounted_input,
            window: request.input_window(),
            parts,
            summed_up: summary > 0,
            left_out,
            runs,
        }
    }

    /// The same parts of what a request really took. The parts are counted from bytes,
    /// so a number that a provider reported is the better one for the whole.
    #[must_use]
    pub fn measured(mut self, used: u64, window: Option<u64>) -> Self {
        if let Some(window) = window {
            self.window = window;
        }
        if used > 0 && self.used > 0 {
            let parts = self.parts.iter_mut().map(|(_, tokens)| tokens);
            let runs = self.runs.iter_mut().map(|(_, tokens)| tokens);
            for tokens in parts.chain(runs) {
                *tokens = (u128::from(*tokens) * u128::from(used) / u128::from(self.used)) as u64;
            }
            self.used = used;
        }
        self
    }

    /// How full it is, in whole percent.
    pub fn percent(&self) -> u64 {
        (self.used * 100)
            .checked_div(self.window)
            .unwrap_or(0)
            .min(100)
    }
}

/// How many bars of requests fit beside each other.
pub const MAX_BARS: usize = 48;

/// A model request as a bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub cached: u64,
    pub new: u64,
    pub written: u64,
    pub ms: Option<u64>,
    pub model: String,
    pub side: Option<SideWork>,
    /// Heights of the two parts, against the largest request here.
    pub cached_height: f32,
    pub new_height: f32,
}

impl Bar {
    /// Words the model wrote in a second, where the time is known well enough.
    pub fn speed(&self) -> Option<u64> {
        let ms = self.ms.filter(|ms| *ms >= 1_000)?;
        Some(self.written * 1_000 / ms).filter(|speed| *speed > 0)
    }
}

/// The newest requests, oldest first.
pub fn bars(requests: &[RequestWork]) -> Vec<Bar> {
    let requests = &requests[requests.len().saturating_sub(MAX_BARS)..];
    let most = requests.iter().map(|one| one.input_tokens).max();
    let most = most.unwrap_or(0).max(1) as f32;
    requests
        .iter()
        .map(|one| {
            let cached = one.cached_input_tokens.min(one.input_tokens);
            let new = one.input_tokens - cached;
            Bar {
                cached,
                new,
                written: one.output_tokens,
                ms: one.took_ms,
                model: one.model.clone(),
                side: one.side,
                cached_height: cached as f32 / most,
                new_height: new as f32 / most,
            }
        })
        .collect()
}

impl Bar {
    /// What the request was for, when it was not a part of a run's own work.
    pub fn purpose(&self) -> Option<&'static str> {
        Some(match self.side {
            None => return None,
            Some(SideWork::Summary) => tr!("Summary"),
            Some(SideWork::Title) => tr!("Title"),
            Some(SideWork::Learning) => tr!("Learning"),
            Some(SideWork::Aside) => tr!("Side question"),
            Some(SideWork::Recap) => tr!("Recap"),
            Some(SideWork::Helper) => tr!("Helper"),
        })
    }
}

/// What the whole chat used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub tokens: u64,
    /// The share of what was sent that came from the cache, in whole percent.
    pub cached: u64,
    /// Millionths of the currency. Nothing where no model has a price.
    pub cost: Option<u64>,
    /// Some of the models have no price, so it cost more than that.
    pub partly: bool,
}

pub fn total(used: &[SessionModelUsage], prices: Option<&UsageSettings>) -> Total {
    let mut total = Total::default();
    let (mut input, mut cached) = (0u64, 0u64);
    for one in used {
        total.tokens = total.tokens.saturating_add(one.total_tokens);
        input = input.saturating_add(one.input_tokens);
        cached = cached.saturating_add(one.cached_input_tokens);
        match prices.and_then(|prices| prices.price_for(&one.model)) {
            Some(price) => {
                let counts = TokenCounts {
                    input: one.input_tokens,
                    cached_input: one.cached_input_tokens,
                    output: one.output_tokens,
                };
                let cost = estimated_cost(price, counts);
                total.cost = Some(total.cost.unwrap_or(0).saturating_add(cost));
            }
            None => total.partly |= one.total_tokens > 0,
        }
    }
    total.partly &= total.cost.is_some();
    total.cached = (cached.min(input) * 100).checked_div(input).unwrap_or(0);
    total
}

/// What a model can hold: "128k context". Such sizes are often counted in steps of 1024, and
/// 131072 is known as 128k. 128000 is a round number both ways, and it is 128k too.
pub fn holds(tokens: u64) -> String {
    let size = match tokens {
        _ if tokens.is_multiple_of(1_000) => short(tokens),
        1.. if tokens.is_multiple_of(1 << 20) => format!("{}M", tokens >> 20),
        1.. if tokens.is_multiple_of(1 << 10) => format!("{}k", tokens >> 10),
        _ => short(tokens),
    };
    tr!("{size} context", size)
}

/// A number of tokens at a glance: 812, 7.4k, 128k, 1.2M.
pub fn short(tokens: u64) -> String {
    let tenths = |unit: u64| {
        let tenths = (tokens + unit / 20) / (unit / 10);
        (tenths / 10, tenths % 10)
    };
    match tokens {
        0..=999 => tokens.to_string(),
        1_000..=999_499 => match tenths(1_000) {
            (whole, tenth @ 1..) if whole < 10 => format!("{}k", say::tenth(whole, tenth)),
            _ => format!("{}k", (tokens + 500) / 1_000),
        },
        _ => match tenths(1_000_000) {
            (whole, tenth @ 1..) if whole < 100 => format!("{}M", say::tenth(whole, tenth)),
            _ => format!("{}M", (tokens + 500_000) / 1_000_000),
        },
    }
}

/// How long something took: 0.4s, 12s, 3m 5s, 1h 20m. The chat writes times the same
/// way, and only short ones say more here.
pub fn time(ms: u64) -> String {
    match ms {
        0..=9_949 => tr!(
            "{seconds}s",
            seconds = say::tenth((ms + 50) / 1_000, (ms + 50) / 100 % 10)
        ),
        _ => took(u32::try_from((ms + 500) / 1_000).unwrap_or(u32::MAX)),
    }
}

/// What a summary says, under its headings.
pub fn summary_parts(mark: &CompactionMark) -> Vec<(&'static str, Vec<String>)> {
    let summary = &mark.summary;
    let about = Some(summary.objective.clone()).filter(|about| !about.is_empty());
    let parts = [
        (
            tr!(in "a recap", "About"),
            about.into_iter().collect::<Vec<_>>(),
        ),
        (tr!("Decided"), summary.decisions.clone()),
        (tr!("Done"), summary.done.clone()),
        (tr!("Still open"), summary.open.clone()),
    ];
    let mut parts = Vec::from(parts);
    parts.retain(|(_, lines)| !lines.is_empty());
    parts
}

/// Where messages were summed up, in one line.
pub fn summed_up(mark: &CompactionMark) -> String {
    let messages = mark.part.map(|part| part.messages);
    match (mark.before_tokens, mark.after_tokens) {
        (Some(before), Some(after)) if after < before => {
            let (before, after) = (short(before), short(after));
            if let Some(messages) = messages {
                return count!(
                    messages,
                    "The message above summarized, {before} to {after} tokens",
                    "The {n} messages above summarized, {before} to {after} tokens",
                    before,
                    after
                );
            }
            tr!(
                "Earlier messages summarized, {before} to {after} tokens",
                before,
                after
            )
        }
        _ => match messages {
            Some(messages) => count!(
                messages,
                "The message above summarized",
                "The {n} messages above summarized"
            ),
            None => tr!("Earlier messages summarized").to_owned(),
        },
    }
}

/// The work of a chat as text, for a terminal.
pub fn as_text(work: &SessionWork) -> String {
    let mut text = String::new();
    for at in 0..work.runs.len() {
        let Some(pace) = pace(work, Some(work.runs[at].run_id)) else {
            continue;
        };
        let state = if pace.live { ", working" } else { "" };
        text.push_str(&format!("Run {}, {}{state}\n", pace.place, time(pace.ms)));
        for (sort, ms) in &pace.shares {
            text.push_str(&format!("  {:<16}{}\n", sort.label(), time(*ms)));
        }
        let requests = work.requests.iter();
        let own = requests.filter(|request| request.run_id == pace.run);
        let (mut count, mut sent, mut cached, mut written) = (0u64, 0u64, 0u64, 0u64);
        for request in own {
            count += 1;
            sent += request.input_tokens;
            cached += request.cached_input_tokens;
            written += request.output_tokens;
        }
        if count > 0 {
            text.push_str(&format!(
                "  {count} requests, {} tokens sent ({} from the cache), {} written\n",
                short(sent),
                short(cached),
                short(written)
            ));
        }
    }
    if text.is_empty() {
        text.push_str("Nothing recorded\n");
    }
    text
}

/// The changed lines without the names of the files, which stand above them already.
/// Where lines are left out, it says at which one it goes on, and in which function.
pub fn only_lines(diff: &str) -> String {
    let lines = match diff.find("@@") {
        Some(at) if at == 0 || diff[..at].ends_with('\n') => &diff[at..],
        _ => diff,
    };
    let mut out = String::with_capacity(lines.len());
    for line in lines.split_inclusive('\n') {
        let Some((at, inside)) = goes_on(line) else {
            // What Git says of a last line without an end is nothing one can see.
            if line.starts_with("\\ ") {
                continue;
            }
            // The sign stands apart from what the line says.
            let (sign, text) = match line.as_bytes().first() {
                Some(b'+' | b'-' | b' ') => line.split_at(1),
                _ => ("", line),
            };
            out.push_str(sign);
            if !sign.is_empty() && !text.trim_end().is_empty() {
                out.push(' ');
            }
            out.push_str(text);
            continue;
        };
        // The start of a file needs no word.
        if at <= 1 && out.is_empty() {
            continue;
        }
        out.push_str(&tr!("Line {at}", at));
        if !inside.is_empty() {
            out.push_str("  ");
            out.push_str(inside);
        }
        out.push('\n');
    }
    out.truncate(out.trim_end_matches('\n').len());
    out
}

/// What Git writes above each group of lines, such as `@@ -41,7 +43,9 @@ fn a() {`.
pub(crate) fn goes_on(line: &str) -> Option<(u32, &str)> {
    let (_, now) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (now, inside) = now.split_once(" @@")?;
    let at = now.split(',').next()?.parse().ok()?;
    let inside = inside.trim().trim_end_matches('{').trim_end();
    Some((at, inside))
}

/// What Git calls a change, in a word. The usual kind needs none.
pub fn status_word(status: &str) -> Option<&'static str> {
    match status {
        "A" | "?" => Some(tr!("New")),
        "D" => Some(tr!("Removed")),
        "R" => Some(tr!("Renamed")),
        "U" => Some(tr!("Conflict")),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
