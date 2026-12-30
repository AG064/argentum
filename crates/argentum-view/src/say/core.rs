// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Sentences that the core words and the window shows. The core speaks English, as the
//! command line does. What is listed here is shown in the language of the window, and
//! every other sentence stays as the core said it: nothing it says may go missing.

use super::{amount as amount_of, look, step::of_refusal};

pub(super) const KNOWN: &[&str] = &[
    // The first use of other apps
    said!("Computer use starts here for the first time."),
    said!("Argentum can read the text in your open windows, and what it reads goes to the model you chose."),
    said!("Where an application draws its text itself, a picture of that window is read on this computer and not sent."),
    said!("Argentum can also press controls, click and type in your applications, with your rights."),
    said!("It does not use password fields, terminals, password managers, administrator windows or its own window."),
    said!("After this, it looks at windows without asking."),
    said!("Pressing, clicking or typing still asks, unless you use Full Access, Developer or your own Custom set."),
    said!("You can turn computer use off in the Marketplace at any time."),
    said!("Phone use starts here for the first time."),
    said!("Argentum can open your apps and read the text they show, and what it reads goes to the model you chose."),
    said!("No picture of the screen is taken."),
    said!("Argentum can also press controls and type in your apps."),
    said!("It does not use password fields, Android settings, permission questions, terminals, password managers or itself."),
    said!("While it uses the phone, a frame and a Stop button show on the screen."),
    said!("After this, it opens and reads apps without asking."),
    said!("Pressing or typing still asks, unless you use Full Access, Developer or your own Custom set."),
    said!("You can turn phone use off in the Marketplace or in the Android settings at any time."),
    // Changes to the settings
    said!("This ends Full Access: commands and changes ask again, inside the workspace."),
    said!("You chose not to be asked, so what this turns on works without asking."),
    said!("Later messages of every session, with their history, go to that provider."),
    said!("It takes effect when this turn ends."),
    said!("The titles go to the model you chose."),
    // Language servers
    said!("It reads the project, builds it with cargo check and runs its build scripts and macros."),
    said!("It reads the project and can load the plugins that its settings name."),
    said!("It reads the project and can start Python to find its packages."),
    said!("It reads the project and runs the go command, which can load modules."),
    said!("It reads the project."),
    said!("It has the access of your account and ends after 15 minutes without a question."),
    // Pages
    said!("The page could not be requested."),
    said!("The page took too long to respond."),
    said!("The page could not be reached."),
    said!("The page redirected somewhere that cannot be opened."),
    said!("The page stopped loading."),
    // Where settings of other apps were found
    said!("Claude Code, this project"),
    said!("Claude Code, your account"),
    said!("Codex, this project"),
    said!("Codex, your account"),
    said!("OpenCode, this project"),
    said!("OpenCode, your account"),
    // What a lasting permission covers
    said!("Every use of other apps"),
    said!("Every tool of every server"),
    said!("Every command"),
    said!("Every website"),
    said!("Every change to files"),
    said!("Every change to Git"),
    said!("Every program"),
    said!("Every check"),
    said!("Reading Git"),
    said!("Reading files"),
    said!("Everything"),
    // Balances
    said!("The provider says the balance is not enough to send requests."),
    said!("The balance is not enough to send requests."),
    said!("No credits bought yet. Free tier limits apply."),
    said!("This key has no spending limit."),
    said!("Free tier key. Buy credits to raise the free limits."),
    said!("Total"),
    said!("Granted"),
    said!("Topped up"),
    said!("Credits"),
    said!("Used"),
    said!("Remaining"),
    said!("Key limit remaining"),
    said!("Used by this key"),
    said!("Available"),
    said!("Voucher"),
    said!("Cash"),
    said!("Charged balance"),
    said!("Balance"),
    said!("Credit limit"),
    said!("Pending charges"),
    said!("Outstanding invoices"),
    said!("Token pass left"),
    // Limits
    said!("Token pass"),
    // Why something was not taken back or not done
    said!("This action cannot be taken back."),
    said!("This was taken back already."),
    said!("Wait until the agent has finished."),
    said!("Changes in Git are turned off in the permissions."),
    said!("It was changed again since then."),
    said!("Something else was committed since then."),
    said!("Something else was staged since then."),
    said!("Another branch is checked out now."),
    said!("It is not the last commit any more."),
    said!("The commit was pushed already."),
    said!("The worktree is gone."),
    said!("The worktree has files that are in no commit."),
    said!("It is being made right now."),
    said!("Wait for it first."),
    said!("This chat is still working."),
    said!("Another chat is working in the project."),
    said!("Try again when it is done."),
    said!("There is nothing to take back."),
];

/// A line about an account: "Granted: $2.40" or a sentence.
pub fn of_account(line: &str) -> String {
    match line.split_once(": ") {
        Some((name, amount)) if KNOWN.contains(&name) => {
            let amount = match amount.split_once(" of ") {
                Some((left, whole)) => tr!(
                    "{left} of {whole}",
                    left = amount_of(left),
                    whole = amount_of(whole)
                ),
                None => amount_of(amount),
            };
            format!("{}: {amount}", look(name))
        }
        _ if KNOWN.contains(&line) => look(line).to_owned(),
        _ => line.to_owned(),
    }
}

/// What the core said, sentence by sentence in the language of the window.
pub fn of_core(text: &str) -> String {
    let mut whole = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find(". ").map_or(rest.len(), |at| at + 1);
        let (sentence, after) = rest.split_at(end);
        whole.push_str(&one(sentence));
        rest = after.trim_start_matches(' ');
        whole.push_str(&after[..after.len() - rest.len()]);
    }
    whole
}

fn one(sentence: &str) -> String {
    if KNOWN.contains(&sentence) {
        return look(sentence).to_owned();
    }
    let between = |start: &str| sentence.strip_prefix(start)?.strip_suffix('.');
    if let Some(label) = between("The window is ") {
        return tr!("The window is {label}.", label);
    }
    if let Some(label) = between("The app is ") {
        return tr!("The app is {label}.", label);
    }
    if let Some(code) = between("The server answered with status ") {
        return tr!("The server answered with status {code}.", code);
    }
    of_refusal(sentence).unwrap_or_else(|| sentence.to_owned())
}
