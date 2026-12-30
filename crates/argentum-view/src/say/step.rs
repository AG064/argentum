// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent did or wants to change, in one line that the core words. The core
//! speaks English, as the command line does. Names, paths and messages in it stay as
//! they are, and a line that is not known here stays whole.

use crate::{
    access::TOOLS,
    palette::token_label,
    settings::{find, Value},
};

/// A step or a change, as the window says it.
pub fn of_step(line: &str) -> String {
    if let Some(changes) = line.strip_prefix("Interface: ") {
        return tr!(
            "Appearance: {changes}",
            changes = each(changes, of_the_look)
        );
    }
    git(line)
        .or_else(|| code(line))
        .unwrap_or_else(|| each(line, |part| itself(part).or_else(|| of_the_look(part))))
}

/// Every change of a list, such as "theme to nord, text size to 110%".
fn each(list: &str, one: impl Fn(&str) -> Option<String>) -> String {
    let parts = parts(list)
        .into_iter()
        .map(|part| one(part).unwrap_or_else(|| part.to_owned()));
    parts.collect::<Vec<_>>().join(", ")
}

/// The parts between the commas. What stands in quotes is a name that someone chose, so a
/// comma in it starts no new change.
fn parts(list: &str) -> Vec<&str> {
    let (mut parts, mut from) = (Vec::new(), 0);
    let (mut quoted, mut escaped) = (false, false);
    for (at, letter) in list.char_indices() {
        match letter {
            _ if escaped => escaped = false,
            '\\' => escaped = quoted,
            '"' => quoted = !quoted,
            ',' if !quoted && at >= from && list[at..].starts_with(", ") => {
                parts.push(&list[from..at]);
                from = at + 2;
            }
            _ => {}
        }
    }
    parts.push(&list[from..]);
    parts
}

/// A line of what the agent wants to do in another app, such as `press Save`. Only the
/// first word is said in the language of the window: names and texts stay to the letter,
/// and a line that is not known here stays whole.
pub fn of_use(line: &str) -> String {
    let Some(end) = line.find([' ', ':']) else {
        return line.to_owned();
    };
    let (does, rest) = line.split_at(end);
    let what = match rest.strip_prefix(": ").or_else(|| rest.strip_prefix(' ')) {
        Some(what) if !what.is_empty() => what,
        _ => return line.to_owned(),
    };
    // A switch and a scroll end with one known word.
    let ends = |word: &str| {
        let word = format!("\"{word}\"");
        what.strip_suffix(&word)?.strip_suffix(": ")
    };
    match does {
        "app" => tr!("App {name}", name = what),
        "window" => tr!("Window {name}", name = what),
        "press" => tr!("Press {what}", what),
        "click" => tr!("Click {what}", what),
        "set" => tr!("Fill in {what}", what),
        "check" => match (ends("on"), ends("off")) {
            (Some(name), _) => tr!("Turn on {name}", name),
            (_, Some(name)) => tr!("Turn off {name}", name),
            _ => line.to_owned(),
        },
        "expand" => tr!("Open {what}", what),
        "collapse" => tr!("Close {what}", what),
        "scroll" => match what {
            "\"up\"" => tr!("Scroll up").to_owned(),
            "\"down\"" => tr!("Scroll down").to_owned(),
            "\"left\"" => tr!("Scroll left").to_owned(),
            "\"right\"" => tr!("Scroll right").to_owned(),
            _ => match (ends("up"), ends("down"), ends("left"), ends("right")) {
                (Some(what), ..) => tr!("Scroll up in {what}", what),
                (_, Some(what), ..) => tr!("Scroll down in {what}", what),
                (_, _, Some(what), _) => tr!("Scroll left in {what}", what),
                (.., Some(what)) => tr!("Scroll right in {what}", what),
                _ => line.to_owned(),
            },
        },
        "keys" => tr!("Press the keys {what}", what),
        "type" => tr!("Type {what}", what),
        "wait" => tr!("Wait for {what}", what),
        _ => line.to_owned(),
    }
}

fn git(line: &str) -> Option<String> {
    if let Some(what) = line.strip_prefix("Staged ") {
        let more = what
            .strip_suffix(" more")
            .and_then(|what| what.rsplit_once(" and "))
            .and_then(|(first, more)| Some((first, more.parse::<u64>().ok()?)));
        return Some(match (what, more) {
            ("all changes", _) => tr!("Staged all changes").to_owned(),
            ("changes", _) => tr!("Staged changes").to_owned(),
            (_, Some((first, more))) => tr!("Staged {first} and {more} more", first, more),
            _ => tr!("Staged {what}", what),
        });
    }
    if let Some(message) = line.strip_prefix("Committed \"") {
        let message = message.strip_suffix('"')?;
        return Some(tr!("Committed \"{message}\"", message));
    }
    if let Some(name) = line.strip_prefix("Created the branch ") {
        return Some(tr!("Created the branch {name}", name));
    }
    if let Some(name) = line.strip_prefix("Switched to ") {
        return Some(tr!("Switched to {name}", name));
    }
    let path = line.strip_prefix("Created a worktree in ")?;
    Some(tr!("Created a worktree in {path}", path))
}

/// What a language server was asked, and what it found.
fn code(line: &str) -> Option<String> {
    match line {
        "Checked code" => return Some(tr!("Checked code").to_owned()),
        "No problems" => return Some(tr!("No problems").to_owned()),
        _ => {}
    }
    if let Some(what) = line.strip_prefix("Checked ") {
        let files = what.strip_suffix(" files").and_then(|n| n.parse().ok());
        return Some(match files {
            Some::<u64>(files) => count!(files, "Checked {n} file", "Checked {n} files"),
            None => tr!("Checked {what}", what),
        });
    }
    if let Some(symbol) = line.strip_prefix("Looked up ") {
        return Some(tr!("Looked up {symbol}", symbol));
    }
    if let Some(symbol) = line.strip_prefix("Nothing known of ") {
        return Some(tr!("Nothing known of {symbol}", symbol));
    }
    if let Some(symbol) = line.strip_prefix("Found ") {
        return Some(tr!("Found {symbol}", symbol));
    }
    if let Some(symbol) = line.strip_suffix(" is used once") {
        return Some(tr!("{symbol} is used once", symbol));
    }
    if let Some(server) = line.strip_suffix(" is not done yet") {
        return Some(tr!("{server} is not done yet", server));
    }
    if let Some((symbol, times)) = line
        .strip_suffix(" times")
        .and_then(|line| line.rsplit_once(" is used "))
    {
        let times: u64 = times.parse().ok()?;
        return Some(count!(
            times,
            "{symbol} is used {n} time",
            "{symbol} is used {n} times",
            symbol,
        ));
    }
    problems(line)
}

/// "3 errors", "1 warning" or both.
fn problems(line: &str) -> Option<String> {
    let one = |part: &str| {
        let (number, kind) = part.split_once(' ')?;
        let number: u64 = number.parse().ok()?;
        match kind {
            "error" | "errors" => Some(count!(number, "{n} error", "{n} errors")),
            "warning" | "warnings" => Some(count!(number, "{n} warning", "{n} warnings")),
            _ => None,
        }
    };
    let parts: Option<Vec<_>> = line.split(", ").map(one).collect();
    Some(parts?.join(", "))
}

/// A change to Argentum itself: what is on, the model and the chats.
fn itself(line: &str) -> Option<String> {
    let tool = |id: &str| {
        let tool = TOOLS.iter().find(|tool| tool.id == id);
        tool.map_or_else(|| id.to_owned(), |tool| tool.label.now().to_owned())
    };
    if let Some(id) = line.strip_prefix("Turn on ") {
        return Some(tr!("Turn on \"{what}\"", what = tool(id)));
    }
    if let Some(id) = line.strip_prefix("Turn off ") {
        return Some(tr!("Turn off \"{what}\"", what = tool(id)));
    }
    if let Some(provider) = line.strip_prefix("Send new requests to the provider ") {
        return Some(tr!("Send new messages to {provider}", provider));
    }
    if let Some(model) = line.strip_prefix("Select the model ") {
        return Some(tr!("Use the model {model}", model));
    }
    if line == "Use the selected model in this session" {
        return Some(tr!("Use the chosen model in this chat").to_owned());
    }
    if let Some(model) = line
        .strip_prefix("Use the model ")
        .and_then(|line| line.strip_suffix(" in this session only"))
    {
        return Some(tr!("Use the model {model} in this chat only", model));
    }
    let (act, chat) = ["Rename ", "Pin ", "Unpin ", "Archive ", "Take "]
        .into_iter()
        .find_map(|act| Some((act, line.strip_prefix(act)?)))?;
    let chat = match act {
        "Take " => chat.strip_suffix(" out of the archive")?,
        _ => chat,
    };
    let (chat, title) = match act {
        "Rename " => {
            let (chat, title) = chat.split_once(" to ")?;
            (chat, title)
        }
        _ => (chat, ""),
    };
    let id = chat.strip_prefix("session ");
    if id.is_none() && chat != "this session" {
        return None;
    }
    Some(match (act, id) {
        ("Rename ", None) => tr!("Rename this chat to {title}", title),
        ("Rename ", Some(id)) => tr!("Rename the chat {id} to {title}", id, title),
        ("Pin ", None) => tr!("Pin this chat").to_owned(),
        ("Pin ", Some(id)) => tr!("Pin the chat {id}", id),
        ("Unpin ", None) => tr!("Unpin this chat").to_owned(),
        ("Unpin ", Some(id)) => tr!("Unpin the chat {id}", id),
        ("Archive ", None) => tr!("Archive this chat").to_owned(),
        ("Archive ", Some(id)) => tr!("Archive the chat {id}", id),
        (_, None) => tr!("Take this chat out of the archive").to_owned(),
        (_, Some(id)) => tr!("Take the chat {id} out of the archive", id),
    })
}

/// A change of the look, by the names that the settings have.
fn of_the_look(part: &str) -> Option<String> {
    let set = |id: &str, value: Value| {
        let setting = find(id)?;
        let (name, value) = (setting.label.now(), setting.show(&value));
        Some(format!("{name}: {value}"))
    };
    let word = |id: &str, value: &str| set(id, Value::is(value));
    let amount = |id: &str, value: &str, unit: &str| {
        let value = value.strip_suffix(unit)?.parse().ok()?;
        set(id, Value::Amount(Some(value)))
    };
    let wide = |name: &str, value: &str| {
        let amount: i64 = value.strip_suffix("px")?.parse().ok()?;
        Some(format!("{name}: {}", tr!("{amount} px", amount)))
    };
    match part {
        "reset appearance to defaults" => return Some(tr!("The default look").to_owned()),
        "no change" => return Some(tr!("No change").to_owned()),
        "side panel to the left" => return word("look.side-panel", "left"),
        "side panel to the right" => return word("look.side-panel", "right"),
        "message bubbles on" => return set("look.bubbles", Value::On(true)),
        "message bubbles off" => return set("look.bubbles", Value::On(false)),
        "reduced motion on" => return set("look.calm", Value::On(true)),
        "reduced motion off" => return set("look.calm", Value::On(false)),
        _ => {}
    }
    for (start, on) in [("turn on ", true), ("turn off ", false)] {
        if let Some(module) = part.strip_prefix(start) {
            return set(&format!("shown.{module}"), Value::On(on));
        }
    }
    if let Some(token) = part.strip_suffix(" back to the theme default") {
        return Some(tr!("{name}: as in the theme", name = token_label(token)));
    }
    if let Some(profile) = part
        .strip_prefix("modules to the ")
        .and_then(|part| part.strip_suffix(" set"))
    {
        return Some(format!("{}: {profile}", tr!("Shown")));
    }
    let (what, value) = part.split_once(" to ")?;
    match what {
        "theme" => word("look.theme", value),
        "text size" => amount("look.text-size", value, "%"),
        "corner roundness" => amount("look.corners", value, "%"),
        "density" => word("look.density", value),
        "interface font" => word("look.font", value),
        "code font" => word("look.code-font", value),
        "sidebar width" => wide(tr!("Sidebar width"), value),
        "panel width" => wide(tr!("Side panel width"), value),
        "conversation width" => amount("look.chat-width", value, "px"),
        "panels" => word("look.panels", value),
        "background" => word("look.background", value),
        "panes" => word("look.panes", value),
        "chat list" => word("look.chats", value),
        "language" => {
            let known = ["system", "english", "german", "russian"];
            let id = match value {
                "that of the system" => "system",
                name => known.into_iter().find(|id| id.eq_ignore_ascii_case(name))?,
            };
            word("look.language", id)
        }
        token if value.starts_with('#') => Some(format!("{}: {value}", token_label(token))),
        _ => None,
    }
}

/// Why an action was not taken back, or something with a worktree not done.
pub fn of_refusal(sentence: &str) -> Option<String> {
    let known = |start: &str, end: &str| sentence.strip_prefix(start)?.strip_suffix(end);
    if let Some(why) = known("Git refused: ", ".") {
        return Some(tr!("Git refused: {why}.", why));
    }
    if let Some(name) = known("The branch ", " has new commits.") {
        return Some(tr!("The branch {name} has new commits.", name));
    }
    let name = known("The branch ", " is gone.")?;
    Some(tr!("The branch {name} is gone.", name))
}
