// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Phone use: computer use for an Android phone, with the same two tools.
//!
//! The Android app has an accessibility service, which the owner turns on in
//! Android settings. It reads the controls of the application in front and
//! presses them, so no picture of the screen is taken or sent. This module
//! decides what is read, named, pressed and refused. The service is only its
//! hands, reached through [`Device`], so all of it is tested without a phone.
//!
//! A run stays in one application and stops when another one comes to the front.
//! Argentum itself, Android settings, permission dialogs, installers, terminals
//! and password managers are never read or pressed, and password fields are
//! never used.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use argentum_domain::desktop::{click_point, validate_run, DesktopStep, DesktopStepKind};
use argentum_domain::UiColor;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::screen_view::{
    changes, lines, number, one_line, whole_view, words, Can, Control, Found, Target, KIND_WAIT,
    MAX_NAME, MAX_VALUE,
};
use crate::sign::{self, Colors, Text};

/// Controls read from one screen, and applications listed.
const MAX_NODES: usize = 2_000;
const MAX_APPS: usize = 300;
/// How long a step waits for its control, an application for its start, and a
/// whole run for everything. Phones animate, so this is longer than on a PC.
const STEP_WAIT: Duration = Duration::from_secs(5);
const OPEN_WAIT: Duration = Duration::from_secs(8);
const RUN_WAIT: Duration = Duration::from_secs(60);
/// The screen is still once it has not changed for this long.
const QUIET: Duration = Duration::from_millis(150);
/// The same between two steps, once the last one has shown an effect.
const QUIET_BETWEEN: Duration = Duration::from_millis(60);
/// How long an application that just opened may show nothing with words on it.
const START_WAIT: Duration = Duration::from_secs(3);
/// Between two windows, for example while a menu closes, none is in front.
const NO_WINDOW_WAIT: Duration = Duration::from_secs(1);
const SETTLE_WAIT: Duration = Duration::from_millis(1_500);
const POLL: Duration = Duration::from_millis(25);
const LOOK_AGAIN: Duration = Duration::from_millis(300);

/// Applications a run never reads or presses, besides Argentum itself: they could
/// widen what Argentum may do, install programs, or they hold secrets.
const REFUSED: [&str; 22] = [
    "com.android.systemui",
    "com.android.vpndialogs",
    "com.google.android.gms",
    "com.android.vending",
    "com.sec.android.app.samsungapps",
    "com.xiaomi.mipicks",
    "com.huawei.appmarket",
    "org.fdroid.fdroid",
    "com.miui.securitycenter",
    "com.termux",
    "com.x8bit.bitwarden",
    "com.bitwarden.authenticator",
    "com.agilebits.onepassword",
    "com.onepassword.android",
    "com.dashlane",
    "com.lastpass.lpandroid",
    "keepass2android.keepass2android",
    "com.kunzisoft.keepass",
    "com.google.android.apps.authenticator2",
    "com.azure.authenticator",
    "com.authy.authy",
    "com.google.android.apps.walletnfcrel",
];

/// Whether a package is one a run stays out of. Phone makers rename the system
/// ones, so those are known by a part of the name.
fn refused(package: &str) -> bool {
    let package = package.to_ascii_lowercase();
    package.is_empty()
        || REFUSED.iter().any(|name| {
            package
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
        || package.split('.').any(|part| part == "argentum")
        || package.ends_with(".settings")
        || [
            "packageinstaller",
            "permissioncontroller",
            "credentialmanager",
            "termux",
        ]
        .iter()
        .any(|part| package.contains(part))
}

/// The accessibility service, as the Android app reaches it: one request and one
/// answer, both JSON. The service checks again what it is told to press.
pub trait Device: Send + Sync {
    /// `None` when the app could not ask the service at all.
    fn call(&self, request: &str) -> Option<String>;
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PhoneError {
    #[error("phone use works only in the Argentum app on Android")]
    Unavailable,
    #[error("phone use is off in Android. Ask the owner to turn it on: Android Settings, Accessibility, Argentum phone use. If Android calls it a restricted setting, first allow restricted settings in the app info of Argentum")]
    ServiceOff,
    #[error("the phone is locked. The owner has to unlock it")]
    Locked,
    #[error("the owner pressed Stop on the screen. Do not use the phone again in this run")]
    StoppedByOwner,
    #[error("this application is never used by a run, because it could change what Argentum may do, install programs, or it holds secrets")]
    Refused,
    #[error("{0}")]
    Input(String),
    #[error("the application did not open")]
    NotOpened,
    #[error("the phone gave an answer that cannot be read")]
    BadAnswer,
    #[error("phone use was cancelled")]
    Cancelled,
}

/// What a run did and what the screen shows now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneReport {
    pub done: usize,
    pub steps: usize,
    pub stopped: Option<String>,
    pub elapsed: Duration,
    pub text: String,
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Gives phone use its hands. The Android app does this once, at its start.
pub fn connect(device: Arc<dyn Device>) {
    let _ = ENGINE.set(Engine::new(device));
}

fn engine() -> Result<&'static Engine, PhoneError> {
    ENGINE.get().ok_or(PhoneError::Unavailable)
}

/// The applications a run may use, one per line.
pub fn apps() -> Result<String, PhoneError> {
    engine()?.apps()
}

/// Reads one application, or carries out steps in it and says what changed. It is
/// opened first when it is not in front.
pub fn run(
    viewer: &str,
    app: &str,
    steps: &[DesktopStep],
    cancel: &CancellationToken,
) -> Result<PhoneReport, PhoneError> {
    engine()?.run(viewer, app, steps, cancel)
}

/// The name of the application a run means, for an approval.
pub fn app_label(app: &str) -> Option<String> {
    let engine = engine().ok()?;
    let app = engine.find_app(app).ok()?;
    Some(format!("{:?} ({})", app.name, app.package))
}

/// An approval is waiting. Argentum comes to the front, or nobody would see it.
pub fn ask_owner() {
    if let Ok(engine) = engine() {
        let _ = engine.ask(&json!({"op": "argentum"}));
    }
}

/// The run is over, so the sign on the screen goes.
pub fn finished(viewer: &str) {
    if let Some(engine) = ENGINE.get() {
        engine.finished(viewer);
    }
}

/// The owner pressed Stop on the sign. Every run that used the phone loses it.
pub fn stop_by_owner() {
    if let Some(engine) = ENGINE.get() {
        engine.stop_by_owner();
    }
}

#[derive(Debug, Clone, Deserialize)]
struct App {
    name: String,
    package: String,
}

/// A control as the service reads it, parents before children.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Raw {
    depth: usize,
    class: String,
    text: String,
    /// The description for screen readers.
    about: String,
    hint: String,
    id: String,
    flags: u32,
    /// Left, top, right and bottom on the screen.
    place: [i32; 4],
}

const CLICK: u32 = 1;
const CHECKABLE: u32 = 1 << 1;
const CHECKED: u32 = 1 << 2;
const EDIT: u32 = 1 << 3;
const SCROLL: u32 = 1 << 4;
const ENABLED: u32 = 1 << 5;
const FOCUSED: u32 = 1 << 6;
const SELECTED: u32 = 1 << 7;
const VISIBLE: u32 = 1 << 8;
const PASSWORD: u32 = 1 << 9;
const EXPAND: u32 = 1 << 10;
const COLLAPSE: u32 = 1 << 11;
const SHOW: u32 = 1 << 12;

impl Raw {
    fn is(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    fn acts(&self) -> bool {
        self.flags & (CLICK | EDIT | SCROLL | EXPAND | COLLAPSE) != 0
    }

    fn words(&self) -> &str {
        if self.about.trim().is_empty() {
            &self.text
        } else {
            &self.about
        }
    }

    fn role(&self) -> &'static str {
        let class = self.class.rsplit(['.', '$']).next().unwrap_or("");
        if self.is(EDIT) {
            "edit"
        } else if class.contains("Radio") {
            "radio"
        } else if self.is(CHECKABLE) {
            "checkbox"
        } else if class.contains("SeekBar") || class.contains("Slider") {
            "slider"
        } else if class.contains("Spinner") {
            "combobox"
        } else if class.contains("Progress") {
            "progress"
        } else if class.contains("WebView") {
            "document"
        } else if self.is(CLICK) {
            "button"
        } else if self.is(SCROLL) {
            "list"
        } else if class.contains("Image") {
            "image"
        } else if !self.text.is_empty() {
            "text"
        } else {
            "group"
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Screen {
    /// The package in front.
    app: String,
    #[serde(default)]
    name: String,
    /// The reading the numbers of the controls belong to.
    serial: u64,
    /// Counts what Android said about changes, so a wait costs nothing.
    changes: u64,
    nodes: Vec<Raw>,
}

struct Node {
    control: Control,
    /// Its number in the reading of the service.
    index: usize,
    place: [i32; 4],
}

impl AsRef<Control> for Node {
    fn as_ref(&self) -> &Control {
        &self.control
    }
}

impl AsMut<Control> for Node {
    fn as_mut(&mut self) -> &mut Control {
        &mut self.control
    }
}

/// Turns what Android reports into what a person sees. A row of a list is one
/// thing to press, though Android reports the row without a name and its words and
/// its switch as things inside it.
fn controls(raw: &[Raw]) -> Vec<Node> {
    let raw = &raw[..raw.len().min(MAX_NODES)];
    let mut taken = vec![false; raw.len()];
    let mut nodes = Vec::new();
    for (index, one) in raw.iter().enumerate() {
        if taken[index] {
            continue;
        }
        let password = one.is(PASSWORD);
        let mut name = if password || (one.is(EDIT) && one.about.trim().is_empty()) {
            one.hint.clone()
        } else {
            one.words().to_owned()
        };
        let mut toggle = one.is(CHECKABLE).then(|| one.is(CHECKED));
        if one.is(CLICK) && !one.is(EDIT) {
            let nameless = name.trim().is_empty();
            let mut words = Vec::new();
            let mut switches = Vec::new();
            let mut inside_other = None;
            let children = raw
                .iter()
                .enumerate()
                .skip(index + 1)
                .take_while(|(_, child)| child.depth > one.depth);
            for (child_index, child) in children {
                if inside_other.is_some_and(|depth| child.depth > depth) {
                    continue;
                }
                inside_other = None;
                if child.acts() || child.is(PASSWORD) {
                    // It is pressed by itself, and keeps what is in it.
                    inside_other = Some(child.depth);
                } else if child.is(CHECKABLE) {
                    switches.push(child_index);
                } else if child.is(VISIBLE) && !child.words().trim().is_empty() && nameless {
                    words.push(child.words().trim().to_owned());
                    taken[child_index] = true;
                }
            }
            if nameless {
                name = words.join(", ");
            }
            if let ([switch], None) = (switches.as_slice(), toggle) {
                toggle = Some(raw[*switch].is(CHECKED));
                taken[*switch] = true;
            }
        }
        let role = match one.role() {
            "button" if toggle.is_some() => "checkbox",
            role => role,
        };
        nodes.push(Node {
            index,
            place: one.place,
            control: Control {
                role,
                name: one_line(&name, MAX_NAME),
                id: one_line(one.id.rsplit('/').next().unwrap_or(""), 64),
                value: (one.is(EDIT) && !password).then(|| one_line(&one.text, MAX_VALUE)),
                toggle,
                expanded: match (one.is(EXPAND), one.is(COLLAPSE)) {
                    (true, false) => Some(false),
                    (false, true) => Some(true),
                    _ => None,
                },
                selected: one.is(SELECTED),
                enabled: one.is(ENABLED),
                focused: one.is(FOCUSED),
                offscreen: !one.is(VISIBLE),
                password,
                can: Can {
                    invoke: one.is(CLICK),
                    toggle: toggle.is_some(),
                    select: false,
                    expand: one.is(EXPAND) || one.is(COLLAPSE),
                    set: one.is(EDIT) && !password,
                    scroll: one.is(SCROLL),
                    scroll_to: one.is(SHOW),
                },
                depth: one.depth,
                at: None,
                number: 0,
            },
        });
    }
    number(&mut nodes);
    nodes
}

enum Stop {
    /// The whole call failed.
    Failed(PhoneError),
    /// This step could not be done.
    Reason(String),
}

impl From<PhoneError> for Stop {
    fn from(error: PhoneError) -> Self {
        Self::Failed(error)
    }
}

struct Engine {
    device: Arc<dyn Device>,
    /// One run uses the phone at a time.
    busy: Mutex<()>,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    /// The application and the lines each viewer was sent last.
    kept: HashMap<String, (String, Vec<String>)>,
    using: HashSet<String>,
    stopped: HashSet<String>,
}

impl Engine {
    fn new(device: Arc<dyn Device>) -> Self {
        Self {
            device,
            busy: Mutex::new(()),
            seen: Mutex::new(Seen::default()),
        }
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Shows that the phone is in use, with the cursor on `place` when one is given.
    fn sign(&self, place: Option<[i32; 4]>, words: String) -> Result<Value, PhoneError> {
        let colors = Colors::now();
        let android = |color: UiColor| i32::from_be_bytes([255, color.r, color.g, color.b]);
        self.ask(&json!({
            "op": "sign",
            "on": true,
            "place": place,
            "words": words,
            "line": android(colors.line),
            "ink": android(colors.ink),
            "rim": colors.rim.map(android),
            "stop": sign::say(Text::Stop),
            "stop-about": sign::say(Text::StopAbout),
        }))
    }

    fn ask(&self, request: &Value) -> Result<Value, PhoneError> {
        let answer = self
            .device
            .call(&request.to_string())
            .ok_or(PhoneError::ServiceOff)?;
        let answer: Value = serde_json::from_str(&answer).map_err(|_| PhoneError::BadAnswer)?;
        match answer.get("error").and_then(Value::as_str) {
            None => Ok(answer),
            Some("off") => Err(PhoneError::ServiceOff),
            Some("locked") => Err(PhoneError::Locked),
            Some(other) => Err(PhoneError::Input(
                match other {
                    "changed" => "the control changed before it could be used",
                    "covered" => "something else lies over that place",
                    "refused" => "the control did not take the action",
                    "nothing" => "no application is in front",
                    _ => "the phone could not do that",
                }
                .into(),
            )),
        }
    }

    fn all_apps(&self) -> Result<(Vec<App>, String), PhoneError> {
        let answer = self.ask(&json!({"op": "apps"}))?;
        let front = answer["front"].as_str().unwrap_or("").to_owned();
        let mut apps: Vec<App> =
            serde_json::from_value(answer["apps"].clone()).map_err(|_| PhoneError::BadAnswer)?;
        apps.truncate(MAX_APPS);
        apps.retain(|app| !refused(&app.package));
        for app in &mut apps {
            app.name = one_line(&app.name, 80);
        }
        apps.sort_by_key(|app| app.name.to_lowercase());
        Ok((apps, front))
    }

    fn apps(&self) -> Result<String, PhoneError> {
        let (apps, front) = self.all_apps()?;
        let lines = apps
            .iter()
            .map(|app| {
                let state = if app.package == front {
                    ", in front"
                } else {
                    ""
                };
                format!("{:?} ({}{state})", app.name, app.package)
            })
            .collect::<Vec<_>>();
        Ok(if lines.is_empty() {
            "No application can be used.".into()
        } else {
            lines.join("\n")
        })
    }

    fn find_app(&self, wanted: &str) -> Result<App, PhoneError> {
        let wanted = wanted.trim();
        let (apps, _) = self.all_apps()?;
        if let Some(app) = apps.iter().find(|app| app.package == wanted) {
            return Ok(app.clone());
        }
        if refused(wanted) && wanted.contains('.') {
            return Err(PhoneError::Refused);
        }
        let plain = wanted.to_lowercase();
        let named = |same: &dyn Fn(&str) -> bool| {
            apps.iter()
                .filter(|app| same(&app.name.to_lowercase()))
                .collect::<Vec<_>>()
        };
        let mut matches = named(&|name| name == plain);
        if matches.is_empty() {
            matches = named(&|name| name.contains(&plain));
        }
        match matches.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(PhoneError::Input(
                "no application has that name. List the applications first".into(),
            )),
            many => Err(PhoneError::Input(format!(
                "more than one application matches. Name one of: {}",
                many.iter()
                    .take(6)
                    .map(|app| app.package.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        }
    }

    fn look(&self) -> Result<Screen, PhoneError> {
        let answer = self.ask(&json!({"op": "look"}))?;
        serde_json::from_value(answer).map_err(|_| PhoneError::BadAnswer)
    }

    fn count(&self) -> Result<u64, PhoneError> {
        self.ask(&json!({"op": "changes"}))?["changes"]
            .as_u64()
            .ok_or(PhoneError::BadAnswer)
    }

    /// Between two actions, whether to go on.
    fn check(&self, viewer: &str, cancel: &CancellationToken) -> Result<(), PhoneError> {
        if cancel.is_cancelled() {
            return Err(PhoneError::Cancelled);
        }
        if self.seen().stopped.contains(viewer) {
            return Err(PhoneError::StoppedByOwner);
        }
        Ok(())
    }

    fn run(
        &self,
        viewer: &str,
        wanted: &str,
        steps: &[DesktopStep],
        cancel: &CancellationToken,
    ) -> Result<PhoneReport, PhoneError> {
        validate_run(wanted, steps).map_err(|error| PhoneError::Input(error.into()))?;
        for step in steps {
            if step.kind == DesktopStepKind::Keys {
                keys(step)?;
            }
        }
        self.check(viewer, cancel)?;
        let clock = Instant::now();
        let app = self.find_app(wanted)?;
        let _busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        self.check(viewer, cancel)?;
        self.seen().using.insert(viewer.to_owned());
        self.sign(None, sign::say(Text::LookingAtScreen))?;
        let mut screen = self.open(&app, viewer, cancel)?;
        let mut done = 0;
        let mut stopped = None;
        for (index, step) in steps.iter().enumerate() {
            if clock.elapsed() > RUN_WAIT {
                stopped = Some("the run took longer than 60 seconds".to_owned());
                break;
            }
            let say = |name: &str| words(step, name, index + 1, steps.len());
            match self.step(&app, step, &mut screen, viewer, cancel, &say) {
                Ok(()) => done += 1,
                Err(Stop::Failed(
                    error @ (PhoneError::Cancelled
                    | PhoneError::StoppedByOwner
                    | PhoneError::ServiceOff),
                )) => return Err(error),
                Err(Stop::Failed(error)) => {
                    stopped = Some(format!("{}: {error}", step.describe()));
                    break;
                }
                Err(Stop::Reason(reason)) => {
                    stopped = Some(format!("{}: {reason}", step.describe()));
                    break;
                }
            }
        }
        let _ = self.sign(None, sign::say(Text::Thinking));
        if !steps.is_empty() {
            screen = self.look_when_quiet(viewer, cancel)?;
        }
        let view = if screen.app == app.package {
            let now = lines(&controls(&screen.nodes));
            let before = self
                .seen()
                .kept
                .insert(viewer.to_owned(), (app.package.clone(), now.clone()))
                .filter(|(package, _)| !steps.is_empty() && *package == app.package);
            before
                .and_then(|(_, before)| changes(&before, &now))
                .unwrap_or_else(|| whole_view(&now))
        } else {
            // What another application shows is not read without being asked for.
            self.seen().kept.remove(viewer);
            elsewhere(&screen)
        };
        let elapsed = clock.elapsed();
        let head = match (&stopped, steps.is_empty()) {
            (_, true) => String::new(),
            (None, _) => format!("All {done} steps done in {} ms.\n", elapsed.as_millis()),
            (Some(reason), _) => {
                format!("Stopped after {done} of {} steps. {reason}\n", steps.len())
            }
        };
        Ok(PhoneReport {
            done,
            steps: steps.len(),
            stopped,
            elapsed,
            text: head + &view,
        })
    }

    /// The screen of `app`, once it is in front.
    fn open(
        &self,
        app: &App,
        viewer: &str,
        cancel: &CancellationToken,
    ) -> Result<Screen, PhoneError> {
        match self.look() {
            Ok(screen) if screen.app == app.package => return Ok(screen),
            // Nothing in front is no reason not to open something.
            Ok(_) | Err(PhoneError::Input(_)) => {}
            Err(error) => return Err(error),
        }
        self.ask(&json!({"op": "open", "app": app.package}))?;
        let deadline = Instant::now() + OPEN_WAIT;
        while Instant::now() < deadline {
            self.check(viewer, cancel)?;
            std::thread::sleep(POLL * 4);
            if self.look().is_ok_and(|screen| screen.app == app.package) {
                let mut screen = self.look_when_quiet(viewer, cancel)?;
                // Many applications show an empty page or a picture first.
                let started = Instant::now();
                while screen.app == app.package
                    && !controls(&screen.nodes)
                        .iter()
                        .any(|node| !node.control.name.trim().is_empty())
                    && started.elapsed() < START_WAIT
                {
                    self.wait_for_change(screen.changes)?;
                    screen = self.look_when_quiet(viewer, cancel)?;
                }
                if screen.app == app.package {
                    return Ok(screen);
                }
            }
        }
        Err(PhoneError::NotOpened)
    }

    /// The screen once Android has said nothing new for a moment.
    fn look_when_quiet(
        &self,
        viewer: &str,
        cancel: &CancellationToken,
    ) -> Result<Screen, PhoneError> {
        self.settle(None, viewer, cancel)?;
        self.look_between_windows(viewer, cancel)
    }

    /// The screen after a step that began on `before`.
    fn look_after(
        &self,
        before: &Screen,
        viewer: &str,
        cancel: &CancellationToken,
    ) -> Result<Screen, PhoneError> {
        self.settle(Some(before.changes), viewer, cancel)?;
        self.look_between_windows(viewer, cancel)
    }

    fn look_between_windows(
        &self,
        viewer: &str,
        cancel: &CancellationToken,
    ) -> Result<Screen, PhoneError> {
        let deadline = Instant::now() + NO_WINDOW_WAIT;
        loop {
            match self.look() {
                Err(PhoneError::Input(_)) if Instant::now() < deadline => {
                    self.check(viewer, cancel)?;
                    std::thread::sleep(POLL);
                }
                other => return other,
            }
        }
    }

    /// Waits until Android has said nothing new for a moment. With the count from
    /// before a step, a shorter moment is enough once the step has shown an effect.
    fn settle(
        &self,
        before: Option<u64>,
        viewer: &str,
        cancel: &CancellationToken,
    ) -> Result<(), PhoneError> {
        let deadline = Instant::now() + SETTLE_WAIT;
        let mut last = self.count()?;
        let mut since = Instant::now();
        loop {
            let quiet = if before.is_some_and(|before| before != last) {
                QUIET_BETWEEN
            } else {
                QUIET
            };
            if since.elapsed() >= quiet || Instant::now() >= deadline {
                break;
            }
            self.check(viewer, cancel)?;
            std::thread::sleep(POLL);
            let now = self.count()?;
            if now != last {
                last = now;
                since = Instant::now();
            }
        }
        Ok(())
    }

    fn wait_for_change(&self, seen: u64) -> Result<(), PhoneError> {
        let start = Instant::now();
        while start.elapsed() < LOOK_AGAIN && self.count()? == seen {
            std::thread::sleep(POLL);
        }
        Ok(())
    }

    fn step(
        &self,
        app: &App,
        step: &DesktopStep,
        screen: &mut Screen,
        viewer: &str,
        cancel: &CancellationToken,
        say: &dyn Fn(&str) -> String,
    ) -> Result<(), Stop> {
        use DesktopStepKind as K;
        let started = Instant::now();
        let deadline = started + STEP_WAIT;
        let on = step.on.as_deref().map(str::trim).unwrap_or("");
        if step.kind == K::Keys && on.is_empty() {
            // Only real key names are shown, never text that was meant to be typed.
            let keys = keys(step)?;
            let _ = self.sign(None, say(""));
            for key in keys {
                self.check(viewer, cancel)?;
                self.ask(&json!({"op": "key", "app": app.package, "key": key}))?;
                *screen = self.look_after(screen, viewer, cancel)?;
            }
            return Ok(());
        }
        if step.kind == K::Click {
            if let Some((x, y)) = click_point(on) {
                self.check(viewer, cancel)?;
                let place = [x - 1, y - 1, x + 1, y + 1];
                let _ = self.sign(Some(place), say(""));
                self.ask(&json!({"op": "tap", "app": app.package, "at": [x, y]}))?;
                *screen = self.look_after(screen, viewer, cancel)?;
                return Ok(());
            }
        }
        let mut target = Target::parse(on);
        let mut brought = false;
        loop {
            self.check(viewer, cancel)?;
            if screen.app != app.package {
                return Err(Stop::Reason(elsewhere(screen)));
            }
            let nodes = controls(&screen.nodes);
            let found = if on.is_empty() {
                // Typing without a name goes to the field in use.
                nodes
                    .iter()
                    .position(|node| node.control.focused && node.control.role == "edit")
                    .map_or(Found::None, Found::One)
            } else {
                target.find(&nodes, step.kind, &|node: &Node| {
                    ready(&node.control).is_ok()
                })
            };
            let reason = match found {
                Found::One(index) => {
                    let node = &nodes[index];
                    match ready(&node.control) {
                        _ if node.control.password => {
                            return Err(Stop::Reason("password fields are never used".into()))
                        }
                        Ok(()) if step.kind == K::Wait => return Ok(()),
                        Ok(()) => match self.act(app, screen, node, step, say) {
                            // The screen moved on after it was read. Look again.
                            Err(PhoneError::Input(reason)) if reason.contains("changed before") => {
                                reason
                            }
                            Err(error) => return Err(error.into()),
                            Ok(()) => {
                                *screen = self.look_after(screen, viewer, cancel)?;
                                return Ok(());
                            }
                        },
                        Err(_)
                            if !brought
                                && node.control.enabled
                                && node.control.offscreen
                                && node.control.can.scroll_to =>
                        {
                            // Further down on the same page. Bring it on the screen.
                            brought = true;
                            let _ = self.tell(app, screen, node, "show", "");
                            *screen = self.look_after(screen, viewer, cancel)?;
                            continue;
                        }
                        Err(reason) => reason.to_owned(),
                    }
                }
                Found::Many(names) => format!(
                    "more than one control matches. Name one of: {}",
                    names.join(", ")
                ),
                Found::None if on.is_empty() => "no text field is in use".to_owned(),
                Found::None => "there is no such control".to_owned(),
            };
            if started.elapsed() > KIND_WAIT
                && target.any_kind(&nodes, step.kind, &|node: &Node| {
                    ready(&node.control).is_ok()
                })
            {
                continue;
            }
            if Instant::now() > deadline {
                return Err(Stop::Reason(reason));
            }
            self.wait_for_change(screen.changes)?;
            *screen = self.look_between_windows(viewer, cancel)?;
        }
    }

    fn act(
        &self,
        app: &App,
        screen: &Screen,
        node: &Node,
        step: &DesktopStep,
        say: &dyn Fn(&str) -> String,
    ) -> Result<(), PhoneError> {
        use DesktopStepKind as K;
        let kind = step.kind;
        let text = step.text.as_deref().unwrap_or("");
        let control = &node.control;
        let unable = || {
            Err(PhoneError::Input(
                "this control cannot do that. Look at the application for what it can do".into(),
            ))
        };
        let _ = self.sign(Some(node.place), say(&control.name));
        let action = match kind {
            K::Check if control.can.toggle => {
                if control.toggle == Some(text == "on") {
                    return Ok(());
                }
                if control.can.invoke {
                    "press"
                } else {
                    "tap"
                }
            }
            K::Check if control.can.select && text == "on" => {
                if control.selected {
                    return Ok(());
                }
                if control.can.invoke {
                    "press"
                } else {
                    "tap"
                }
            }
            K::Press if control.can.invoke => "press",
            // Words inside something pressable, or a control that only takes a tap.
            K::Press | K::Click => "tap",
            K::Set if control.can.set => "set",
            K::Type if control.can.set => "add",
            K::Expand | K::Collapse if control.can.expand => {
                if control.expanded == Some(kind == K::Expand) {
                    return Ok(());
                }
                if kind == K::Expand {
                    "expand"
                } else {
                    "collapse"
                }
            }
            K::Scroll if control.can.scroll => text,
            _ => return unable(),
        };
        self.tell(app, screen, node, action, text)
    }

    fn tell(
        &self,
        app: &App,
        screen: &Screen,
        node: &Node,
        action: &str,
        text: &str,
    ) -> Result<(), PhoneError> {
        self.ask(&json!({
            "op": "act",
            "app": app.package,
            "serial": screen.serial,
            "index": node.index,
            "action": action,
            "text": text,
        }))
        .map(|_| ())
    }

    fn finished(&self, viewer: &str) {
        let last = {
            let mut seen = self.seen();
            seen.kept.remove(viewer);
            seen.stopped.remove(viewer);
            seen.using.remove(viewer) && seen.using.is_empty()
        };
        if last {
            let _ = self.ask(&json!({"op": "sign", "on": false}));
        }
    }

    fn stop_by_owner(&self) {
        let mut seen = self.seen();
        let using = seen.using.clone();
        seen.stopped.extend(using);
    }
}

fn elsewhere(screen: &Screen) -> String {
    if refused(&screen.app) {
        return "A part of the phone that runs never use is in front now, such as a permission question, Android settings or Argentum. The owner has to answer it.".into();
    }
    format!(
        "Another application is in front now: {:?} ({}). Name it in a new run to use it.",
        one_line(&screen.name, 80),
        one_line(&screen.app, 120)
    )
}

fn ready(control: &Control) -> Result<(), &'static str> {
    if control.password {
        Err("password fields are never used")
    } else if !control.enabled {
        Err("the control is disabled")
    } else if control.offscreen {
        Err("the control is not on the screen. Scroll its list first")
    } else {
        Ok(())
    }
}

/// The keys a phone has.
fn keys(step: &DesktopStep) -> Result<Vec<&'static str>, PhoneError> {
    step.text
        .as_deref()
        .unwrap_or("")
        .split_whitespace()
        .map(|key| match key.to_ascii_lowercase().as_str() {
            "back" => Ok("back"),
            "home" => Ok("home"),
            "enter" => Ok("enter"),
            _ => Err(PhoneError::Input(
                "a phone has the keys Back, Home and Enter".into(),
            )),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    const ON: u32 = ENABLED | VISIBLE;

    fn raw(depth: usize, class: &str, text: &str, flags: u32) -> Raw {
        Raw {
            depth,
            class: format!("android.widget.{class}"),
            text: text.into(),
            flags: flags | ON,
            place: [0, 0, 100, 40],
            ..Raw::default()
        }
    }

    /// A small phone: a clock with alarms, a shop, and things runs stay out of.
    #[derive(Default)]
    struct Phone {
        state: Mutex<State>,
        serial: AtomicU64,
    }

    struct State {
        front: String,
        on: bool,
        note: String,
        dialog: bool,
        saved: bool,
        shown: bool,
        log: Vec<String>,
        service: bool,
        locked: bool,
        /// Pressing Save brings up a permission question.
        gone_after_press: bool,
        /// How often the screen is still empty after the application opened.
        empty: usize,
        /// How often no window is in front after a press.
        between: usize,
    }

    impl Default for State {
        fn default() -> Self {
            Self {
                front: "com.argentum".into(),
                on: false,
                note: String::new(),
                dialog: false,
                saved: false,
                shown: false,
                log: Vec::new(),
                service: true,
                locked: false,
                gone_after_press: false,
                empty: 0,
                between: 0,
            }
        }
    }

    impl State {
        fn nodes(&self) -> Vec<Raw> {
            if self.front != "com.clock" {
                return vec![raw(0, "FrameLayout", "Card number 4111", 0)];
            }
            if self.dialog {
                return vec![
                    raw(0, "FrameLayout", "", 0),
                    raw(1, "Button", "OK", CLICK),
                    raw(1, "Button", "Cancel", CLICK),
                ];
            }
            let check = if self.on { CHECKED } else { 0 };
            let mut nodes = vec![
                raw(0, "FrameLayout", "", 0),
                raw(1, "RecyclerView", "", SCROLL),
                raw(2, "LinearLayout", "", CLICK),
                raw(3, "TextView", "07:00", 0),
                raw(3, "TextView", "Every day", 0),
                raw(3, "Switch", "", CHECKABLE | check),
                raw(2, "LinearLayout", "", CLICK),
                raw(3, "TextView", "08:30", 0),
                raw(3, "ImageButton", "", CLICK),
                raw(1, "EditText", &self.note, EDIT | FOCUSED),
                raw(1, "EditText", "hunter2", EDIT | PASSWORD),
                raw(1, "Button", "Save", CLICK),
            ];
            nodes[8].about = "Delete".into();
            nodes[9].hint = "Label".into();
            nodes[10].hint = "PIN".into();
            if !self.shown {
                nodes[11].flags = CLICK | ENABLED | SHOW;
            }
            if self.saved {
                nodes.push(raw(1, "TextView", "Saved", 0));
            }
            nodes
        }
    }

    impl Device for Phone {
        fn call(&self, request: &str) -> Option<String> {
            let mut state = self.state.lock().unwrap();
            if !state.service {
                return None;
            }
            let request: Value = serde_json::from_str(request).unwrap();
            let op = request["op"].as_str().unwrap();
            if !matches!(op, "changes" | "look" | "apps") {
                state.log.push(op.into());
            }
            if state.locked {
                return Some(json!({"error": "locked"}).to_string());
            }
            let answer = match op {
                "apps" => json!({"front": state.front, "apps": [
                    {"name": "Clock", "package": "com.clock"},
                    {"name": "Shop", "package": "com.shop"},
                    {"name": "Shop Pro", "package": "com.shop.pro"},
                    {"name": "Settings", "package": "com.android.settings"},
                    {"name": "Argentum", "package": "com.argentum"},
                ]}),
                "look" if state.between > 0 && state.on => {
                    state.between -= 1;
                    json!({"error": "nothing"})
                }
                "look" if state.empty > 0 && state.front == "com.clock" => {
                    state.empty -= 1;
                    json!({"app": state.front, "name": "", "serial": 0, "changes": 0, "nodes": [
                        {"depth": 0, "class": "FrameLayout", "text": "", "about": "", "hint": "",
                         "id": "", "flags": SCROLL | ENABLED | VISIBLE, "place": [0, 0, 9, 9]}
                    ]})
                }
                "look" => {
                    let serial = self.serial.fetch_add(1, Ordering::SeqCst) + 1;
                    let nodes = state
                        .nodes()
                        .iter()
                        .map(|n| {
                            json!({"depth": n.depth, "class": n.class, "text": n.text,
                                "about": n.about, "hint": n.hint, "id": n.id,
                                "flags": n.flags, "place": n.place})
                        })
                        .collect::<Vec<_>>();
                    json!({"app": state.front, "name": "", "serial": serial, "changes": 0, "nodes": nodes})
                }
                "changes" => json!({"changes": 0}),
                "open" => {
                    state.front = request["app"].as_str().unwrap().into();
                    json!({})
                }
                "act" => {
                    assert_eq!(
                        request["serial"].as_u64(),
                        Some(self.serial.load(Ordering::SeqCst))
                    );
                    let index = request["index"].as_u64().unwrap() as usize;
                    let text = request["text"].as_str().unwrap().to_owned();
                    match (request["action"].as_str().unwrap(), index) {
                        ("press", 2) => state.on = !state.on,
                        ("press", 11) if !state.shown => panic!("pressed out of sight"),
                        ("press", 11) if state.gone_after_press => {
                            state.front = "com.google.android.permissioncontroller".into();
                        }
                        ("press", 11) => state.dialog = true,
                        ("press", 1) if state.dialog => {
                            state.dialog = false;
                            state.saved = true;
                        }
                        ("down", 1) => {}
                        ("show", 11) => state.shown = true,
                        ("set", 9) => state.note = text,
                        ("add", 9) => state.note.push_str(&text),
                        other => panic!("{other:?}"),
                    }
                    json!({})
                }
                "key" => {
                    state.front = "com.launcher".into();
                    json!({})
                }
                "sign" | "argentum" | "tap" => json!({}),
                other => panic!("{other}"),
            };
            Some(answer.to_string())
        }
    }

    fn phone() -> (Arc<Phone>, Engine) {
        let phone = Arc::new(Phone::default());
        (phone.clone(), Engine::new(phone))
    }

    fn step(kind: DesktopStepKind, on: &str, text: Option<&str>) -> DesktopStep {
        DesktopStep {
            kind,
            on: (!on.is_empty()).then(|| on.into()),
            text: text.map(Into::into),
        }
    }

    #[test]
    fn a_row_of_a_list_is_one_thing_with_its_words_and_its_switch() {
        let (phone, engine) = phone();
        let cancel = CancellationToken::new();
        let look = engine.run("a", "clock", &[], &cancel).unwrap();
        assert_eq!(phone.state.lock().unwrap().front, "com.clock");
        assert_eq!(
            look.text,
            "group\nlist\ncheckbox \"07:00, Every day\" off\nbutton \"08:30\"\n\
             button \"Delete\"\nedit \"Label\" = \"\" focused\nedit \"PIN\" password, not usable\n\
             (1 more controls are scrolled out of view)\n"
        );
        assert!(!look.text.contains("hunter2"));
    }

    #[test]
    fn a_run_goes_through_a_dialog_and_sends_back_what_changed() {
        use DesktopStepKind as K;
        let (_, engine) = phone();
        let cancel = CancellationToken::new();
        engine.run("a", "com.clock", &[], &cancel).unwrap();
        let steps = [
            step(K::Check, "07:00, Every day", Some("on")),
            step(K::Check, "07:00", Some("on")),
            step(K::Set, "Label", Some("Wake")),
            step(K::Type, "", Some(" up")),
            step(K::Scroll, "list", Some("down")),
            step(K::Press, "Save", None),
            step(K::Press, "OK", None),
            step(K::Wait, "Saved", None),
        ];
        let run = engine.run("a", "Clock", &steps, &cancel).unwrap();
        assert_eq!((run.done, &run.stopped), (8, &None), "{}", run.text);
        assert!(run.text.contains("+ checkbox \"07:00, Every day\" on"));
        assert!(run.text.contains("+ edit \"Label\" = \"Wake up\" focused"));
        assert!(!run.text.contains("08:30"), "only changes: {}", run.text);
    }

    #[test]
    fn a_run_stays_in_its_application_and_out_of_the_refused_ones() {
        use DesktopStepKind as K;
        let (phone, engine) = phone();
        let cancel = CancellationToken::new();
        let apps = engine.apps().unwrap();
        assert_eq!(
            apps,
            "\"Clock\" (com.clock)\n\"Shop\" (com.shop)\n\"Shop Pro\" (com.shop.pro)"
        );
        for name in ["com.android.settings", "com.argentum"] {
            assert_eq!(
                engine.run("a", name, &[], &cancel),
                Err(PhoneError::Refused),
                "{name}"
            );
        }
        assert!(engine.run("a", "Settings", &[], &cancel).is_err());
        assert_eq!(engine.find_app("shop").unwrap().package, "com.shop");
        assert!(engine.find_app("sho").is_err(), "two applications match");

        // A permission question comes up: nothing of it is read or pressed.
        phone.state.lock().unwrap().gone_after_press = true;
        let steps = [step(K::Press, "Save", None), step(K::Press, "Allow", None)];
        let run = engine.run("a", "Clock", &steps, &cancel).unwrap();
        assert_eq!(run.done, 1);
        assert!(run.stopped.unwrap().contains("The owner has to answer"));
        assert!(!run.text.contains("4111"));

        let run = engine
            .run("a", "Clock", &[step(K::Keys, "", Some("Home"))], &cancel)
            .unwrap();
        assert!(run.text.contains("Another application is in front"));
        assert!(!run.text.contains("4111"));
        let secret = [step(K::Set, "PIN", Some("1"))];
        let run = engine.run("a", "Clock", &secret, &cancel).unwrap();
        assert!(run.stopped.unwrap().contains("password"));
        let odd = [step(K::Keys, "", Some("Ctrl+S"))];
        assert!(engine.run("a", "Clock", &odd, &cancel).is_err());
    }

    #[test]
    fn stop_on_the_screen_ends_phone_use_for_the_run_and_only_for_it() {
        let (phone, engine) = phone();
        let cancel = CancellationToken::new();
        engine.run("a", "Clock", &[], &cancel).unwrap();
        engine.stop_by_owner();
        let press = [step(DesktopStepKind::Press, "Save", None)];
        assert_eq!(
            engine.run("a", "Clock", &press, &cancel),
            Err(PhoneError::StoppedByOwner)
        );
        assert!(!phone.state.lock().unwrap().dialog);
        assert!(engine.run("b", "Clock", &[], &cancel).is_ok());
        engine.finished("a");
        let signs = phone.state.lock().unwrap().log.len();
        engine.finished("b");
        // The sign goes with the last run that used the phone.
        assert_eq!(phone.state.lock().unwrap().log.len(), signs + 1);
        cancel.cancel();
        assert_eq!(
            engine.run("c", "Clock", &press, &cancel),
            Err(PhoneError::Cancelled)
        );
    }

    #[test]
    fn a_run_waits_for_a_starting_application_and_for_a_window_in_front() {
        let (phone, engine) = phone();
        let cancel = CancellationToken::new();
        phone.state.lock().unwrap().empty = 3;
        let look = engine.run("a", "Clock", &[], &cancel).unwrap();
        assert!(look.text.contains("08:30"), "{}", look.text);
        phone.state.lock().unwrap().between = 3;
        let press = step(DesktopStepKind::Check, "07:00", Some("on"));
        let report = engine.run("a", "Clock", &[press], &cancel).unwrap();
        assert_eq!(report.stopped, None, "{}", report.text);
        assert_eq!(phone.state.lock().unwrap().between, 0);
    }

    #[test]
    fn a_locked_phone_and_a_service_that_is_off_say_so() {
        let (phone, engine) = phone();
        let cancel = CancellationToken::new();
        phone.state.lock().unwrap().locked = true;
        assert_eq!(engine.apps(), Err(PhoneError::Locked));
        phone.state.lock().unwrap().service = false;
        assert_eq!(
            engine.run("a", "Clock", &[], &cancel),
            Err(PhoneError::ServiceOff)
        );
        assert!(PhoneError::ServiceOff.to_string().contains("Accessibility"));
    }

    #[test]
    fn packages_that_could_widen_a_run_are_refused() {
        for package in [
            "com.argentum",
            "com.android.settings",
            "com.samsung.android.settings",
            "com.google.android.packageinstaller",
            "com.android.permissioncontroller",
            "com.termux.api",
            "com.android.vending",
            "com.x8bit.bitwarden",
            "",
        ] {
            assert!(refused(package), "{package}");
        }
        for package in ["com.google.android.deskclock", "com.settingsgame.app"] {
            assert!(!refused(package), "{package}");
        }
    }
}
