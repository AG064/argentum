// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    usage_settings::ModelPrice, AuditId, Capability, GrantScope, GrantSubject,
    HarnessExecutionPolicy, LayoutProfile, ProjectId, ProviderKind, SessionId, StandingKind,
};
use argentum_harness::{HarnessFacts, HarnessRegistry};
use time::{macros::date, OffsetDateTime};

use super::*;
use crate::{approvals::Where, desk::Choice};

fn profile(id: &str, model: &str, selected: bool) -> ProviderProfile {
    ProviderProfile {
        id: id.into(),
        label: id.to_uppercase(),
        kind: ProviderKind::OpenAiCompatible,
        endpoint: format!("https://{id}.example.test/v1/"),
        model: model.into(),
        selected,
    }
}

/// Everything read once, as the runtime reports it at the start.
fn known() -> (Known, Book) {
    let mut known = Known::default();
    let snapshot = HarnessRegistry::built_in().unwrap().snapshot(
        &LayoutProfile::default(),
        &HarnessExecutionPolicy::default(),
        &HarnessFacts::default(),
    );
    let events = [
        AppEvent::HarnessSnapshotLoaded(snapshot),
        AppEvent::UiPreferencesLoaded {
            preferences: Box::default(),
            source: UiChangeSource::User,
            summary: String::new(),
            undo: None,
        },
        AppEvent::ModuleSettingsSnapshot {
            settings: ModuleSettings::default(),
        },
        AppEvent::ModelTiersLoaded {
            settings: ModelTierSettings::default(),
            profiles: Vec::new(),
            selected_profile_id: None,
            plan_model: None,
            recap_after: Default::default(),
            notice: None,
            refused: false,
        },
        AppEvent::LimitsLoaded {
            tool_limits: ToolLimitOverrides::default(),
            command_line: ToolLimitOverrides::default(),
            run_budget: RunBudget::default(),
            compact_at: Vec::new(),
            can_save_tool_limits: true,
        },
        AppEvent::UsageSettingsLoaded {
            settings: UsageSettings::default(),
        },
        AppEvent::WorktreesChanged(Worktrees::default()),
        AppEvent::LocalPresetsLoaded {
            presets: Vec::new(),
            chosen: None,
            suggested: "gpu-8gb".into(),
        },
        AppEvent::ProviderProfilesSnapshot {
            profiles: vec![profile("one", "alpha", true), profile("two", "beta", false)],
        },
    ];
    for event in &events {
        assert!(known.take(event).shown, "{event:?}");
        assert_eq!(known.take(event), NOTHING, "{event:?}");
    }
    known.report(&Report::Local(BTreeMap::new()));
    known.report(&Report::Devices(Devices::default()));
    let mut book = Book::default();
    let (look, values) = (known.look().cloned(), known.read());
    book.adopt(look.as_ref(), values, By::Elsewhere);
    assert!(book.changes().is_empty());
    assert_eq!(known.store(&book), [], "reading is no change");
    (known, book)
}

fn app(order: &Order) -> &AppCommand {
    match order {
        Order::App(command) => command,
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_setting_is_read_and_stored() {
    let (mut known, mut book) = known();
    let read: BTreeSet<_> = known.read().into_iter().map(|(id, _)| id).collect();
    for setting in SETTINGS.iter().filter(|one| !one.id.starts_with("look.")) {
        assert!(read.contains(setting.id), "{} is not read", setting.id);
    }
    for setting in SETTINGS {
        let old = book.get(setting.id);
        let new = match setting.kind {
            crate::settings::Kind::Switch => Value::On(!old.on()),
            crate::settings::Kind::Choice(choices) => choices
                .iter()
                .map(|(word, _)| Value::is(word))
                .find(|value| *value != old)
                .unwrap(),
            crate::settings::Kind::Amount { min, max, .. } => {
                Value::Amount(Some(if old.amount() == Some(max) { min } else { max }))
            }
            crate::settings::Kind::Pick { .. } if setting.id.starts_with("models.") => {
                Value::is("two/vendor/gamma")
            }
            _ => Value::is("CHF"),
        };
        book.set(setting.id, new.clone(), By::Owner).unwrap();
        let orders = known.store(&book);
        assert!(!orders.is_empty(), "{} is stored nowhere", setting.id);
        assert_eq!(known.store(&book), [], "{} is stored twice", setting.id);
        if !setting.id.starts_with("look.") {
            assert_eq!(known.value(setting.id), Some(new), "{}", setting.id);
        }
        // What cannot be stored is read again, so the page never shows a wish.
        for order in &orders {
            match order {
                Order::App(command) => assert!(Known::read_again(command).is_some()),
                Order::Job(job) => assert!(Known::look_again(job).is_some()),
                order => panic!("{order:?}"),
            }
        }
    }
}

/// Two changes follow each other faster than they are stored. The report about the
/// first one must not take the second one back.
#[test]
fn a_late_report_does_not_undo_a_newer_change() {
    let (mut known, mut book) = known();
    let look = |percent| {
        let preferences = UiPreferences {
            font_percent: percent,
            ..UiPreferences::default()
        };
        News::Event(Box::new(AppEvent::UiPreferencesLoaded {
            preferences: Box::new(preferences),
            source: UiChangeSource::User,
            summary: String::new(),
            undo: None,
        }))
    };
    let usage = |currency: &str, refresh_minutes| {
        News::Event(Box::new(AppEvent::UsageSettingsLoaded {
            settings: UsageSettings {
                currency: currency.into(),
                refresh_minutes,
                ..UsageSettings::default()
            },
        }))
    };
    let minutes = UsageSettings::default().refresh_minutes;
    for (percent, currency) in [(110, "\u{20ac}"), (120, "\u{a3}")] {
        let size = Value::Amount(Some(percent));
        book.set("look.text-size", size, By::Owner).unwrap();
        book.set("usage.currency", Value::is(currency), By::Owner)
            .unwrap();
        assert_eq!(known.store(&book).len(), 2);
    }
    let shown = |book: &Book| {
        let size = book.get("look.text-size").amount();
        (size, book.get("usage.currency").word().to_owned())
    };
    let newest = (Some(120), "\u{a3}".to_owned());
    known.hear(&look(110), &mut book);
    known.hear(&usage("\u{20ac}", minutes), &mut book);
    assert_eq!(shown(&book), newest);
    known.hear(&look(120), &mut book);
    known.hear(&usage("\u{a3}", minutes), &mut book);
    assert_eq!(shown(&book), newest);
    assert!(known.store(&book).is_empty(), "all of it is stored");
    // From now on a report counts again, whoever made the change.
    known.hear(&look(90), &mut book);
    known.hear(&usage("$", minutes), &mut book);
    assert_eq!(shown(&book), (Some(90), "$".to_owned()));
}

#[test]
fn a_refused_change_goes_back_to_what_is_stored() {
    let (mut known, mut book) = known();
    book.set(
        "usage.run-tokens",
        Value::Amount(Some(9_000_000)),
        By::Owner,
    )
    .unwrap();
    let orders = known.store(&book);
    let again = Known::read_again(app(&orders[0])).unwrap();
    known.forget(&again);
    let took = known.take(&AppEvent::LimitsLoaded {
        tool_limits: ToolLimitOverrides::default(),
        command_line: ToolLimitOverrides::default(),
        run_budget: RunBudget::default(),
        compact_at: Vec::new(),
        can_save_tool_limits: true,
    });
    assert_eq!(took, VALUES);
    book.adopt(None, known.read(), By::Elsewhere);
    assert!(book.changes().is_empty());
}

#[test]
fn a_model_for_a_task_leaves_the_others_alone() {
    let (mut known, mut book) = known();
    // One the owner named with the CLI.
    let own = ModelTier {
        name: "planning".into(),
        profile_id: "one".into(),
        model: "own".into(),
    };
    let tiers = |settings: &[Order]| match app(&settings[0]) {
        AppCommand::SaveModelTiers { settings } => settings.clone(),
        other => panic!("{other:?}"),
    };
    known.take(&AppEvent::ModelTiersLoaded {
        settings: ModelTierSettings {
            tiers: vec![own.clone()],
            ..ModelTierSettings::default()
        },
        profiles: Vec::new(),
        selected_profile_id: None,
        plan_model: None,
        recap_after: Default::default(),
        notice: None,
        refused: false,
    });
    let pick = |book: &mut Book, id: &str, model: &str| {
        book.set(id, Value::is(model), By::Owner).unwrap();
    };
    pick(&mut book, "models.planning", "two/big");
    let settings = tiers(&known.store(&book));
    assert!(settings.tiers.contains(&own));
    assert_eq!(settings.tier_for(ModelStep::Planning).unwrap().model, "big");
    settings.validate().unwrap();

    // The chat is with "one", so this step stays with the chat's own model.
    assert!(known.told("models.planning").is_some());
    assert_eq!(known.told("models.editing"), None);

    // The same model for another task needs no second entry.
    pick(&mut book, "models.editing", "two/big");
    let settings = tiers(&known.store(&book));
    assert_eq!((settings.tiers.len(), settings.steps.len()), (2, 2));
    // Another one for the first task leaves the second as it was.
    pick(&mut book, "models.planning", "two/small");
    let settings = tiers(&known.store(&book));
    assert_eq!(settings.tier_for(ModelStep::Editing).unwrap().model, "big");
    assert_eq!(
        settings.tier_for(ModelStep::Planning).unwrap().model,
        "small"
    );
    settings.validate().unwrap();
    for id in ["models.planning", "models.editing"] {
        pick(&mut book, id, "");
    }
    let settings = tiers(&known.store(&book));
    assert_eq!((settings.tiers, settings.steps.len()), (vec![own], 0));
}

#[test]
fn helpers_have_a_model_and_a_number_of_their_own() {
    let (mut known, mut book) = known();
    assert_eq!(book.get("models.helpers-at-once"), Value::is("3"));
    assert!(known.store(&book).is_empty());
    let mut set = |id: &str, value: &str| {
        book.set(id, Value::is(value), By::Owner).unwrap();
        let orders = known.store(&book).into_iter().map(|order| match order {
            Order::App(AppCommand::SetModuleSetting {
                module_id,
                key,
                value,
            }) => format!("{module_id} {key} {value}"),
            other => panic!("{other:?}"),
        });
        (orders.collect::<Vec<_>>(), known.told("models.helpers"))
    };
    let (orders, told) = set("models.helpers", "two/big");
    assert_eq!(orders, ["helpers model two/big"]);
    assert_eq!(told.as_deref(), Some("Sends what helpers read to TWO"));
    // The provider of the chats reads it anyway.
    let (orders, told) = set("models.helpers", "one/small");
    assert_eq!((orders.len(), told), (1, None));
    assert_eq!(set("models.helpers-at-once", "2").0, ["helpers at-once 2"]);
    assert_eq!(set("models.helpers-at-once", "3").0, ["helpers at-once 3"]);
    assert!(set("models.helpers-at-once", "3").0.is_empty());
}

#[test]
fn a_model_for_plans_says_who_else_reads_the_chat() {
    let (mut known, mut book) = known();
    let choice = |known: &Known| {
        known
            .planner()
            .map(|one| known.model_name(&one.profile_id, &one.model))
    };
    assert_eq!(choice(&known), None);
    book.set("models.plans", Value::is("two/big"), By::Owner)
        .unwrap();
    let orders = known.store(&book);
    let [Order::App(AppCommand::SetPlanModel { model: Some(model) })] = &orders[..] else {
        panic!("{orders:?}");
    };
    assert_eq!(
        (model.profile_id.as_str(), model.model.as_str()),
        ("two", "big")
    );
    assert_eq!(choice(&known).as_deref(), Some("big"));
    assert!(known.told("models.plans").is_some());
    assert_eq!(known.told("models.planning"), None);

    // The provider of the chats reads them anyway.
    book.set("models.plans", Value::is("one/small"), By::Owner)
        .unwrap();
    known.store(&book);
    assert_eq!(known.told("models.plans"), None);
    book.set("models.plans", Value::is(""), By::Owner).unwrap();
    let orders = known.store(&book);
    assert!(matches!(
        &orders[..],
        [Order::App(AppCommand::SetPlanModel { model: None })]
    ));
    assert_eq!(choice(&known), None);
}

#[test]
fn use_is_counted_by_day_and_priced_where_a_price_is_known() {
    let (mut known, _) = known();
    let row = |day: &str, model: &str, input: u64| UsageDayRow {
        day: day.into(),
        model: model.into(),
        turns: 1,
        input_tokens: input,
        cached_input_tokens: 0,
        output_tokens: 0,
    };
    known.take(&AppEvent::ProviderUsageLoaded {
        rows: Vec::new(),
        daily: vec![
            row("2026-12-25", "alpha", 1_000_000),
            row("2026-12-25", "beta", 3_000_000),
            row("2026-12-23", "alpha", 2_000_000),
            row("2026-12-01", "alpha", 7),
        ],
        projects: Vec::new(),
    });
    let spent = known.spent(7, date!(2026 - 12 - 25));
    assert_eq!(
        (spent.days.len(), spent.tokens, spent.cost),
        (7, 6_000_000, None)
    );
    assert_eq!(spent.days[6].tokens, 4_000_000);
    assert_eq!(spent.days[5].tokens, 0);

    let order = known.change_usage(|settings| {
        let price = ModelPrice {
            model: "alpha".into(),
            input: 2_000_000,
            cached_input: None,
            output: 4_000_000,
        };
        settings.set_price("alpha", Some(price));
    });
    assert!(order.is_some());
    let spent = known.spent(7, date!(2026 - 12 - 25));
    assert_eq!(spent.cost, Some(6_000_000));
    let models: Vec<_> = spent
        .models
        .iter()
        .map(|one| (one.model.as_str(), one.cost))
        .collect();
    assert_eq!(models, [("alpha", Some(6_000_000)), ("beta", None)]);
    // One of them has no price, so the sum of money is not all of it.
    assert!(spent.is_partly());
    let [one, other] = &spent.models[..] else {
        panic!("{:?}", spent.models);
    };
    assert_eq!(
        (spent.percent(one), spent.percent(other)),
        ("50%".into(), "50%".into())
    );
    assert_eq!(known.priced_models(), ["alpha", "beta"]);
}

#[test]
fn models_are_named_shortly_unless_two_would_be_the_same() {
    let (mut known, _) = known();
    let row = |model: &str, input: u64| UsageDayRow {
        day: "2026-12-25".into(),
        model: model.into(),
        turns: 1,
        input_tokens: input,
        cached_input_tokens: 0,
        output_tokens: 0,
    };
    known.take(&AppEvent::ProviderUsageLoaded {
        rows: Vec::new(),
        daily: vec![
            row("DeepSeek-V4.1-Flash-1017", 9_000_000),
            row("Qwen3-Coder-Next-Q2_K", 900_000),
            row("Qwen3-Coder-Next-Q8_0", 90_000),
            row("somebodys-own", 100),
        ],
        projects: Vec::new(),
    });
    let spent = known.spent(7, date!(2026 - 12 - 25));
    let names: Vec<_> = spent.models.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "DeepSeek V4.1 Flash",
            "Qwen3-Coder-Next-Q2_K",
            "Qwen3-Coder-Next-Q8_0",
            "somebodys-own"
        ]
    );
    let marks: Vec<_> = spent
        .models
        .iter()
        .map(|one| one.maker.map(|maker| maker.mark()))
        .collect();
    assert_eq!(marks, [Some("deepseek"), Some("qwen"), Some("qwen"), None]);
    assert_eq!(spent.percent(&spent.models[0]), "90%");
    assert_eq!(spent.percent(&spent.models[3]), "<1%");
}

#[test]
fn approvals_say_where_they_count_and_checks_are_their_own_list() {
    let (mut known, _) = known();
    let now = OffsetDateTime::UNIX_EPOCH + time::Duration::days(100);
    let chat = SessionId::new_v4();
    let approval = |scope, subject, title: Option<&str>| StandingApproval {
        audit_id: AuditId::new_v4(),
        grant_ids: Vec::new(),
        capabilities: vec![Capability::ExecuteShell],
        scope,
        subject,
        session_title: title.map(str::to_owned),
        created_at: now - time::Duration::days(9),
        uses: 0,
        last_used_at: None,
    };
    let session = |session_id| GrantSubject::Session { session_id };
    let all = vec![
        approval(GrantScope::Session, session(chat), Some("Here")),
        approval(
            GrantScope::Session,
            session(SessionId::new_v4()),
            Some("There"),
        ),
        approval(
            GrantScope::Workspace,
            GrantSubject::Workspace {
                project_id: ProjectId::new_v4(),
            },
            None,
        ),
    ];
    known.take(&AppEvent::StandingApprovalsLoaded {
        approvals: all.clone(),
    });
    let allowed = known.allowed(Some(chat), now);
    let places: Vec<_> = allowed.iter().map(|one| one.place.clone()).collect();
    assert_eq!(
        places,
        [
            Where::Chat,
            Where::OtherChat("There".into()),
            Where::Project
        ]
    );
    assert!(allowed.iter().all(|one| {
        one.kind == StandingKind::Command && one.program.is_empty() && one.days == 9
    }));
    let orders = known.revoke(&[all[0].audit_id]);
    assert!(matches!(
        app(&orders[0]),
        AppCommand::RevokeStandingApproval { audit_id } if *audit_id == all[0].audit_id
    ));
    assert_eq!(known.allowed(Some(chat), now).len(), 2);
}

#[test]
fn models_are_offered_with_the_provider_they_belong_to() {
    let (mut known, _) = known();
    known.providers = vec![Provider {
        id: "two".into(),
        name: "Two".into(),
        mark: None,
        selected: false,
        local: false,
        trouble: None,
        models: vec![Choice {
            id: "vendor/gamma".into(),
            name: "Gamma".into(),
            picked: false,
            free: false,
            inputs: None,
            window: None,
        }],
    }];
    let all: Vec<_> = known.models("models.plans").collect();
    let one = Listed {
        value: "two/vendor/gamma".to_owned(),
        name: "Gamma".to_owned(),
        provider: "Two",
        inputs: None,
    };
    assert_eq!(all, [one]);
    // The chat is with another provider, where a step of its work stays.
    assert_eq!(known.models("models.editing").count(), 0);
    assert_eq!(chosen(&all[0].value), Some(("two", "vendor/gamma")));
    assert_eq!(known.model_name("two", "vendor/gamma"), "Gamma");
    assert_eq!(known.name_of("vendor/gamma"), "Gamma");
    assert_eq!(known.model_name("one", "local.gguf"), "local");
}

/// "Use defaults" stands on a page only when something was changed there, and brings back
/// what a new project starts with.
#[test]
fn a_new_project_has_nothing_to_take_back() {
    let (known, book) = known();
    let registry = HarnessRegistry::built_in().unwrap();
    let standard = registry
        .apply_profile(
            &LayoutProfile::default(),
            argentum_harness::DEFAULT_PROFILE_ID,
        )
        .unwrap();
    let facts = HarnessFacts::default();
    let standard = registry.snapshot(&standard, &HarnessExecutionPolicy::default(), &facts);
    for setting in SETTINGS {
        let Some(surface) = surface(setting.id) else {
            continue;
        };
        let first = standard.surfaces.iter().find(|state| state.id == surface);
        let first = Value::On(first.expect("a part of the window").visible);
        assert_eq!(setting.default(), first, "{}", setting.id);
        assert_eq!(known.value(setting.id), Some(first), "{}", setting.id);
    }
    for page in Place::PAGES {
        assert!(!book.is_changed(page), "{page:?}");
    }
}

#[test]
fn one_model_gets_a_percentage_of_its_own() {
    let (mut known, _) = known();
    let provider = |id: &str, model: &str| Provider {
        id: id.into(),
        name: id.to_uppercase(),
        models: vec![Choice {
            id: model.into(),
            name: model.to_uppercase(),
            picked: false,
            free: false,
            inputs: None,
            window: None,
        }],
        mark: None,
        selected: false,
        local: false,
        trouble: None,
    };
    known.providers = vec![provider("one", "alpha"), provider("two", "vendor/beta")];
    let free = |known: &Known| -> Vec<String> {
        let models = known.without_compact_point();
        models.map(|one| one.value).collect()
    };
    assert_eq!(free(&known), ["one/alpha", "two/vendor/beta"]);
    let own = |command: Option<AppCommand>| match command {
        Some(AppCommand::SetCompactAt {
            profile_id,
            model,
            percent,
        }) => (profile_id, model, percent),
        other => panic!("{other:?}"),
    };
    // It starts with that of all chats, and a name may hold a slash.
    let usual = RunBudget::default().compact_percent;
    let start = own(known.start_compact_point("two/vendor/beta"));
    assert_eq!(start, ("two".into(), "vendor/beta".into(), Some(usual)));

    known.take(&AppEvent::LimitsLoaded {
        tool_limits: ToolLimitOverrides::default(),
        command_line: ToolLimitOverrides::default(),
        run_budget: RunBudget::default(),
        compact_at: vec![CompactPoint {
            profile_id: "two".into(),
            model: "vendor/beta".into(),
            percent: 45,
        }],
        can_save_tool_limits: true,
    });
    assert_eq!(free(&known), ["one/alpha"]);
    let points: Vec<_> = known.compact_points().collect();
    assert_eq!(
        (points.len(), points[0].0.as_str(), points[0].2),
        (1, "two/vendor/beta", 45)
    );

    let read = |text| Known::read_compact_point("two/vendor/beta", text);
    assert_eq!(own(read("60%").unwrap()).2, Some(60));
    assert_eq!(own(read("60").unwrap()).2, Some(60));
    assert!(read("5").is_err() && read("all").is_err());
}
