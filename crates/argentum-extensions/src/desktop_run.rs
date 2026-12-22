// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Desktop runs: a whole sequence of actions in one application, in one call.
//!
//! Most of the time a computer-use agent spends goes to waiting for the model
//! between small steps, and then to reading the window one control at a time.
//! A run removes both:
//!
//! * One request to UI Automation reads the whole window, so a look takes
//!   milliseconds and can be repeated before every step.
//! * Steps name controls the way a person would (`button "Save"`). A name may
//!   belong to a control that is not there yet, so the model can send every
//!   step of a dialog at once. Each step waits for its control and no longer.
//! * The result carries what changed on screen, so no separate look is needed.
//!
//! Text that an application draws itself is read by [`crate::desktop_drawn`],
//! and is named and pressed like a control.
//!
//! The limits of [`crate::desktop`] hold: no focus stealing, no clipboard, no password fields, and no elevated, hidden or secure windows.
//! Every step reads the live window again before it acts, stays inside the
//! windows of one application, and the run stops at the first surprise.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, sync_channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argentum_domain::desktop::{validate_run, DesktopStep, DesktopStepKind};
use tokio_util::sync::CancellationToken;
use windows::core::{Interface, BOOL, BSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_RETURN, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EnumWindows, GetWindow, GetWindowRect, IsIconic, IsWindow, IsWindowVisible,
    PeekMessageW, EVENT_OBJECT_VALUECHANGE, EVENT_SYSTEM_MENUSTART, GW_OWNER, MSG, PM_REMOVE,
    WINEVENT_OUTOFCONTEXT,
};

use crate::desktop::{
    chord_events, control_type_name, current_process_elevated, is_foreground, parse_chord,
    press_key_events, process_elevation, same_session, secure_desktop_ok, send_events,
    unicode_events, window_class, window_is_cloaked, window_is_responding, window_process,
    window_text, DesktopError,
};
use crate::desktop_drawn::{self, Reader};
use crate::desktop_sign;

/// Controls read from one application, and lines sent to the model.
const MAX_NODES: usize = 2_000;
const MAX_LINES: usize = 300;
const MAX_VIEW_BYTES: usize = 24 * 1024;
const MAX_NAME: usize = 160;
const MAX_VALUE: usize = 200;
/// How long a step waits for its control, and a whole run for everything.
const STEP_WAIT: Duration = Duration::from_secs(4);
const RUN_WAIT: Duration = Duration::from_secs(30);
/// How long the result waits for the window to stop changing.
const SETTLE_WAIT: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(5);
/// No news for this long means the window is done, and a wait looks again
/// after this long even without news.
const QUIET: Duration = Duration::from_millis(30);
const LOOK_AGAIN: Duration = Duration::from_millis(120);

/// Programs a run never looks at or touches: Argentum itself, so no run can
/// press its own approval; terminals, which have their own approved tool; and
/// programs that hold passwords or security settings.
const REFUSED_PROGRAMS: [&str; 22] = [
    "cmd",
    "conhost",
    "openconsole",
    "powershell",
    "pwsh",
    "windowsterminal",
    "wt",
    "bash",
    "mintty",
    "regedit",
    "mmc",
    "taskmgr",
    "systemsettings",
    "securityhealthsystray",
    "securityhealthui",
    "credentialuibroker",
    "consent",
    "keepass",
    "keepassxc",
    "1password",
    "bitwarden",
    "dashlane",
];

/// What a run did and what the window looks like now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// Steps that were carried out.
    pub done: usize,
    pub steps: usize,
    /// Why the run stopped early.
    pub stopped: Option<String>,
    pub elapsed: Duration,
    pub text: String,
}

/// The windows a run may use, one per line. Refused programs are left out.
pub fn windows(cancel: &CancellationToken) -> Result<String, DesktopError> {
    if !secure_desktop_ok() {
        return Err(DesktopError::SecureDesktop);
    }
    let mut lines = Vec::new();
    for hwnd in top_level_windows() {
        if cancel.is_cancelled() {
            return Err(DesktopError::Cancelled);
        }
        if let Some((title, program)) = usable_window(hwnd) {
            let state = if unsafe { IsIconic(hwnd) }.as_bool() {
                ", minimized"
            } else if is_foreground(hwnd) {
                ", in front"
            } else {
                ""
            };
            lines.push(format!(
                "0x{:x} {:?} ({program}{state})",
                hwnd.0 as isize,
                clip(&title, MAX_NAME)
            ));
        }
        if lines.len() >= 64 {
            break;
        }
    }
    Ok(if lines.is_empty() {
        "No window can be used.".into()
    } else {
        lines.join("\n")
    })
}

/// Looks at one window, or carries out steps in it and says what changed.
/// `window` is a handle from [`windows`] or part of a title that only one
/// window has.
///
/// `viewer` is whoever reads the result, such as one session. A viewer gets
/// only the changes to a view it was sent before.
pub fn run(
    viewer: &str,
    window: &str,
    steps: &[DesktopStep],
    cancel: &CancellationToken,
) -> Result<RunReport, DesktopError> {
    validate_run(window, steps).map_err(DesktopError::InvalidInput)?;
    for step in steps {
        if step.kind == DesktopStepKind::Keys {
            for chord in chords(step) {
                parse_chord(chord)?;
            }
        }
    }
    let (viewer, window) = (viewer.to_owned(), window.to_owned());
    let steps = steps.to_vec();
    let cancel = cancel.clone();
    on_worker(move |engine| engine.run(viewer, &window, &steps, &cancel))
}

fn chords(step: &DesktopStep) -> impl Iterator<Item = &str> {
    step.text.as_deref().unwrap_or("").split_whitespace()
}

type Job = Box<dyn FnOnce(Option<&mut Engine>) + Send>;

/// UI Automation is set up once and kept on its own thread: setting it up for
/// every call costs more than reading a window.
fn on_worker<T: Send + 'static>(
    work: impl FnOnce(&mut Engine) -> Result<T, DesktopError> + Send + 'static,
) -> Result<T, DesktopError> {
    static WORKER: Mutex<Option<Sender<Job>>> = Mutex::new(None);
    let (reply, answer) = sync_channel(1);
    let mut job: Job = Box::new(move |engine| {
        let _ = reply.send(engine.map_or(Err(DesktopError::ComFailure), work));
    });
    {
        let mut worker = WORKER.lock().map_err(|_| DesktopError::ComFailure)?;
        for _ in 0..2 {
            let sender = match &*worker {
                Some(sender) => sender.clone(),
                None => {
                    let (sender, jobs) = channel::<Job>();
                    std::thread::Builder::new()
                        .name("desktop-run".into())
                        .spawn(move || {
                            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                            // Places are counted in the pixels of the screen.
                            unsafe {
                                SetThreadDpiAwarenessContext(
                                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                                )
                            };
                            let mut engine = Engine::new().ok();
                            for job in jobs {
                                job(engine.as_mut());
                            }
                        })
                        .map_err(|_| DesktopError::ComFailure)?;
                    *worker = Some(sender.clone());
                    sender
                }
            };
            match sender.send(job) {
                Ok(()) => {
                    return drop_then(worker, || {
                        answer.recv().unwrap_or(Err(DesktopError::ComFailure))
                    })
                }
                // The thread ended. Start another one and try once more.
                Err(returned) => {
                    job = returned.0;
                    *worker = None;
                }
            }
        }
    }
    Err(DesktopError::ComFailure)
}

fn drop_then<G, T>(guard: G, then: impl FnOnce() -> T) -> T {
    drop(guard);
    then()
}

/// Hears from Windows when the application creates, shows, hides, renames or
/// changes a control. It carries no content, only that something happened.
struct Watch {
    hook: HWINEVENTHOOK,
    marked: std::cell::Cell<u64>,
}

static CHANGES: AtomicU64 = AtomicU64::new(0);

impl Watch {
    fn start(process: u32) -> Self {
        unsafe extern "system" fn changed(
            _: HWINEVENTHOOK,
            _: u32,
            _: HWND,
            _: i32,
            _: i32,
            _: u32,
            _: u32,
        ) {
            CHANGES.fetch_add(1, Ordering::Relaxed);
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MENUSTART,
                EVENT_OBJECT_VALUECHANGE,
                None,
                Some(changed),
                process,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        Self {
            hook,
            marked: std::cell::Cell::new(CHANGES.load(Ordering::Relaxed)),
        }
    }

    /// The hook reports through this thread's message queue.
    fn pump(&self) {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
    }

    fn count(&self) -> u64 {
        CHANGES.load(Ordering::Relaxed)
    }

    /// An action follows.
    fn mark(&self) {
        self.pump();
        self.marked.set(self.count());
    }

    /// Waits until nothing has changed for a moment. True when anything
    /// changed since the last action.
    fn quiet(&self, deadline: Instant) -> bool {
        let mut last = self.count();
        let mut since = Instant::now();
        while since.elapsed() < QUIET && Instant::now() < deadline {
            std::thread::sleep(POLL);
            self.pump();
            if self.count() != last {
                last = self.count();
                since = Instant::now();
            }
        }
        last != self.marked.get()
    }

    fn wait_for_change(&self, seen: u64) {
        let start = Instant::now();
        while start.elapsed() < LOOK_AGAIN {
            self.pump();
            if self.count() != seen {
                return;
            }
            std::thread::sleep(POLL);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.hook) };
    }
}

struct Engine {
    uia: IUIAutomation,
    whole: IUIAutomationCacheRequest,
    children: IUIAutomationCacheRequest,
    one: IUIAutomationCacheRequest,
    /// The view last sent to each viewer for a window. The next run starts from
    /// it, and sends only what changed after it.
    kept: HashMap<(String, isize), Vec<Node>>,
    /// Windows too large to read in one request.
    large: HashSet<isize>,
    /// Reads drawn text. Made when it is first needed.
    reader: Option<Option<Reader>>,
}

/// The role of text that was read from a picture.
const DRAWN: &str = "drawn";

/// One control, as read in one look.
struct Node {
    element: IUIAutomationElement,
    process: u32,
    top: HWND,
    role: &'static str,
    name: String,
    id: String,
    value: Option<String>,
    toggle: Option<bool>,
    expanded: Option<bool>,
    selected: bool,
    enabled: bool,
    focused: bool,
    offscreen: bool,
    password: bool,
    can: Can,
    depth: usize,
    /// Where it is on the screen.
    place: RECT,
    /// For drawn text, the middle of it counted from the window's corner.
    at: Option<(i32, i32)>,
    /// Its number among controls with the same role and name, when there are
    /// more than one.
    number: usize,
}

#[derive(Default, Clone, Copy)]
struct Can {
    invoke: bool,
    toggle: bool,
    select: bool,
    expand: bool,
    set: bool,
    scroll: bool,
    scroll_to: bool,
}

const PROPERTIES: [UIA_PROPERTY_ID; 23] = [
    UIA_BoundingRectanglePropertyId,
    UIA_NamePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_ControlTypePropertyId,
    UIA_IsPasswordPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_ProcessIdPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsScrollItemPatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_RangeValueValuePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
];

enum Found {
    One(usize),
    None,
    Many(Vec<String>),
}

impl Engine {
    fn new() -> windows::core::Result<Self> {
        let uia: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.or_else(
                |_| unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) },
            )?;
        if let Ok(uia) = uia.cast::<IUIAutomation2>() {
            unsafe {
                let _ = uia.SetConnectionTimeout(1_000);
                let _ = uia.SetTransactionTimeout(1_500);
                // Actions must not pull the application to the front.
                let _ = uia.SetAutoSetFocus(false);
            }
        }
        let request = |scope: TreeScope| -> windows::core::Result<IUIAutomationCacheRequest> {
            unsafe {
                let request = uia.CreateCacheRequest()?;
                for property in PROPERTIES {
                    request.AddProperty(property)?;
                }
                request.SetTreeScope(scope)?;
                request.SetTreeFilter(&uia.ControlViewCondition()?)?;
                Ok(request)
            }
        };
        Ok(Self {
            whole: request(TreeScope_Subtree)?,
            children: request(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?,
            one: request(TreeScope_Element)?,
            uia,
            kept: HashMap::new(),
            large: HashSet::new(),
            reader: None,
        })
    }

    fn run(
        &mut self,
        viewer: String,
        window: &str,
        steps: &[DesktopStep],
        cancel: &CancellationToken,
    ) -> Result<RunReport, DesktopError> {
        let clock = Instant::now();
        let root = find_window(window)?;
        let process = check_window(root)?;
        desktop_sign::using(&viewer, root);
        let watch = Watch::start(process);
        let key = (viewer, root.0 as isize);
        // The view the last run ended with is where this one starts. Each step
        // checks its control again before it acts, and looks at the whole
        // window when the control is not as it was.
        let kept = self.kept.remove(&key).filter(|nodes| {
            !steps.is_empty() && nodes.first().is_some_and(|node| node.process == process)
        });
        let before = kept.as_deref().map(lines);
        let mut nodes = match kept {
            Some(nodes) => nodes,
            None => {
                let mut nodes = self.look(root, process, cancel)?;
                // Chromium builds its controls only after the first question.
                let chromium =
                    window_class(root).is_ok_and(|class| class.starts_with("Chrome_WidgetWin"));
                let deadline = Instant::now() + Duration::from_secs(1);
                while chromium && nodes.len() < 40 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(60));
                    nodes = self.look(root, process, cancel)?;
                }
                nodes
            }
        };
        let mut done = 0;
        let mut stopped = None;
        for step in steps {
            if clock.elapsed() > RUN_WAIT {
                stopped = Some("the run took longer than 30 seconds".to_owned());
                break;
            }
            match self.step(root, process, step, &mut nodes, &watch, cancel) {
                Ok(()) => done += 1,
                Err(Stop::Failed(DesktopError::Cancelled)) => return Err(DesktopError::Cancelled),
                Err(stop) => {
                    stopped = Some(format!("{}: {}", step.describe(), stop.text()));
                    break;
                }
            }
        }
        let after = if steps.is_empty() {
            Some(nodes)
        } else if unsafe { IsWindow(Some(root)) }.as_bool() {
            self.settled(root, process, &watch, cancel)
        } else {
            None
        };
        let view = match after {
            None => "The window closed.".to_owned(),
            Some(after) => {
                let now = lines(&after);
                let view = before
                    .and_then(|before| changes(&before, &now))
                    .unwrap_or_else(|| whole_view(&now));
                if self.kept.len() >= 8 {
                    self.kept.clear();
                }
                self.kept.insert(key, after);
                view
            }
        };
        let elapsed = clock.elapsed();
        let head = match (&stopped, steps.is_empty()) {
            (_, true) => String::new(),
            (None, _) => format!("All {done} steps done in {} ms.\n", elapsed.as_millis()),
            (Some(reason), _) => {
                format!("Stopped after {done} of {} steps. {reason}\n", steps.len())
            }
        };
        Ok(RunReport {
            done,
            steps: steps.len(),
            stopped,
            elapsed,
            text: head + &view,
        })
    }

    /// Reads the window and the dialogs and menus it opened.
    fn look(
        &mut self,
        root: HWND,
        process: u32,
        cancel: &CancellationToken,
    ) -> Result<Vec<Node>, DesktopError> {
        CONTENT.with_borrow_mut(HashMap::clear);
        let mut nodes = Vec::new();
        for hwnd in family(root, process) {
            if cancel.is_cancelled() {
                return Err(DesktopError::Cancelled);
            }
            let start = nodes.len();
            self.read(hwnd, process, &mut nodes)?;
            self.read_drawn(hwnd, start, &mut nodes);
        }
        number(&mut nodes);
        Ok(nodes)
    }

    fn read(
        &mut self,
        hwnd: HWND,
        process: u32,
        nodes: &mut Vec<Node>,
    ) -> Result<(), DesktopError> {
        let key = hwnd.0 as isize;
        let start = nodes.len();
        if !self.large.contains(&key) {
            let clock = Instant::now();
            if let Ok(root) = unsafe { self.uia.ElementFromHandleBuildCache(hwnd, &self.whole) } {
                walk(&root, hwnd, process, 0, nodes, &mut |element| {
                    unsafe { element.GetCachedChildren() }.ok()
                });
                if clock.elapsed() < Duration::from_millis(400) {
                    return Ok(());
                }
                // Next time, read only as much of it as is shown.
                self.large.insert(key);
                return Ok(());
            }
            self.large.insert(key);
            nodes.truncate(start);
        }
        // One request for each branch. It stops at the limit on controls.
        let root = unsafe { self.uia.ElementFromHandleBuildCache(hwnd, &self.children) }
            .map_err(|_| DesktopError::ElementUnavailable)?;
        let children = &self.children;
        let deadline = Instant::now() + Duration::from_secs(3);
        walk(&root, hwnd, process, 0, nodes, &mut |element| {
            if Instant::now() > deadline {
                return None;
            }
            let element = unsafe { element.BuildUpdatedCache(children) }.ok()?;
            unsafe { element.GetCachedChildren() }.ok()
        });
        Ok(())
    }

    /// Adds the text of a window that is mostly one blank area to Windows. Such
    /// a window draws its contents itself.
    fn read_drawn(&mut self, hwnd: HWND, start: usize, nodes: &mut Vec<Node>) {
        // A window that asks for a password is never captured.
        if nodes[start..].iter().any(|node| node.password) || !mostly_drawn(&nodes[start..]) {
            return;
        }
        let Some(reader) = self.reader.get_or_insert_with(Reader::new) else {
            return;
        };
        let Some((element, process)) = nodes
            .get(start)
            .map(|root| (root.element.clone(), root.process))
        else {
            return;
        };
        for drawn in reader.read(hwnd).unwrap_or_default() {
            let name = one_line(&drawn.text, MAX_NAME);
            let known = plain(&name);
            if known.is_empty()
                || nodes[start..]
                    .iter()
                    .any(|node| node.at.is_none() && plain(&node.name).contains(&known))
            {
                continue;
            }
            nodes.push(Node {
                element: element.clone(),
                process,
                top: hwnd,
                role: DRAWN,
                name,
                id: String::new(),
                value: None,
                toggle: None,
                expanded: None,
                selected: false,
                enabled: true,
                focused: false,
                offscreen: false,
                password: false,
                can: Can::default(),
                depth: 1,
                place: RECT::default(),
                at: Some(drawn.at),
                number: 0,
            });
        }
    }

    /// The view once it has stopped changing. Windows says when controls
    /// change, so most of the time one look is enough. An application that
    /// says nothing is looked at twice.
    fn settled(
        &mut self,
        root: HWND,
        process: u32,
        watch: &Watch,
        cancel: &CancellationToken,
    ) -> Option<Vec<Node>> {
        let deadline = Instant::now() + SETTLE_WAIT;
        let mut last: Option<Vec<Node>> = None;
        loop {
            let told = watch.quiet(deadline);
            let seen = watch.count();
            let Ok(now) = self.look(root, process, cancel) else {
                return unsafe { IsWindow(Some(root)) }
                    .as_bool()
                    .then_some(last)
                    .flatten();
            };
            watch.pump();
            let still = watch.count() == seen;
            if (told && still)
                || last
                    .as_deref()
                    .is_some_and(|last| lines(last) == lines(&now))
                || Instant::now() > deadline
            {
                return Some(now);
            }
            last = Some(now);
        }
    }

    fn step(
        &mut self,
        root: HWND,
        process: u32,
        step: &DesktopStep,
        nodes: &mut Vec<Node>,
        watch: &Watch,
        cancel: &CancellationToken,
    ) -> Result<(), Stop> {
        let deadline = Instant::now() + STEP_WAIT;
        let Some(target) = step
            .on
            .as_deref()
            .map(str::trim)
            .filter(|on| !on.is_empty())
        else {
            check_live(root, process)?;
            watch.mark();
            return keyboard(&self.uia, root, step, cancel);
        };
        if step.kind == DesktopStepKind::Click {
            if let Some(at) = argentum_domain::desktop::click_point(target) {
                check_live(root, process)?;
                desktop_sign::touching(root, root, around(root, at));
                return click(root, at, watch);
            }
        }
        let target = Target::parse(target);
        let mut looked = false;
        loop {
            if cancel.is_cancelled() {
                return Err(DesktopError::Cancelled.into());
            }
            check_live(root, process)?;
            let seen = watch.count();
            if looked {
                *nodes = self.look(root, process, cancel)?;
            }
            let reason = match target.find(nodes, step.kind) {
                Found::One(index) => {
                    let node = &nodes[index];
                    if !looked && !self.same(node) {
                        looked = true;
                        continue;
                    }
                    let shown = || {
                        let place = node.at.map_or(node.place, |at| around(node.top, at));
                        desktop_sign::touching(root, node.top, place);
                    };
                    match ready(node) {
                        Ok(()) if step.kind == DesktopStepKind::Wait => {
                            return Ok(());
                        }
                        Ok(()) if node.at.is_some() || step.kind == DesktopStepKind::Click => {
                            shown();
                            return self.click_node(node, step, watch);
                        }
                        Ok(()) => {
                            shown();
                            watch.mark();
                            return self.act(node, step, cancel);
                        }
                        // Not something waiting can change.
                        Err(DesktopError::ElementPassword) => {
                            return Err(DesktopError::ElementPassword.into())
                        }
                        Err(error) => error.to_string(),
                    }
                }
                Found::Many(names) => format!(
                    "more than one control matches. Name one of: {}",
                    names.join(", ")
                ),
                Found::None => "there is no such control".to_owned(),
            };
            if !looked {
                looked = true;
                continue;
            }
            if Instant::now() > deadline {
                return Err(Stop::Reason(reason));
            }
            watch.wait_for_change(seen);
        }
    }

    /// Whether a control from an earlier look is still the same live control in
    /// the same state. Only this one is read.
    fn same(&self, old: &Node) -> bool {
        if old.at.is_some() {
            // Drawn text can only be checked by reading the picture again.
            return false;
        }
        unsafe { old.element.BuildUpdatedCache(&self.one) }
            .ok()
            .and_then(|element| node(&element, old.top, old.process, old.depth))
            .is_some_and(|now| {
                (
                    now.role,
                    &now.name,
                    &now.id,
                    now.enabled,
                    now.offscreen,
                    now.password,
                    now.expanded,
                ) == (
                    old.role,
                    &old.name,
                    &old.id,
                    old.enabled,
                    old.offscreen,
                    old.password,
                    old.expanded,
                )
            })
            && unsafe { IsWindowVisible(old.top) }.as_bool()
            && window_process(old.top) == old.process
    }

    fn click_node(&self, node: &Node, step: &DesktopStep, watch: &Watch) -> Result<(), Stop> {
        if !matches!(step.kind, DesktopStepKind::Click | DesktopStepKind::Press) {
            return Err(Stop::Reason(
                "this is drawn text. It can only be pressed or clicked".into(),
            ));
        }
        if let Some(at) = node.at {
            return click(node.top, at, watch);
        }
        if node.offscreen {
            sent(unsafe {
                pattern::<IUIAutomationScrollItemPattern>(&node.element, UIA_ScrollItemPatternId)?
                    .ScrollIntoView()
            })?;
        }
        let place = unsafe { node.element.CurrentBoundingRectangle() }
            .map_err(|_| DesktopError::ElementChanged)?;
        if place.right <= place.left || place.bottom <= place.top {
            return Err(DesktopError::ElementOffscreen.into());
        }
        let mut frame = RECT::default();
        unsafe { GetWindowRect(node.top, &mut frame) }
            .map_err(|_| DesktopError::TargetUnavailable)?;
        click(
            node.top,
            (
                (place.left + place.right) / 2 - frame.left,
                (place.top + place.bottom) / 2 - frame.top,
            ),
            watch,
        )
    }

    fn act(&self, node: &Node, step: &DesktopStep, cancel: &CancellationToken) -> Result<(), Stop> {
        use DesktopStepKind as K;
        let element = &node.element;
        if node.offscreen {
            let scroll =
                pattern::<IUIAutomationScrollItemPattern>(element, UIA_ScrollItemPatternId)?;
            sent(unsafe { scroll.ScrollIntoView() })?;
        }
        let text = step.text.as_deref().unwrap_or("");
        match step.kind {
            K::Press if node.can.invoke => sent(unsafe {
                pattern::<IUIAutomationInvokePattern>(element, UIA_InvokePatternId)?.Invoke()
            }),
            K::Press if node.can.select => sent(unsafe {
                pattern::<IUIAutomationSelectionItemPattern>(element, UIA_SelectionItemPatternId)?
                    .Select()
            }),
            K::Press if node.can.toggle => sent(unsafe {
                pattern::<IUIAutomationTogglePattern>(element, UIA_TogglePatternId)?.Toggle()
            }),
            K::Press if node.can.expand => expand(node, node.expanded != Some(true)),
            // Some old controls only have a default action. Asking every
            // control for one is slow, so only this one is asked.
            K::Press => {
                let old = pattern::<IUIAutomationLegacyIAccessiblePattern>(
                    element,
                    UIA_LegacyIAccessiblePatternId,
                )
                .map_err(|_| DesktopError::PatternUnsupported)?;
                if unsafe { old.CurrentDefaultAction() }.map_or(true, |action| action.is_empty()) {
                    return Err(DesktopError::PatternUnsupported.into());
                }
                sent(unsafe { old.DoDefaultAction() })
            }
            K::Set if node.can.set => sent(unsafe {
                pattern::<IUIAutomationValuePattern>(element, UIA_ValuePatternId)?
                    .SetValue(&BSTR::from(text))
            }),
            K::Check if node.can.toggle => {
                let toggle = pattern::<IUIAutomationTogglePattern>(element, UIA_TogglePatternId)?;
                // A check box can have a third state on the way.
                for _ in 0..2 {
                    let on = unsafe { toggle.CurrentToggleState() }
                        .map_err(|_| DesktopError::ElementChanged)?
                        == ToggleState_On;
                    if on == (text == "on") {
                        break;
                    }
                    sent(unsafe { toggle.Toggle() })?;
                }
                Ok(())
            }
            K::Expand | K::Collapse if node.can.expand => expand(node, step.kind == K::Expand),
            K::Scroll if node.can.scroll => {
                let scroll = pattern::<IUIAutomationScrollPattern>(element, UIA_ScrollPatternId)?;
                let none = ScrollAmount_NoAmount;
                let (across, down) = match text {
                    "up" => (none, ScrollAmount_LargeDecrement),
                    "down" => (none, ScrollAmount_LargeIncrement),
                    "left" => (ScrollAmount_LargeDecrement, none),
                    _ => (ScrollAmount_LargeIncrement, none),
                };
                sent(unsafe { scroll.Scroll(across, down) })
            }
            K::Keys | K::Type => {
                if !is_foreground(node.top) {
                    return Err(DesktopError::TargetNotForeground.into());
                }
                if !node.focused {
                    unsafe { element.SetFocus() }.map_err(|_| DesktopError::ElementNotFocused)?;
                }
                let focused = unsafe { element.CurrentHasKeyboardFocus() }
                    .is_ok_and(|focused| focused.as_bool());
                if !focused {
                    return Err(DesktopError::ElementNotFocused.into());
                }
                keyboard(&self.uia, node.top, step, cancel)
            }
            _ => Err(DesktopError::PatternUnsupported.into()),
        }
    }
}

/// A window whose largest part has nothing inside it, as Windows sees it.
fn mostly_drawn(nodes: &[Node]) -> bool {
    let area = |place: &RECT| {
        i64::from((place.right - place.left).max(0)) * i64::from((place.bottom - place.top).max(0))
    };
    let Some(whole) = nodes.first().map(|root| area(&root.place)) else {
        return false;
    };
    whole > 0
        && nodes.iter().enumerate().any(|(index, node)| {
            let empty = nodes
                .get(index + 1)
                .is_none_or(|next| next.depth <= node.depth)
                || (index == 0 && only_a_frame(nodes));
            empty
                && !node.offscreen
                && !node.password
                && !node.acts()
                && node.value.as_deref().unwrap_or("").is_empty()
                && matches!(
                    node.role,
                    "window" | "pane" | "group" | "custom" | "image" | "document" | "control"
                )
                && area(&node.place) * 5 > whole * 2
        })
}

/// Whether nothing is inside the window but its title bar.
fn only_a_frame(nodes: &[Node]) -> bool {
    let mut bar = None;
    nodes[1..].iter().all(|node| {
        if bar.is_some_and(|depth| node.depth > depth) {
            return true;
        }
        bar = (node.role == "titlebar").then_some(node.depth);
        bar.is_some() || !node.shown()
    })
}

/// A small square around a point counted from the window's corner.
fn around(top: HWND, at: (i32, i32)) -> RECT {
    const HALF: i32 = 12;
    let mut frame = RECT::default();
    if unsafe { GetWindowRect(top, &mut frame) }.is_err() {
        return RECT::default();
    }
    RECT {
        left: frame.left + at.0 - HALF,
        top: frame.top + at.1 - HALF,
        right: frame.left + at.0 + HALF,
        bottom: frame.top + at.1 + HALF,
    }
}

fn click(top: HWND, at: (i32, i32), watch: &Watch) -> Result<(), Stop> {
    if !secure_desktop_ok() {
        return Err(DesktopError::SecureDesktop.into());
    }
    // A window behind an open dialog takes no input.
    if !unsafe { IsWindowEnabled(top) }.as_bool() {
        return Err(DesktopError::ElementDisabled.into());
    }
    watch.mark();
    let process = window_process(top);
    desktop_drawn::click(top, at, |taker| {
        let owner = window_process(taker);
        owner == process || content_allowed(owner)
    })
    .map_err(Stop::from)
}

enum Stop {
    Failed(DesktopError),
    Reason(String),
}

impl From<DesktopError> for Stop {
    fn from(error: DesktopError) -> Self {
        Self::Failed(error)
    }
}

impl Stop {
    fn text(&self) -> String {
        match self {
            Self::Failed(error) => error.to_string(),
            Self::Reason(reason) => reason.clone(),
        }
    }
}

fn pattern<T: Interface>(
    element: &IUIAutomationElement,
    id: UIA_PATTERN_ID,
) -> windows::core::Result<T> {
    unsafe { element.GetCurrentPatternAs::<T>(id) }
}

/// A press that opens a dialog may not return until the dialog closes. The
/// action was sent then, and the next look shows what it did.
fn sent(result: windows::core::Result<()>) -> Result<(), Stop> {
    const UIA_E_TIMEOUT: i32 = 0x8013_1505_u32 as i32;
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.code().0 == UIA_E_TIMEOUT => Ok(()),
        Err(_) => Err(DesktopError::InputRejected.into()),
    }
}

impl From<windows::core::Error> for Stop {
    fn from(_: windows::core::Error) -> Self {
        Self::Failed(DesktopError::ElementChanged)
    }
}

fn expand(node: &Node, open: bool) -> Result<(), Stop> {
    if node.expanded == Some(open) {
        return Ok(());
    }
    let pattern =
        pattern::<IUIAutomationExpandCollapsePattern>(&node.element, UIA_ExpandCollapsePatternId)?;
    sent(unsafe {
        if open {
            pattern.Expand()
        } else {
            pattern.Collapse()
        }
    })
}

/// Sends keys to a window that is already in front, and stops when it is not.
fn keyboard(
    uia: &IUIAutomation,
    top: HWND,
    step: &DesktopStep,
    cancel: &CancellationToken,
) -> Result<(), Stop> {
    let check = || -> Result<(), Stop> {
        if cancel.is_cancelled() {
            return Err(DesktopError::Cancelled.into());
        }
        if !secure_desktop_ok() {
            return Err(DesktopError::SecureDesktop.into());
        }
        if !is_foreground(top) {
            return Err(DesktopError::TargetNotForeground.into());
        }
        // Keys go to whatever has the focus, and Tab can move it.
        let password = unsafe { uia.GetFocusedElement() }
            .and_then(|element| unsafe { element.CurrentIsPassword() })
            .map_or(true, |password| password.as_bool());
        if password {
            return Err(DesktopError::ElementPassword.into());
        }
        Ok(())
    };
    if step.kind == DesktopStepKind::Keys {
        for chord in chords(step) {
            check()?;
            send_events(&chord_events(&parse_chord(chord)?))?;
        }
        return Ok(());
    }
    let units = step
        .text
        .as_deref()
        .unwrap_or("")
        .encode_utf16()
        .collect::<Vec<_>>();
    // Short bursts are as fast as one, and stop when the window changes.
    for burst in units.chunks(16) {
        check()?;
        let events = burst
            .iter()
            .flat_map(|unit| match *unit {
                10 => press_key_events(VK_RETURN),
                9 => press_key_events(VK_TAB),
                unit => unicode_events(unit),
            })
            .collect::<Vec<_>>();
        send_events(&events)?;
    }
    Ok(())
}

fn ready(node: &Node) -> Result<(), DesktopError> {
    if node.password {
        return Err(DesktopError::ElementPassword);
    }
    // A window behind an open dialog takes no input.
    if !node.enabled || !unsafe { IsWindowEnabled(node.top) }.as_bool() {
        return Err(DesktopError::ElementDisabled);
    }
    if node.offscreen && !node.can.scroll_to {
        return Err(DesktopError::ElementOffscreen);
    }
    Ok(())
}

/// Visits cached controls, parents before children.
fn walk(
    element: &IUIAutomationElement,
    top: HWND,
    process: u32,
    depth: usize,
    nodes: &mut Vec<Node>,
    children: &mut dyn FnMut(&IUIAutomationElement) -> Option<IUIAutomationElementArray>,
) {
    if nodes.len() >= MAX_NODES || depth > 40 {
        return;
    }
    let Some(node) = node(element, top, process, depth) else {
        return;
    };
    let password = node.password;
    nodes.push(node);
    if password {
        return;
    }
    let Some(list) = children(element) else {
        return;
    };
    for index in 0..unsafe { list.Length() }.unwrap_or(0) {
        if let Ok(child) = unsafe { list.GetElement(index) } {
            walk(&child, top, process, depth + 1, nodes, children);
        }
    }
}

fn node(element: &IUIAutomationElement, top: HWND, process: u32, depth: usize) -> Option<Node> {
    let flag = |id, missing| {
        unsafe { element.GetCachedPropertyValue(id) }
            .ok()
            .and_then(|value| bool::try_from(&value).ok())
            .unwrap_or(missing)
    };
    let number = |id| {
        unsafe { element.GetCachedPropertyValue(id) }
            .ok()
            .and_then(|value| i32::try_from(&value).ok())
    };
    let string = |id| {
        unsafe { element.GetCachedPropertyValue(id) }
            .ok()
            .and_then(|value| BSTR::try_from(&value).ok())
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    // Store apps and web views draw in a process of their own. That process has
    // to pass the same checks as the window's.
    let drawn_by = u32::try_from(unsafe { element.CachedProcessId() }.ok()?).ok()?;
    if drawn_by != process && !content_allowed(drawn_by) {
        return None;
    }
    let password = flag(UIA_IsPasswordPropertyId, true);
    let can_value = flag(UIA_IsValuePatternAvailablePropertyId, false);
    let can = Can {
        invoke: flag(UIA_IsInvokePatternAvailablePropertyId, false),
        toggle: flag(UIA_IsTogglePatternAvailablePropertyId, false),
        select: flag(UIA_IsSelectionItemPatternAvailablePropertyId, false),
        expand: flag(UIA_IsExpandCollapsePatternAvailablePropertyId, false),
        set: can_value && !flag(UIA_ValueIsReadOnlyPropertyId, true),
        scroll: flag(UIA_IsScrollPatternAvailablePropertyId, false),
        scroll_to: flag(UIA_IsScrollItemPatternAvailablePropertyId, false),
    };
    let value = if password {
        None
    } else if can_value {
        Some(string(UIA_ValueValuePropertyId))
    } else if flag(UIA_IsRangeValuePatternAvailablePropertyId, false) {
        unsafe { element.GetCachedPropertyValue(UIA_RangeValueValuePropertyId) }
            .ok()
            .and_then(|value| f64::try_from(&value).ok())
            .map(|value| format!("{value}"))
    } else {
        None
    };
    Some(Node {
        process,
        top,
        role: role(number(UIA_ControlTypePropertyId).unwrap_or(0)),
        name: one_line(&string(UIA_NamePropertyId), MAX_NAME),
        id: one_line(&string(UIA_AutomationIdPropertyId), 64),
        value: value.map(|value| one_line(&value, MAX_VALUE)),
        toggle: can
            .toggle
            .then(|| number(UIA_ToggleToggleStatePropertyId) == Some(ToggleState_On.0)),
        expanded: can
            .expand
            .then(|| number(UIA_ExpandCollapseExpandCollapseStatePropertyId))
            .flatten()
            .filter(|state| *state != ExpandCollapseState_LeafNode.0)
            .map(|state| state != ExpandCollapseState_Collapsed.0),
        selected: can.select && flag(UIA_SelectionItemIsSelectedPropertyId, false),
        enabled: flag(UIA_IsEnabledPropertyId, false),
        focused: flag(UIA_HasKeyboardFocusPropertyId, false),
        offscreen: flag(UIA_IsOffscreenPropertyId, true),
        password,
        can,
        depth,
        place: unsafe { element.CachedBoundingRectangle() }.unwrap_or_default(),
        at: None,
        number: 0,
        element: element.clone(),
    })
}

fn role(control_type: i32) -> &'static str {
    match control_type {
        50002 => "checkbox",
        50003 => "combobox",
        50005 => "link",
        50007 => "item",
        50009 => "menu",
        50010 => "menubar",
        50011 => "menuitem",
        50012 => "progress",
        50013 => "radio",
        50014 => "scrollbar",
        50019 => "tab",
        50018 => "tabs",
        50024 => "treeitem",
        50028 => "grid",
        50029 => "row",
        50031 => "splitbutton",
        50034 => "header",
        50035 => "column",
        50037 => "titlebar",
        other => match control_type_name(other) {
            "ControlType.Button" => "button",
            "ControlType.Calendar" => "calendar",
            "ControlType.Edit" => "edit",
            "ControlType.Image" => "image",
            "ControlType.List" => "list",
            "ControlType.Slider" => "slider",
            "ControlType.Spinner" => "spinner",
            "ControlType.StatusBar" => "statusbar",
            "ControlType.Text" => "text",
            "ControlType.ToolBar" => "toolbar",
            "ControlType.Tree" => "tree",
            "ControlType.Group" => "group",
            "ControlType.Thumb" => "thumb",
            "ControlType.Document" => "document",
            "ControlType.Window" => "window",
            "ControlType.Pane" => "pane",
            "ControlType.Table" => "table",
            "ControlType.Separator" => "separator",
            _ => "control",
        },
    }
}

const ROLES: [&str; 41] = [
    DRAWN,
    "button",
    "calendar",
    "checkbox",
    "combobox",
    "edit",
    "link",
    "image",
    "item",
    "list",
    "menu",
    "menubar",
    "menuitem",
    "progress",
    "radio",
    "scrollbar",
    "slider",
    "spinner",
    "statusbar",
    "tabs",
    "tab",
    "text",
    "toolbar",
    "tree",
    "treeitem",
    "group",
    "thumb",
    "grid",
    "row",
    "document",
    "splitbutton",
    "window",
    "pane",
    "header",
    "column",
    "table",
    "titlebar",
    "separator",
    "control",
    "tooltip",
    "custom",
];

/// Two controls with the same role and name are told apart by their order.
fn number(nodes: &mut [Node]) {
    let mut seen: HashMap<(&'static str, String), Vec<usize>> = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let name = if node.name.is_empty() {
            format!("id:{}", node.id)
        } else {
            plain(&node.name)
        };
        seen.entry((node.role, name)).or_default().push(index);
    }
    for same in seen.into_values().filter(|same| same.len() > 1) {
        for (position, index) in same.into_iter().enumerate() {
            nodes[index].number = position + 1;
        }
    }
}

impl Node {
    /// How the model names this control.
    fn label(&self) -> String {
        let mut label = self.role.to_owned();
        if !self.name.is_empty() {
            label.push_str(&format!(" \"{}\"", self.name));
        } else if !self.id.is_empty() {
            label.push_str(&format!(" id:{}", self.id));
        }
        if self.number > 0 {
            label.push_str(&format!(" #{}", self.number));
        }
        label
    }

    fn acts(&self) -> bool {
        let can = self.can;
        self.at.is_some() || can.invoke || can.toggle || can.select || can.expand || can.set
    }

    /// Frames and decoration tell the model nothing.
    fn shown(&self) -> bool {
        if self.depth == 0 {
            return true;
        }
        if self.offscreen || matches!(self.role, "scrollbar" | "thumb" | "titlebar" | "separator") {
            return false;
        }
        self.password
            || self.acts()
            || self.value.as_deref().is_some_and(|value| !value.is_empty())
            || (!self.name.is_empty() && !matches!(self.role, "pane" | "group" | "image"))
    }

    fn line(&self) -> String {
        use std::fmt::Write as _;
        let mut line = self.label();
        if let Some((x, y)) = self.at {
            let _ = write!(line, " at {x},{y}");
            return line;
        }
        if self.password {
            line.push_str(" password, not usable");
            return line;
        }
        if let Some(value) = self.value.as_deref().filter(|value| *value != self.name) {
            let _ = write!(line, " = \"{value}\"");
        }
        match self.toggle {
            Some(true) => line.push_str(" on"),
            Some(false) => line.push_str(" off"),
            None => {}
        }
        match self.expanded {
            Some(true) => line.push_str(" open"),
            Some(false) => line.push_str(" closed"),
            None => {}
        }
        if self.selected {
            line.push_str(" selected");
        }
        if !self.enabled {
            line.push_str(" disabled");
        }
        if self.focused {
            line.push_str(" focused");
        }
        line
    }
}

fn lines(nodes: &[Node]) -> Vec<String> {
    let mut lines = nodes
        .iter()
        .filter(|node| node.shown())
        .map(Node::line)
        .collect::<Vec<_>>();
    let hidden = nodes
        .iter()
        .filter(|node| node.offscreen && node.acts())
        .count();
    if hidden > 0 {
        lines.push(format!("({hidden} more controls are scrolled out of view)"));
    }
    lines
}

fn whole_view(lines: &[String]) -> String {
    let mut text = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index >= MAX_LINES || text.len() + line.len() > MAX_VIEW_BYTES {
            text.push_str(&format!("({} more lines left out)\n", lines.len() - index));
            break;
        }
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// Lines that went and lines that came, or `None` when most of it changed and
/// the whole view is shorter.
fn changes(before: &[String], after: &[String]) -> Option<String> {
    let count = |lines: &[String]| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for line in lines {
            *counts.entry(line.clone()).or_default() += 1;
        }
        counts
    };
    let left_out = |from: &[String], mut other: HashMap<String, usize>| {
        from.iter()
            .filter(|line| match other.get_mut(*line) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    let gone = left_out(before, count(after));
    let new = left_out(after, count(before));
    if gone.is_empty() && new.is_empty() {
        return Some("Nothing visible changed.\n".into());
    }
    if gone.len() + new.len() > after.len() {
        return None;
    }
    let mut text = String::from("Changed:\n");
    for line in &gone {
        text.push_str(&format!("- {line}\n"));
    }
    for line in &new {
        text.push_str(&format!("+ {line}\n"));
    }
    (text.len() <= MAX_VIEW_BYTES).then_some(text)
}

/// A control as a step names it: a role, a name or `id:`, and a number, each
/// optional.
struct Target {
    role: Option<String>,
    name: String,
    id: Option<String>,
    number: usize,
}

impl Target {
    fn parse(text: &str) -> Self {
        let mut rest = text.trim();
        let mut number = 0;
        if let Some((head, tail)) = rest.rsplit_once('#') {
            if let Ok(value) = tail.trim().parse::<usize>() {
                if head.is_empty() || head.ends_with(char::is_whitespace) {
                    number = value;
                    rest = head.trim_end();
                }
            }
        }
        let first = rest.split_whitespace().next().unwrap_or("");
        let word = first.to_ascii_lowercase();
        let after = rest[first.len()..].trim_start();
        // "Menu" alone is a name. A role is followed by a name, or numbered.
        let mut role = None;
        if ROLES.contains(&word.as_str())
            && (after.starts_with('"')
                || after.starts_with("id:")
                || (after.is_empty() && number > 0))
        {
            role = Some(word);
            rest = after;
        }
        if let Some(id) = rest.strip_prefix("id:") {
            return Self {
                role,
                name: String::new(),
                id: Some(id.trim().to_owned()),
                number,
            };
        }
        let name = rest
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
            .unwrap_or(rest);
        Self {
            role,
            name: plain(name),
            id: None,
            number,
        }
    }

    fn find(&self, nodes: &[Node], kind: DesktopStepKind) -> Found {
        let role = |node: &Node| self.role.as_deref().is_none_or(|role| role == node.role);
        let mut matches = nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| role(node))
            .filter(|(_, node)| match &self.id {
                Some(id) => node.id == *id,
                None => plain(&node.name) == self.name,
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if self.number > 0 {
            return matches
                .iter()
                .copied()
                .find(|index| nodes[*index].number == self.number)
                .map_or(Found::None, Found::One);
        }
        if matches.is_empty() && self.id.is_none() && self.name.chars().count() >= 3 {
            // A part of a name is enough when only one control has it.
            matches = nodes
                .iter()
                .enumerate()
                .filter(|(_, node)| role(node) && plain(&node.name).contains(&self.name))
                .map(|(index, _)| index)
                .collect();
        }
        // A label and its button often share a name. Take the one that can do
        // what the step asks.
        let able = |node: &Node| match kind {
            DesktopStepKind::Press => node.acts(),
            DesktopStepKind::Set => node.can.set || node.password,
            DesktopStepKind::Check => node.can.toggle,
            DesktopStepKind::Expand | DesktopStepKind::Collapse => node.can.expand,
            DesktopStepKind::Scroll => node.can.scroll,
            _ => true,
        };
        let mut narrow = |keep: &dyn Fn(&Node) -> bool| {
            if matches.len() > 1 {
                let kept = matches
                    .iter()
                    .copied()
                    .filter(|index| keep(&nodes[*index]))
                    .collect::<Vec<_>>();
                if !kept.is_empty() {
                    matches = kept;
                }
            }
        };
        narrow(&able);
        narrow(&|node| ready(node).is_ok());
        narrow(&|node| node.acts());
        match matches.as_slice() {
            [] => Found::None,
            [one] => Found::One(*one),
            // Waiting for a name is over when any control has it.
            [first, ..] if kind == DesktopStepKind::Wait => Found::One(*first),
            many => Found::Many(many.iter().take(6).map(|i| nodes[*i].label()).collect()),
        }
    }
}

/// Names without the marks that differ between what is shown and what a
/// person writes: access keys, trailing dots and colons, case.
fn plain(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('&', "")
        .trim_end_matches(['.', '\u{2026}', ':'])
        .to_lowercase()
}

fn one_line(text: &str, limit: usize) -> String {
    let text = text
        .chars()
        .take(limit * 4)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    clip(
        &text.split_whitespace().collect::<Vec<_>>().join(" "),
        limit,
    )
}

fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars().take(limit).chain("...".chars()).collect()
}

fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn add(hwnd: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        list.push(hwnd);
        BOOL(i32::from(list.len() < 4_096))
    }
    let mut list: Vec<HWND> = Vec::new();
    let _ = unsafe {
        EnumWindows(
            Some(add),
            LPARAM(&mut list as *mut _ as *mut c_void as isize),
        )
    };
    list
}

/// The window, and the dialogs and menus of the same process that belong to
/// it, newest first after the window itself.
fn family(root: HWND, process: u32) -> Vec<HWND> {
    let mut family = vec![root];
    let owned = |hwnd: HWND| {
        let mut current = hwnd;
        for _ in 0..8 {
            match unsafe { GetWindow(current, GW_OWNER) } {
                Ok(owner) if owner == root => return true,
                Ok(owner) if !owner.is_invalid() => current = owner,
                _ => return false,
            }
        }
        false
    };
    for hwnd in top_level_windows() {
        if hwnd != root
            && window_process(hwnd) == process
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
            && (owned(hwnd) || window_class(hwnd).is_ok_and(|class| class == "#32768"))
            && !window_is_cloaked(hwnd)
            && window_is_responding(hwnd)
        {
            family.push(hwnd);
        }
        if family.len() >= 8 {
            break;
        }
    }
    family
}

fn program_of(process: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    let _ = unsafe { CloseHandle(handle) };
    result.ok()?;
    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    Some(path.rsplit(['\\', '/']).next()?.to_owned())
}

fn refused(program: &str) -> bool {
    let name = program.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    name.starts_with("argentum") || REFUSED_PROGRAMS.contains(&name)
}

/// Whether this process is one no desktop tool may use. A program that cannot
/// be named counts as one.
pub(crate) fn refused_process(process: u32) -> bool {
    program_of(process).is_none_or(|program| refused(&program))
}

thread_local! {
    /// Answers for one look, on the worker thread.
    static CONTENT: std::cell::RefCell<HashMap<u32, bool>> = Default::default();
}

fn content_allowed(process: u32) -> bool {
    CONTENT.with_borrow_mut(|known| {
        *known.entry(process).or_insert_with(|| {
            process != unsafe { GetCurrentProcessId() }
                && same_session(process)
                && !refused_process(process)
                && (process_elevation(process) == Ok(false)
                    || current_process_elevated().unwrap_or(false))
        })
    })
}

/// Title and program, for an approval.
pub fn window_label(window: &str) -> Option<String> {
    let (title, program) = usable_window(find_window(window).ok()?)?;
    Some(format!("{:?} ({program})", clip(&title, MAX_NAME)))
}

/// Title and program of a window a run may use.
fn usable_window(hwnd: HWND) -> Option<(String, String)> {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || window_is_cloaked(hwnd) {
        return None;
    }
    let title = window_text(hwnd).ok().filter(|title| !title.is_empty())?;
    let process = window_process(hwnd);
    if process == unsafe { GetCurrentProcessId() } || !same_session(process) {
        return None;
    }
    let program = program_of(process).filter(|program| !refused(program))?;
    Some((one_line(&title, 256), program))
}

fn find_window(wanted: &str) -> Result<HWND, DesktopError> {
    let wanted = wanted.trim();
    if wanted.is_empty() || wanted.chars().count() > 256 {
        return Err(DesktopError::InvalidInput(
            "name one window by its handle or a part of its title",
        ));
    }
    if let Some(value) = wanted.strip_prefix("0x") {
        let handle = isize::from_str_radix(value, 16)
            .ok()
            .filter(|handle| *handle != 0)
            .ok_or(DesktopError::InvalidInput("the window handle is not valid"))?;
        return Ok(HWND(handle as *mut c_void));
    }
    let wanted = wanted.to_lowercase();
    let mut exact = Vec::new();
    let mut part = Vec::new();
    for hwnd in top_level_windows() {
        if let Some((title, _)) = usable_window(hwnd) {
            let title = title.to_lowercase();
            if title == wanted {
                exact.push(hwnd);
            } else if title.contains(&wanted) {
                part.push(hwnd);
            }
        }
    }
    let matches = if exact.is_empty() { part } else { exact };
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => Err(DesktopError::InvalidInput(
            "no window has that title. List the windows first",
        )),
        _ => Err(DesktopError::InvalidInput(
            "more than one window has that title. Use the handle from the list",
        )),
    }
}

/// Everything that must hold before a run looks at a window.
fn check_window(hwnd: HWND) -> Result<u32, DesktopError> {
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() || !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return Err(DesktopError::TargetUnavailable);
    }
    let process = window_process(hwnd);
    if process == 0 {
        return Err(DesktopError::TargetUnavailable);
    }
    if !same_session(process) {
        return Err(DesktopError::CrossSession);
    }
    let program = program_of(process).ok_or(DesktopError::TargetUnavailable)?;
    if process == unsafe { GetCurrentProcessId() } || refused(&program) {
        return Err(DesktopError::ProgramRefused);
    }
    if process_elevation(process)? && !current_process_elevated()? {
        return Err(DesktopError::ElevatedTarget);
    }
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return Err(DesktopError::TargetMinimized);
    }
    if window_is_cloaked(hwnd) {
        return Err(DesktopError::TargetCloaked);
    }
    check_live(hwnd, process)?;
    Ok(process)
}

/// What can change between two steps.
fn check_live(hwnd: HWND, process: u32) -> Result<(), DesktopError> {
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() || window_process(hwnd) != process {
        return Err(DesktopError::TargetChanged);
    }
    if !secure_desktop_ok() {
        return Err(DesktopError::SecureDesktop);
    }
    if !window_is_responding(hwnd) {
        return Err(DesktopError::TargetNotResponding);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn targets_are_read_the_way_a_view_shows_them() {
        let target = Target::parse("button \"Save &As...\" #2");
        assert_eq!(target.role.as_deref(), Some("button"));
        assert_eq!((target.name.as_str(), target.number), ("save as", 2));
        let target = Target::parse("Menu");
        assert_eq!((target.role, target.name.as_str()), (None, "menu"));
        let target = Target::parse("edit #3");
        assert_eq!(target.role.as_deref(), Some("edit"));
        assert_eq!((target.name.as_str(), target.number), ("", 3));
        let target = Target::parse("edit id:first name");
        assert_eq!(target.id.as_deref(), Some("first name"));
        // A name with a number sign in it stays a name.
        assert_eq!(Target::parse("Issue#12").name, "issue#12");
    }

    #[test]
    fn only_what_changed_is_sent() {
        let before = text(&["window \"A\"", "edit \"Name\"", "button \"Save\" disabled"]);
        let after = text(&[
            "window \"A\"",
            "edit \"Name\" = \"x\"",
            "button \"Save\" disabled",
        ]);
        assert_eq!(
            changes(&before, &after).unwrap(),
            "Changed:\n- edit \"Name\"\n+ edit \"Name\" = \"x\"\n"
        );
        assert!(changes(&before, &before).unwrap().contains("Nothing"));
        assert!(changes(&before, &text(&["window \"B\""])).is_none());
    }

    #[test]
    fn programs_that_could_widen_a_run_are_refused() {
        for program in [
            "Argentum.exe",
            "argentum-harness.exe",
            "pwsh.exe",
            "KeePassXC.exe",
        ] {
            assert!(refused(program), "{program}");
        }
        assert!(!refused("notepad.exe"));
    }
}
