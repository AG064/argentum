// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The settings with the real runtime: what is set is stored, and it is there again
//! after a restart.

use argentum_view::{
    domain::{HarnessAvailability, SurfaceId},
    jobs::{Job, Pairing, Secret, SignIn},
    settings::{By, Kind, SETTINGS, Setting, Value},
};

use super::*;

/// Only the owner's own computer has these: a voice, fonts and paired devices.
const ELSEWHERE: [&str; 4] = [
    "voice.name",
    "look.font",
    "look.code-font",
    "devices.remote",
];

/// Another value than the one that is set.
fn other(setting: &Setting, now: &Value) -> Option<Value> {
    if ELSEWHERE.contains(&setting.id) {
        return None;
    }
    let text = |text: &str| Some(Value::Is(text.into()));
    match setting.kind {
        Kind::Switch => Some(Value::On(!now.on())),
        Kind::Choice(choices) => {
            let mut words = choices.iter().map(|(word, _)| *word);
            text(words.find(|word| *word != now.word())?)
        }
        Kind::Amount { min, max, .. } => {
            let other = if now.amount() == Some(max) { min } else { max };
            Some(Value::Amount(Some(other)))
        }
        Kind::Pick { .. } => text("stand-in/stand-in"),
        Kind::Text { .. } => text(match setting.id {
            "usage.currency" => "\u{20ac}",
            "models.images" => "looks-at-pictures",
            "local.temperature" => "0.7",
            "local.top-p" => "0.9",
            "local.top-k" => "40",
            "local.repeat-penalty" => "1.1",
            "web.search-address" => "http://127.0.0.1:8888/search",
            other => panic!("{other} needs a value here"),
        }),
    }
}

impl Room {
    /// Everything that is stored was read.
    fn read_settings(&mut self) {
        let began = Instant::now();
        let there = |known: &Known| {
            known.missing().is_empty() && known.harness().is_some() && known.worktrees.is_some()
        };
        while !there(&self.known) {
            self.pump();
            assert!(began.elapsed() < TIME, "{:?}", self.known.missing());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn job(&mut self, job: Job) -> Vec<Report> {
        self.reports.clear();
        let same = |other: &Job| std::mem::discriminant(other) == std::mem::discriminant(&job);
        self.order(Order::Job(job.clone()));
        let began = Instant::now();
        loop {
            self.pump();
            let ended = self.reports.iter().position(|report| match report {
                Report::Done(other) | Report::Failed { job: other, .. } => same(other),
                _ => false,
            });
            if let Some(ended) = ended {
                return self.reports.drain(..=ended).collect();
            }
            assert!(began.elapsed() < TIME, "waited for {job:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[track_caller]
    pub(super) fn does(&mut self, job: Job) {
        let last = self.job(job).pop();
        assert!(matches!(last, Some(Report::Done(_))), "{last:?}");
    }

    fn kept(&self, key: &str) -> bool {
        let kept = self.secrets.0.lock().expect("the secrets");
        kept.iter().any(|(name, _)| name.contains(key))
    }
}

/// The most important promise of a settings page: a change is not lost. Every setting
/// there is gets another value here, so a new one cannot be forgotten.
#[test]
fn every_setting_is_stored_and_there_after_a_restart() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.read_settings();
    // What belongs to a module is only there while the module is on, and some modules are
    // there on Windows only.
    let module = |setting: &argentum_view::settings::Setting| {
        let needs = setting.needs?.split('/').next()?;
        needs.starts_with("module.").then_some(needs)
    };
    let harness = room.known.harness().expect("read");
    let missing: Vec<String> = harness
        .capabilities
        .iter()
        .filter(|one| one.availability != HarnessAvailability::Available)
        .map(|one| one.id.clone())
        .collect();
    let here = |module: &&str| !missing.iter().any(|one| one == module);
    let modules: Vec<_> = SETTINGS.iter().filter_map(module).filter(here).collect();
    for module in &modules {
        room.order(Order::App(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: (*module).to_owned(),
            enabled: true,
        }));
    }
    let began = Instant::now();
    while let Some(off) = modules.iter().find(|module| !room.known.is_on(module)) {
        room.pump();
        assert!(
            began.elapsed() < TIME,
            "{off} does not turn on: {:?}",
            room.desk.notice()
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let mut changed = Vec::new();
    for setting in SETTINGS {
        if module(setting).is_some_and(|module| !here(&module)) {
            continue;
        }
        let Some(value) = other(setting, &room.book.get(setting.id)) else {
            continue;
        };
        let set = room.book.set(setting.id, value.clone(), By::Owner);
        assert!(set.is_ok(), "{}: {value:?} {set:?}", setting.id);
        // One after the other, as someone does it.
        for order in room.known.store(&room.book) {
            room.order(order);
        }
        changed.push((setting.id, value));
    }
    assert!(changed.len() > 50, "{} settings", changed.len());

    let refused = std::mem::take(&mut room.refused);
    let mut room = room.again();
    room.read_settings();
    let began = Instant::now();
    let differs = |room: &Room| {
        let mut changed = changed.iter();
        changed.find(|(id, value)| room.book.get(id) != *value)
    };
    while let Some((id, value)) = differs(&room) {
        room.pump();
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{id} is {:?} and not {value:?}: {refused:?}",
            room.book.get(id)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_new_project_shows_its_chats() {
    let mut room = Room::empty();
    room.read_settings();
    let shown = |room: &Room, wanted| {
        let harness = room.known.harness().expect("read");
        let mut surfaces = harness.surfaces.iter();
        surfaces.any(|surface| surface.id == wanted && surface.visible)
    };
    assert!(shown(&room, SurfaceId::Sessions) && shown(&room, SurfaceId::ContextMeter));
    assert!(!shown(&room, SurfaceId::StatusBar));
}

/// A provider that is added answers at once only when there is none that can.
#[test]
fn a_provider_comes_with_its_key_and_goes_with_it() {
    let mut room = Room::empty();
    room.read_settings();
    let key = || Some(Secret::new("not-a-real-key"));
    let add = |preset: &str| Job::AddProvider {
        preset: preset.into(),
        key: key(),
    };
    let chosen = |room: &Room| room.known.selected().map(|profile| profile.id.clone());
    room.does(add("deepseek"));
    assert_eq!(chosen(&room).as_deref(), Some("deepseek"));
    assert!(room.known.has_key("deepseek") && room.kept("deepseek"));

    room.does(add("openrouter"));
    assert!(room.known.profile("openrouter").is_some());
    assert_eq!(
        chosen(&room).as_deref(),
        Some("deepseek"),
        "the chat keeps its model"
    );

    room.does(Job::RemoveKey {
        provider: "deepseek".into(),
    });
    assert!(!room.known.has_key("deepseek") && !room.kept("deepseek"));

    room.does(Job::RemoveProvider {
        provider: "openrouter".into(),
    });
    assert!(room.known.profile("openrouter").is_none() && !room.kept("openrouter"));

    // Nothing is left of what could not be added.
    let refused = room.job(add("no-such-provider")).pop();
    assert!(
        matches!(refused, Some(Report::Failed { .. })),
        "{refused:?}"
    );
    assert!(!room.kept("no-such"));
}

/// A report goes through more hands than the order did, so the key is not in it.
#[test]
fn a_report_never_carries_a_key() {
    let mut room = Room::empty();
    let job = Job::SaveKey {
        provider: "deepseek".into(),
        key: Secret::new("not-a-real-key"),
    };
    match room.job(job).pop() {
        Some(Report::Done(Job::SaveKey { key, .. })) => assert_eq!(key.reveal(), ""),
        other => panic!("{other:?}"),
    }
    assert!(room.kept("deepseek"));
}

#[test]
fn a_token_is_kept_until_it_is_removed() {
    let mut room = Room::empty();
    let wrong = room.job(Job::SaveToken {
        token: Secret::new("two words"),
    });
    assert!(
        matches!(wrong.last(), Some(Report::Failed { .. })),
        "{wrong:?}"
    );
    room.does(Job::SaveToken {
        token: Secret::new("hf_notARealTokenNotARealToken"),
    });
    assert!(room.known.token && room.kept("huggingface"));
    room.does(Job::RemoveToken);
    assert!(!room.known.token && !room.kept("huggingface"));
}

#[test]
fn a_usage_source_is_added_and_removed() {
    let mut room = Room::empty();
    room.read_settings();
    room.does(Job::AddSource {
        address: "https://limits.example.com/me".into(),
        key: Some(Secret::new("not-a-real-key")),
    });
    room.order(Order::App(AppCommand::LoadUsageSettings));
    let sources = |room: &Room| {
        let usage = room.known.usage_settings().expect("read");
        usage
            .sources
            .iter()
            .map(|one| one.id.clone())
            .collect::<Vec<_>>()
    };
    let began = Instant::now();
    while sources(&room).is_empty() {
        room.pump();
        assert!(began.elapsed() < TIME);
    }
    let id = sources(&room).remove(0);
    assert!(room.kept(&id));
    room.does(Job::RemoveSource { id: id.clone() });
    assert!(!room.kept(&id));
    let refused = room.job(Job::AddSource {
        address: "http://limits.example.com/me".into(),
        key: None,
    });
    assert!(
        matches!(refused.last(), Some(Report::Failed { .. })),
        "{refused:?}"
    );
}

/// Nothing outside reaches this computer before a device is paired.
#[test]
fn no_device_may_connect_before_one_is_paired() {
    let mut room = Room::empty();
    let refused = room.job(Job::LetDevices(true));
    let Some(Report::Failed { why, .. }) = refused.last() else {
        panic!("{refused:?}");
    };
    assert_eq!(why, "Pair a device first.");
    room.job(Job::LoadDevices);
    let devices = room.known.read();
    let remote = devices.iter().find(|(id, _)| *id == "devices.remote");
    assert_eq!(remote.map(|(_, value)| value.on()), Some(false));
    let left = room.job(Job::LeavePairing);
    assert!(left.contains(&Report::Pairing(Pairing::Idle)), "{left:?}");
    let left = room.job(Job::LeaveSignIn);
    assert!(left.contains(&Report::SignIn(SignIn::Idle)), "{left:?}");
}

/// What waits for a device or a browser does not hold the window when it closes.
#[test]
fn closing_does_not_wait_for_another_device() {
    let mut room = Room::empty();
    room.order(Order::Job(Job::FindDevice {
        // An address for documentation. Nobody answers there.
        address: "192.0.2.1:9".into(),
    }));
    std::thread::sleep(Duration::from_millis(100));
    let began = Instant::now();
    room.host.take().expect("open").close();
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn without_an_engine_no_model_can_start() {
    let mut room = Room::empty();
    let checked = room.job(Job::CheckModel {
        name: "none.gguf".into(),
    });
    let failed =
        |report: &Report| matches!(report, Report::Start(argentum_view::jobs::Start::Failed(_)));
    assert!(checked.iter().any(failed), "{checked:?}");
    // Nor can one that does not run be measured.
    let measured = room.job(Job::MeasureSpeed);
    let unknown = Report::Speed(argentum_view::jobs::Speed::Unknown);
    assert!(measured.contains(&unknown), "{measured:?}");
    let failed_job = matches!(measured.last(), Some(Report::Failed { .. }));
    assert!(failed_job, "{measured:?}");
    let facts = room.job(Job::LoadFacts);
    let named = |report: &Report| matches!(report, Report::Facts(facts) if facts.iter().any(|(name, _)| name == "System"));
    assert!(facts.iter().any(named), "{facts:?}");
}
