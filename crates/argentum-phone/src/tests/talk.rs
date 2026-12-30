// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Writing to the agent and reading what it does.

use argentum_view::{
    domain::{
        AppCommand, AppEvent, ChangePreview, FileChangeKind, TaskLifecycle,
        questions::{AskedChoice, AskedQuestion},
        summary_ask::SummaryPart,
    },
    jobs::Job,
};

use super::*;

#[test]
fn a_message_gets_its_answer() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "new" }));
    let turned = rig.part("text")["turned"].clone();
    rig.act(json!({ "do": "write", "text": "Find out why", "turned": turned }));
    rig.act(json!({ "do": "send" }));
    let sent =
        |order: &Order| matches!(order, Order::Send { prompt, .. } if prompt == "Find out why");
    assert!(rig.sent.iter().any(sent), "{:?}", rig.sent);
    let chat = json!(rig.chat()).to_string();
    assert!(chat.contains("Find out why"), "{chat}");
}

/// A chat whose agent wants to run a command.
fn asking() -> Rig {
    let mut rig = Rig::new();
    rig.stage.rewind();
    let chat = rig.stage.chat(1);
    rig.act(json!({ "do": "show", "what": "new" }));
    rig.act(json!({ "do": "chat", "id": chat }));
    let turned = rig.part("text")["turned"].clone();
    let text = argentum_sample::ASKED_SECOND;
    rig.act(json!({ "do": "write", "text": text, "turned": turned }));
    rig.act(json!({ "do": "send" }));
    rig
}

fn answers(rig: &Rig) -> usize {
    let is = |order: &&Order| {
        matches!(
            order,
            Order::App(AppCommand::ApproveTool { .. } | AppCommand::RejectTool { .. })
        )
    };
    rig.sent.iter().filter(is).count()
}

#[test]
fn a_question_carries_each_line_that_would_change() {
    let mut rig = asking();
    let ask = rig.part("ask");
    assert_eq!(ask.get("files"), None);
    let approval_id = serde_json::from_value(ask["id"].clone()).expect("an id");
    let preview = AppEvent::ApprovalPreview {
        approval_id,
        run_id: Default::default(),
        changes: vec![ChangePreview {
            relative_path: "notes.md".into(),
            kind: FileChangeKind::Added,
            additions: 2,
            removals: 0,
            diff: Some("@@ -0,0 +1,2 @@\n+one\n+two\n".into()),
            truncated: true,
        }],
    };
    rig.phone.hear(vec![News::Event(Box::new(preview))]);
    rig.settle();
    let file = &rig.part("ask")["files"][0];
    assert_eq!(file["lines"], json!(["+one", "+two"]));
    assert_eq!(
        (&file["path"], &file["word"]),
        (&json!("notes.md"), &json!("New"))
    );
    assert_eq!((&file["added"], &file["removed"]), (&json!(2), &json!(0)));
    assert!(file["note"].is_string());
}

#[test]
fn a_command_waits_for_a_yes_that_was_meant_for_it() {
    let mut rig = asking();
    let ask = rig.part("ask");
    assert!(ask.to_string().contains("cargo test"), "{ask:#}");
    let yes = json!({ "do": "answer", "id": ask["id"], "how": "once" });
    // A press that was on its way when the question came is no answer.
    rig.act(yes.clone());
    assert_eq!(answers(&rig), 0);
    std::thread::sleep(SETTLES);
    // Nor is an answer to another question.
    rig.act(json!({ "do": "answer", "id": uuid::Uuid::new_v4(), "how": "once" }));
    assert_eq!(answers(&rig), 0);
    rig.act(yes);
    assert_eq!(answers(&rig), 1);
    assert!(rig.part("ask").is_null());
    let chat = json!(rig.chat()).to_string();
    assert!(chat.contains("progress bar"), "{chat}");
}

#[test]
fn an_answer_says_how_long_it_counts_and_the_first_is_for_once() {
    let rig = asking();
    let ask = rig.part("ask");
    let answers = ask["answers"].as_array().expect("answers");
    let all: Vec<_> = answers
        .iter()
        .map(|one| {
            let word = |name: &str| one[name].as_str().unwrap_or_default().to_owned();
            assert!(!word("covers").is_empty(), "{one}");
            (
                word("how"),
                word("time"),
                word("label"),
                one["wide"] == true,
            )
        })
        .collect();
    let all: Vec<_> = all
        .iter()
        .map(|(how, time, label, wide)| (how.as_str(), time.as_str(), label.as_str(), *wide))
        .collect();
    assert_eq!(
        all,
        [
            ("once", "Once", "Allow once", false),
            ("wider:0", "This run", "Allow in this run", true),
            ("wider:1", "This chat", "Allow in this chat", true),
            ("always", "Always", "Always allow", false),
        ]
    );
    assert_eq!(ask["project"], "argentum");
}

#[test]
fn the_notification_follows_the_work() {
    let mut rig = asking();
    let works = rig.part("works");
    assert_eq!(
        (&works["live"], &works["asks"]),
        (&json!(true), &json!(true)),
        "{works}"
    );
    assert_eq!(works["text"], "Needs you");
    assert!(
        works["title"]
            .as_str()
            .is_some_and(|title| !title.is_empty())
    );
    std::thread::sleep(SETTLES);
    let id = rig.part("ask")["id"].clone();
    rig.act(json!({ "do": "answer", "id": id, "how": "once" }));
    let over = rig.part("works");
    assert_eq!(
        (&over["live"], &over["asks"]),
        (&json!(false), &json!(false)),
        "{over}"
    );
    assert_eq!(over["text"], "Done");
    assert_eq!(over["title"], works["title"]);
}

#[test]
fn nothing_works_before_the_first_message() {
    assert!(Rig::new().part("works").is_null());
}

#[test]
#[cfg_attr(
    not(windows),
    ignore = "the samples have the voice modules on Windows only"
)]
fn the_microphone_closes_when_the_app_is_left() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "new" }));
    for (starts, open) in [("dictate", "dictates"), ("talk", "talks")] {
        rig.act(json!({ "do": starts }));
        let shown = rig.part("box");
        assert!(
            shown[open] != json!(false) && !shown[open].is_null(),
            "{starts}: {shown:#}"
        );
        rig.act(json!({ "do": "front", "is": false }));
        let shown = rig.part("box");
        assert!(
            shown[open] == json!(false) || shown[open].is_null(),
            "{starts}: {shown:#}"
        );
        rig.act(json!({ "do": "front", "is": true }));
    }
}

#[test]
fn a_no_runs_nothing() {
    let mut rig = asking();
    std::thread::sleep(SETTLES);
    let id = rig.part("ask")["id"].clone();
    rig.act(json!({ "do": "answer", "id": id, "how": "deny" }));
    let denied = |order: &Order| matches!(order, Order::App(AppCommand::RejectTool { .. }));
    assert!(rig.sent.iter().any(denied));
    assert!(rig.part("ask").is_null());
}

#[test]
fn a_new_screen_gets_the_same_chat() {
    let mut rig = asking();
    std::thread::sleep(SETTLES);
    let id = rig.part("ask")["id"].clone();
    rig.act(json!({ "do": "answer", "id": id, "how": "once" }));
    // What came in pieces is what stands there when it is drawn at once.
    let parts = |rig: &Rig| {
        let mut parts = rig.glass.0.borrow().parts.clone();
        // The message box is told to take the text again.
        parts.remove("text");
        parts
    };
    let (chat, before) = (rig.chat(), parts(&rig));
    assert!(chat.len() > 8);
    *rig.glass.0.borrow_mut() = Seen::default();
    rig.act(json!({ "do": "again" }));
    assert_eq!(rig.chat(), chat);
    assert_eq!(parts(&rig), before);
}

#[test]
fn what_is_written_stays_when_the_screen_is_late() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "new" }));
    let turned = rig.part("text")["turned"].clone();
    rig.act(json!({ "do": "write", "text": "One", "turned": turned }));
    rig.act(json!({ "do": "send" }));
    assert_ne!(rig.part("text")["turned"], turned);
    // The keyboard still sends letters of the message that is already gone.
    rig.act(json!({ "do": "write", "text": "One m", "turned": turned }));
    assert_eq!(rig.phone.desk.compose.text(), "");
}

#[test]
fn an_answer_can_be_copied_and_quoted() {
    let mut rig = Rig::new();
    let run = rig.phone.desk.entries()[0].run;
    rig.act(json!({ "do": "copy", "run": run }));
    let copied = rig.wants().pop().expect("a text for the clipboard");
    assert_eq!(copied["kind"], "copy");
    assert!(copied["text"].as_str().unwrap().contains("busy_timeout"));
    rig.act(json!({ "do": "quote", "text": "one transaction", "aside": false }));
    assert!(rig.phone.desk.compose.text().contains("one transaction"));
}

#[test]
fn folders_of_the_phone_wait_for_android() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "folders", "ever": true }));
    let asked = rig.part("asks");
    assert!(asked.to_string().contains("All files access"), "{asked:#}");
    std::thread::sleep(SETTLES);
    rig.act(json!({ "do": "say", "id": asked["id"], "yes": true }));
    assert_eq!(
        rig.wants().pop().expect("the settings")["kind"],
        "all-files"
    );

    rig.act(json!({ "do": "folders", "ever": false }));
    assert!(rig.part("asks").is_null());
    assert!(rig.part("toast").to_string().contains("own folder"));
}

/// The module is on, and Android still has the last word.
#[test]
#[cfg_attr(not(windows), ignore = "the samples have computer use on Windows only")]
fn phone_use_says_that_android_has_it_off() {
    let mut rig = Rig::new();
    let page = |rig: &mut Rig| {
        rig.act(json!({ "do": "back" }));
        rig.phone.show_item(argentum_view::market::CONTROL.into());
        rig.phone.settle();
        rig.settle();
        rig.page().to_string()
    };
    assert!(page(&mut rig).contains("Phone use"));
    assert!(!page(&mut rig).contains("settings of Android"));
    rig.press("page", "main", &json!("press"));
    let access = rig.part("sheet").to_string();
    assert!(access.contains("in the apps you allow"), "{access}");
    rig.press("sheet", "yes", &json!("press"));
    assert!(page(&mut rig).contains("settings of Android"));
    rig.act(json!({ "do": "system", "languages": ["en-US"], "speech": true, "control": true }));
    assert!(!page(&mut rig).contains("settings of Android"));
}

#[test]
fn archived_chats_stand_under_their_own_row() {
    let mut rig = Rig::new();
    let chat = rig.phone.desk.open().expect("a chat");
    rig.phone.desk.archive(chat, true);
    rig.act(json!({ "do": "show", "what": "new" }));
    let side = rig.part("side");
    assert_eq!(side["archived"], "1 chat");
    assert_eq!(side["away"], Value::Null);
    let listed = side["lines"].clone();
    rig.act(json!({ "do": "show", "what": "archived" }));
    let side = rig.part("side");
    assert_eq!(side["lines"], listed);
    assert_eq!(side["away"][0]["id"], json!(chat));
    rig.act(json!({ "do": "show", "what": "archived" }));
    assert_eq!(rig.part("side")["away"], Value::Null);
}

/// The lines of the drawer that have this field.
fn drawer(rig: &mut Rig, field: &str) -> Vec<Value> {
    let side = rig.part("side");
    let lines = side["lines"].as_array().expect("the list");
    let has = |line: &&Value| line.get(field).is_some();
    lines.iter().filter(has).cloned().collect()
}

#[test]
fn a_chat_of_another_folder_opens_with_its_folder() {
    let mut rig = Rig::new();
    let names = |lines: Vec<Value>| -> Vec<String> {
        let name = |line: &Value| line["name"].as_str().unwrap_or_default().to_owned();
        lines.iter().map(name).collect()
    };
    let folders = drawer(&mut rig, "folder");
    assert_eq!(names(folders.clone()), ["argentum", "website", "notes"]);
    assert_eq!(folders[0]["here"], true);
    let website = folders[1]["folder"].clone();
    let is_seen = |rig: &mut Rig| names(drawer(rig, "id")).contains(&"Faster first paint".into());
    rig.act(json!({ "do": "fold-folder", "path": website }));
    assert!(!is_seen(&mut rig));
    rig.act(json!({ "do": "fold-folder", "path": website }));
    assert!(is_seen(&mut rig));

    let chats = drawer(&mut rig, "id");
    let chat = chats
        .iter()
        .find(|line| line["name"] == "Faster first paint");
    rig.act(json!({ "do": "chat", "id": chat.expect("the chat")["id"] }));
    assert_eq!(rig.phone.desk.title(), "Faster first paint");
    assert_eq!(rig.part("box")["folder"], "website");
    let folders = drawer(&mut rig, "folder");
    assert_eq!(names(folders), ["argentum", "website", "notes"]);
}

#[test]
fn work_does_not_stop_for_another_folder_without_a_word() {
    let mut rig = Rig::new();
    rig.phone.desk.send("Try it again", 0);
    rig.phone.settle();
    assert!(rig.phone.desk.is_working());
    rig.act(json!({ "do": "show", "what": "folders" }));
    rig.press("sheet", "open:A:\\projects\\notes", &json!("press"));
    let toast = rig.part("toast");
    assert_eq!(toast["text"], "Opening notes stops the work here");
    assert_eq!(rig.part("box")["folder"], "argentum");
    rig.act(json!({ "do": "toast-act", "id": toast["id"] }));
    assert_eq!(rig.part("box")["folder"], "notes");
}

#[test]
fn the_menu_of_the_app_holds_what_is_no_part_of_a_chat() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "app" }));
    rig.press("sheet", "settings", &json!("press"));
    assert_eq!(rig.part("sheet"), Value::Null);
    assert_eq!(rig.page()["title"], "Settings");
}

#[test]
fn themes_of_the_marketplace_are_pictures_that_lead_to_their_page() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "market" }));
    let page = rig.page();
    let themes = rows(&page).into_iter().find(|row| row["id"] == "themes");
    let themes = themes.expect("the themes");
    assert_eq!(themes["opens"], true);
    let (all, chosen) = (
        themes["all"].as_array().expect("pictures"),
        &themes["chosen"],
    );
    assert!(all.len() > 10 && chosen.is_u64(), "{themes}");
    rig.press("page", "themes", &json!({ "number": 2 }));
    assert_eq!(rig.page()["title"], all[2]["name"]);
}

/// What the first row with this name takes in, in words.
fn takes(part: &Value, name: &str) -> Value {
    let row = rows(part).into_iter().rfind(|row| row["label"] == name);
    row.unwrap_or_else(|| panic!("no {name}: {part}"))["takes"]["words"].clone()
}

#[test]
fn a_model_says_what_it_takes_in() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "models" }));
    let sheet = rig.part("sheet");
    let claude = takes(&sheet, "Claude Opus 5.6");
    assert_eq!(claude, "Takes text, pictures, files");
    assert_eq!(takes(&sheet, "DeepSeek V4.1 Pro"), "Takes text");
}

#[test]
#[cfg_attr(not(windows), ignore = "models of the Marketplace are for Windows")]
fn a_model_comes_with_or_without_pictures() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "market" }));
    rig.press("page", "kind", &json!({ "number": 4 }));
    assert_eq!(takes(&rig.page(), "Qwen3.5 9B"), "Takes text, pictures");
    rig.press("page", "item:model.qwen3.5-9b", &json!("press"));
    assert_eq!(rig.page()["takes"]["words"], "Takes text, pictures");
    rig.press("page", "pictures", &json!({ "on": false }));
    assert_eq!(rig.page()["takes"]["words"], "Takes text");
}

/// What the page or list on top has, by name.
fn ids(part: &Value) -> Vec<String> {
    let all = rows(part).into_iter();
    all.map(|row| row["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn messages_are_summed_up_from_the_menu_of_one_and_that_is_undone() {
    let mut rig = Rig::new();
    let chat = rig.stage.chat(1);
    rig.act(json!({ "do": "chat", "id": chat }));
    let own = |rig: &Rig| -> Vec<Value> {
        let lines = rig.chat().into_iter();
        lines.filter(|line| line["kind"] == "own").collect()
    };
    let runs: Vec<Value> = own(&rig).iter().map(|line| line["run"].clone()).collect();
    assert_eq!(runs.len(), 2);
    assert_eq!(own(&rig)[0]["more"], true);

    rig.act(json!({ "do": "more", "run": runs[0] }));
    // Nothing stands before the first message.
    assert_eq!(ids(&rig.part("sheet")), ["sum-from", "leave-out"]);
    rig.act(json!({ "do": "more", "run": runs[1] }));
    assert_eq!(ids(&rig.part("sheet")), ["sum-to", "sum-from", "leave-out"]);
    rig.press("sheet", "sum-from", &json!("press"));
    rig.press("sheet", "note", &json!({ "is": "x".repeat(2_001) }));
    rig.press("sheet", "sum-up", &json!("press"));
    assert!(rig.part("sheet").to_string().contains("too long"));
    rig.press("sheet", "note", &json!({ "is": "The numbers" }));
    rig.press("sheet", "sum-up", &json!("press"));
    assert!(rig.part("sheet").is_null());
    let asked = rig.sent.iter().find_map(|order| match order {
        Order::Job(Job::SumUp { ask, .. }) => Some(ask.clone()),
        _ => None,
    });
    let asked = asked.expect("a summary was asked for");
    assert_eq!(asked.note.as_deref(), Some("The numbers"));
    assert!(matches!(asked.part, SummaryPart::From(run) if json!(run) == runs[1]));

    let mark = |rig: &Rig| {
        let mut lines = rig.chat().into_iter();
        lines.find(|line| line["kind"] == "mark")
    };
    let line = mark(&rig).expect("the line of the summary");
    assert_eq!(line["undoes"], true);
    rig.act(json!({ "do": "take-back", "id": line["id"] }));
    let back = |order: &Order| matches!(order, Order::App(AppCommand::TakeBackSummary { .. }));
    assert!(rig.sent.iter().any(back));
    assert!(mark(&rig).is_none());
}

#[test]
fn a_model_gets_a_percentage_of_its_own_and_loses_it() {
    let mut rig = Rig::new();
    rig.go(Place::Models);
    rig.press("page", "compact-with", &json!("press"));
    let first = ids(&rig.part("sheet")).swap_remove(0);
    rig.press("sheet", &first, &json!("press"));
    let own = |rig: &Rig| {
        let mut rows = rows(&rig.page()).into_iter();
        rows.find(|row| {
            row["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("compact:"))
        })
    };
    let row = own(&rig).expect("a row of its own");
    assert_eq!((&row["kind"], &row["now"]), (&json!("slider"), &json!(80)));
    let id = row["id"].as_str().unwrap().to_owned();
    rig.press("page", &id, &json!({ "number": 45 }));
    assert_eq!(own(&rig).unwrap()["now"], 45);
    let remove = own(&rig).unwrap()["more"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.press("page", &remove, &json!("press"));
    assert!(own(&rig).is_none());
}

/// A run that ends with two questions, the second one with more than one right answer.
fn questioned() -> Rig {
    let mut rig = asking();
    std::thread::sleep(SETTLES);
    let ask = rig.part("ask");
    rig.act(json!({ "do": "answer", "id": ask["id"], "how": "once" }));
    let run_id = rig.phone.desk.entries().last().expect("a run").run;
    let asked = |text: &str, choices: &[&str], several| AskedQuestion {
        text: text.into(),
        choices: choices.iter().map(|one| AskedChoice::read(one)).collect(),
        several,
    };
    let questions = vec![
        asked(
            "Which table?",
            &["(Recommended) sessions", "archive"],
            false,
        ),
        asked("Which columns can go?", &["one", "two"], true),
    ];
    let question = AppEvent::QuestionAsked {
        run_id,
        question: questions[0].text.clone(),
        choices: Vec::new(),
        questions,
    };
    let lifecycle = TaskLifecycle::Complete;
    let ends = AppEvent::RunStatusChanged { run_id, lifecycle };
    for event in [question, ends] {
        rig.phone.hear(vec![News::Event(Box::new(event))]);
    }
    rig.settle();
    rig
}

impl Rig {
    fn answers(&mut self, what: &str) {
        let id = self.part("asking")["id"].as_str().unwrap().to_owned();
        self.press("dock", &format!("{id}:{what}"), &json!("press"));
    }

    fn last_own(&self) -> Value {
        let lines = self.chat();
        let own = lines.iter().rev().find(|line| line["kind"] == "own");
        own.expect("a message").clone()
    }

    fn write(&mut self, text: &str) {
        let turned = self.part("text")["turned"].clone();
        self.act(json!({ "do": "write", "text": text, "turned": turned }));
    }
}

#[test]
fn questions_are_answered_one_after_the_other() {
    let mut rig = questioned();
    let first = rig.part("asking");
    assert_eq!(first["text"], "Which table?");
    assert_eq!(
        (&first["place"], &first["ready"]),
        (&json!("1 of 2"), &json!(false))
    );
    assert_eq!(first["choices"][0]["recommended"], true);
    assert_eq!(first["choices"][0]["text"], "sessions");
    rig.answers("go");
    assert_eq!(rig.part("asking"), first, "there is no answer yet");
    rig.answers("0");
    rig.answers("go");
    let second = rig.part("asking");
    assert_eq!(
        (&second["place"], &second["several"]),
        (&json!("2 of 2"), &json!(true))
    );
    // A second press on what was shown before does nothing to this one.
    rig.press(
        "dock",
        &format!("{}:skip", first["id"].as_str().unwrap()),
        &json!("press"),
    );
    assert_eq!(rig.part("asking"), second);
    rig.answers("fold");
    assert_eq!(rig.part("asking")["folded"], true);
    rig.answers("fold");
    rig.answers("1");
    let id = format!("{}:own", second["id"].as_str().unwrap());
    rig.press("dock", &id, &json!({ "types": "three" }));
    assert_eq!(rig.part("asking")["takes_own"], true);
    rig.answers("go");
    assert!(rig.part("asking").is_null());
    let own = rig.last_own();
    assert_eq!(
        own["parts"],
        json!([
            { "quote": true, "text": "Which table?" },
            { "text": "sessions" },
            { "quote": true, "text": "Which columns can go?" },
            { "text": "two\nthree" },
        ])
    );
}

#[test]
fn a_goal_is_set_by_a_message_and_comes_back_when_it_was_removed() {
    let mut rig = questioned();
    rig.answers("close");
    assert!(rig.part("asking").is_null());
    rig.write("./goal The import shows its progress");
    rig.act(json!({ "do": "send" }));
    let goal = |rig: &Rig| {
        let rows = rig.part("above");
        let mut rows = rows.as_array().expect("rows").clone().into_iter();
        rows.find(|row| row["id"] == "goal")
    };
    let row = goal(&rig).expect("the goal");
    assert_eq!(row["on_box"], true);
    assert_eq!(row["text"], "The import shows its progress");
    assert_eq!(row["acts"][0]["icon"], "pause");
    rig.press("dock", "goal:pause", &json!("press"));
    assert_eq!(goal(&rig).expect("the goal")["text"], "Paused goal");
    rig.press("dock", "goal", &json!("press"));
    rig.press("dock", "goal-remove", &json!("press"));
    assert_eq!(goal(&rig), None);
    let toast = rig.part("toast");
    assert_eq!(
        (&toast["text"], &toast["act"]),
        (&json!("Goal removed"), &json!("Undo"))
    );
}
