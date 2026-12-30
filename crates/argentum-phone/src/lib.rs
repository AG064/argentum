// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What a phone shows and what its controls do. The state is the one the window on a
//! computer uses. Everything that is on screen leaves here as finished parts, so the
//! screen itself only draws and says what was pressed.

#[macro_use]
extern crate argentum_view;

mod act;
mod chat;
mod dock;
mod first;
mod forms;
mod goal;
mod look;
mod market;
mod menus;
mod page;
mod panel;
mod parts;
mod settings;
mod sum;
#[cfg(test)]
mod tests;
mod widgets;
mod words;

use std::{
    collections::HashMap,
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use argentum_view::{
    compose::Raw,
    desk::{Desk, News, Order},
    domain::{AppCommand, AppEvent, UiPreferences},
    first::{First, Folder},
    jobs::{Job, Pairing, Report, SignIn, Start},
    known::Known,
    market::Shelf,
    settings::{Book, By, Value},
    voice::Voice,
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    time::Instant,
};

pub use act::{Act, Picked};
pub use page::Input;

use page::{Deed, Page, Paper};

/// What draws. It is called from the thread of the phone's core, never at the same time.
pub trait Screen {
    /// This part of the screen looks like this now.
    fn show(&self, part: &'static str, json: &str);
}

/// Whether this is the folder the app keeps for itself. Nobody chose its name.
fn is_own(root: &Path) -> bool {
    root.starts_with("/data") && root.ends_with("files/workspace")
}

/// What a project is called on a phone.
fn called<'a>(name: &'a str, root: &Path) -> &'a str {
    if is_own(root) {
        tr!("On this phone")
    } else {
        name
    }
}

/// Between two drawings, so a fast answer does not keep the phone busy.
const FRAME: Duration = Duration::from_millis(33);
/// A setting is stored once it was left alone for this long.
const REST: Duration = Duration::from_millis(250);
const DRAFT: Duration = Duration::from_millis(900);
/// Times such as "5 min" grow older.
const TICK: Duration = Duration::from_secs(30);
/// An approval takes no answer in its first moment, so a press that was meant for what
/// stood there before is no answer.
const SETTLES: Duration = Duration::from_millis(350);
/// How long a short message stays.
const TELLS: Duration = Duration::from_secs(6);

/// The bytes of the pictures that are on screen, by the name of the file.
pub type Pictures = Arc<Mutex<HashMap<String, Arc<Vec<u8>>>>>;

type Draw = Rc<dyn Fn(&Phone, &Layer) -> Option<Paper>>;
type Does = Rc<dyn Fn(&mut Phone)>;

/// A page or a list from below, with what was typed on it.
#[derive(Clone)]
struct Layer {
    name: String,
    draw: Draw,
    find: String,
    typed: HashMap<String, String>,
    /// The field that was not taken, and why.
    refused: Option<(String, String)>,
    /// What a press on it did not do.
    failed: Option<String>,
    /// Groups that were opened on it.
    unfolded: Vec<String>,
}

impl Layer {
    fn new(
        name: impl Into<String>,
        draw: impl Fn(&Phone, &Self) -> Option<Paper> + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            draw: Rc::new(draw),
            find: String::new(),
            typed: HashMap::new(),
            refused: None,
            failed: None,
            unfolded: Vec::new(),
        }
    }

    /// What was typed into a field, without spaces around it.
    fn typed(&self, field: &str) -> &str {
        self.typed.get(field).map_or("", |text| text.trim())
    }

    fn is_open(&self, group: &str) -> bool {
        self.unfolded.iter().any(|name| name == group)
    }

    fn wanted(&self) -> String {
        self.find.trim().to_lowercase()
    }
}

/// A question with a yes and a no, in the colors of approvals.
#[derive(Clone)]
struct Asked {
    id: u64,
    title: String,
    text: String,
    facts: Vec<(String, String)>,
    yes: String,
    no: String,
    act: Does,
    /// What a no does beyond closing it.
    leave: Option<Does>,
    since: Instant,
}

/// Something said once at the lower edge.
#[derive(Clone)]
struct Toast {
    id: u64,
    text: String,
    undo: Option<(String, Does)>,
    until: Instant,
}

pub struct Phone {
    screen: Box<dyn Screen>,
    orders: UnboundedSender<Order>,
    desk: Desk,
    book: Book,
    known: Known,
    shelf: Shelf,
    voice: Voice,
    chat: chat::Chat,
    pictures: Pictures,

    /// The provider that is tried out now.
    testing: Option<String>,
    first: Option<First>,
    /// The last act was a field that was not taken.
    just_refused: bool,
    /// Whether it is known if this project was set up.
    first_known: bool,
    /// What can be connected beside the model that answers already is shown.
    first_more: bool,
    pages: Vec<Layer>,
    sheet: Option<Layer>,
    asks: Option<Asked>,
    toast: Option<Toast>,
    /// What a form sent, and the form, should it not be taken.
    sent: Option<(Layer, Vec<Order>)>,
    page_deeds: HashMap<String, Deed>,
    sheet_deeds: HashMap<String, Deed>,
    dock_deeds: HashMap<String, Deed>,

    widgets: widgets::Widgets,
    /// The app is on screen.
    front: bool,
    /// The message as the screen knows it.
    wrote: String,
    /// When the approval on screen appeared.
    asked: Option<(uuid::Uuid, Instant)>,
    /// The plan, the goal and other rows above the message box that are open.
    unfolded: Vec<&'static str>,
    unfolding: argentum_view::desk::list::Unfolding,
    /// The list of chats has to be written again.
    listed: bool,
    turned: u64,
    count: u64,
    system: look::System,
    given: HashMap<&'static str, String>,

    store_at: Option<Instant>,
    draft_at: Option<Instant>,
    draw_at: Option<Instant>,
    /// When the widgets on screen are looked at again.
    read_at: Option<Instant>,
}

/// Runs the phone until its screen is gone for good.
///
/// Starting and stopping the host is up to the caller, because it outlives a screen.
pub async fn run(
    screen: Box<dyn Screen>,
    orders: UnboundedSender<Order>,
    mut news: UnboundedReceiver<News>,
    mut acts: UnboundedReceiver<Act>,
    pictures: Pictures,
) {
    let mut phone = Phone::new(screen, orders, pictures);
    let mut tick = Instant::now() + TICK;
    phone.draw();
    loop {
        let next = phone.next_time().map_or(tick, |time| time.min(tick));
        tokio::select! {
            act = acts.recv() => {
                let Some(act) = act else { break };
                phone.act(act);
                while let Ok(act) = acts.try_recv() {
                    phone.act(act);
                }
            }
            one = news.recv() => {
                let Some(one) = one else { break };
                let mut all = vec![one];
                while let Ok(more) = news.try_recv() {
                    all.push(more);
                }
                phone.hear(all);
            }
            () = tokio::time::sleep_until(next) => {
                if Instant::now() >= tick {
                    tick = Instant::now() + TICK;
                    phone.listed = true;
                    phone.wants_drawing();
                }
            }
        }
        phone.on_time();
    }
    phone.leave();
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

fn seconds() -> u64 {
    u64::try_from(now_ms() / 1000).unwrap_or_default()
}

/// The last part of a path.
fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Phone {
    pub fn new(
        screen: Box<dyn Screen>,
        orders: UnboundedSender<Order>,
        pictures: Pictures,
    ) -> Self {
        let mut phone = Self {
            screen,
            orders,
            desk: Desk::default(),
            book: Book::new(UiPreferences::default()),
            known: Known::default(),
            shelf: market::shelf(),
            voice: Voice::default(),
            chat: chat::Chat::default(),
            pictures,
            testing: None,
            first: None,
            just_refused: false,
            first_known: false,
            first_more: false,
            pages: Vec::new(),
            sheet: None,
            asks: None,
            toast: None,
            sent: None,
            page_deeds: HashMap::new(),
            sheet_deeds: HashMap::new(),
            dock_deeds: HashMap::new(),
            widgets: widgets::Widgets::default(),
            front: true,
            wrote: String::new(),
            asked: None,
            unfolded: Vec::new(),
            unfolding: Default::default(),
            listed: true,
            turned: 0,
            count: 0,
            system: look::System::default(),
            given: HashMap::new(),
            store_at: None,
            draft_at: None,
            draw_at: None,
            read_at: None,
        };
        phone.book.set_places(&settings::PLACES);
        phone.book.leave_out(&settings::LEFT_OUT);
        phone.read_modules();
        phone
    }

    /// The name of the open project.
    fn here(&self) -> &str {
        let project = self.desk.project();
        project.map_or("", |one| called(&one.name, &one.workspace_root))
    }

    fn number(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    // Time

    fn next_time(&self) -> Option<Instant> {
        let toast = self.toast.as_ref().map(|toast| toast.until);
        [
            self.store_at,
            self.draft_at,
            self.draw_at,
            self.read_at,
            toast,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn on_time(&mut self) {
        let now = Instant::now();
        let past = |time: &mut Instant| *time <= now;
        if self.store_at.take_if(past).is_some() {
            self.store();
        }
        if self.draft_at.take_if(past).is_some() {
            self.store_drafts();
        }
        if self.toast.as_ref().is_some_and(|toast| toast.until <= now) {
            self.toast = None;
            self.wants_drawing();
        }
        if self.read_at.take_if(past).is_some() {
            self.settle();
        }
        if self.draw_at.take_if(past).is_some() {
            self.draw();
        }
    }

    /// Draws soon. What happens until then is drawn with it.
    fn wants_drawing(&mut self) {
        self.draw_at.get_or_insert_with(|| Instant::now() + FRAME);
    }

    /// What was changed last is stored before the app may be stopped.
    pub fn leave(&mut self) {
        self.store();
        self.store_drafts();
    }

    // The host

    fn pass(&mut self, order: Order) {
        // The host is only gone when the app closes.
        let _ = self.orders.send(order);
    }

    fn pass_all(&mut self, orders: Vec<Order>) {
        for order in orders {
            self.pass(order);
        }
    }

    fn command(&mut self, command: AppCommand) {
        self.pass(Order::App(command));
    }

    fn job(&mut self, job: Job) {
        self.pass(Order::Job(job));
    }

    pub fn hear(&mut self, news: Vec<News>) {
        for one in news {
            self.take(one);
        }
        self.settle();
    }

    fn take(&mut self, news: News) {
        match &news {
            News::Report(Report::Note(text)) => self.say(text.clone()),
            News::Report(
                report @ (Report::Dictated { .. }
                | Report::Phrase { .. }
                | Report::TalkEnded { .. }
                | Report::ReadOut { .. }),
            ) => self.hear_voice(report),
            News::Report(Report::Exported { path, trouble }) => match trouble {
                Some(why) => self.say(why.clone()),
                None => {
                    let path = path.display().to_string();
                    self.want(&serde_json::json!({ "kind": "share", "path": path }));
                }
            },
            News::Names { .. } => self.listed = true,
            _ => {}
        }
        self.hear_settings(&news);
        let said = match &news {
            News::Failed { order, error } => self.not_done(order, error),
            _ => false,
        };
        self.tell_shelf(&news);
        match &news {
            News::Failed { error, .. } if said && !self.pages.is_empty() => {
                if self
                    .pages
                    .last()
                    .is_some_and(|page| page.name.starts_with("market"))
                {
                    self.say(argentum_view::desk::problem(error).text);
                }
            }
            _ => self.desk.news(news, now_ms()),
        }
    }

    /// Says something that did not work on the page that is open.
    fn fail(&mut self, why: String) {
        match self.pages.last_mut() {
            Some(page) => page.failed = Some(why),
            None => self.say(why),
        }
    }

    fn hear_settings(&mut self, news: &News) {
        let gained = self.known.gains_provider(news);
        let took = self.known.hear(news, &mut self.book);
        if gained {
            self.leave_presets();
        }
        match news {
            News::Ready => self.pass_all(Known::first()),
            News::Report(Report::Done(job)) => {
                self.sent = None;
                if let Some(text) = job.done() {
                    self.say(text);
                }
                if let Some(order) = Known::look_again(job) {
                    self.pass(order);
                }
            }
            News::Report(
                Report::Start(Start::Failed(why)) | Report::SignIn(SignIn::Failed(why)),
            ) => self.fail(argentum_view::desk::problem(why).text),
            News::Report(Report::Pairing(Pairing::Failed(why))) => self.fail(why.clone()),
            News::Report(Report::Pairing(Pairing::Compare { .. })) => self.compare_devices(),
            News::Report(Report::Failed { job, .. }) if job.of_item() => {}
            News::Report(Report::Failed { job, why }) => {
                let why = argentum_view::desk::problem(why).text;
                self.not_taken(&Order::Job(job.clone()), why);
                if let Some(order) = Known::look_again(job) {
                    self.pass(order);
                }
            }
            News::Event(event) => {
                match &**event {
                    AppEvent::ProviderStatus(status) => {
                        self.testing.take_if(|id| *id == status.profile_id);
                    }
                    AppEvent::VerificationRunnerReviewSnapshot { .. } => self.ask_about_check(),
                    _ => {}
                }
                if matches!(
                    **event,
                    AppEvent::MemorySnapshot { .. }
                        | AppEvent::LearningSnapshot { .. }
                        | AppEvent::AgentHooksSnapshot { .. }
                        | AppEvent::ProviderBudgetSnapshot { .. }
                ) {
                    self.sent = None;
                }
                self.listed |= matches!(
                    **event,
                    AppEvent::ProviderModelsSnapshot { .. }
                        | AppEvent::ProviderProfilesSnapshot { .. }
                );
            }
            _ => {}
        }
        self.look_at_first(news);
        if took.shown || took.values.is_some() {
            self.read_modules();
        }
    }

    /// Takes a refusal of an order the settings sent. False when it was none of theirs.
    fn not_done(&mut self, order: &AppCommand, why: &str) -> bool {
        if matches!(order, AppCommand::ProbeProvider { .. }) {
            self.testing = None;
        }
        let Some(again) = Known::read_again(order) else {
            return false;
        };
        let why = argentum_view::desk::problem(why).text;
        self.not_taken(&Order::App(order.clone()), why);
        self.known.forget(&again);
        self.pass(again);
        true
    }

    /// Opens the form again whose order was refused, with what was typed.
    fn not_taken(&mut self, order: &Order, why: String) {
        let form = self.sent.take_if(|(_, orders)| orders.contains(order));
        match form {
            Some((mut form, _)) => {
                form.failed = Some(why);
                self.pages.push(form);
            }
            None => self.fail(why),
        }
    }

    fn tell_shelf(&mut self, news: &News) {
        let turned = match news {
            News::Failed { .. } => true,
            News::Event(event) => matches!(
                **event,
                AppEvent::HarnessSnapshotLoaded(_)
                    | AppEvent::ModuleSettingsSnapshot { .. }
                    | AppEvent::CodeServersLoaded { .. }
            ),
            _ => false,
        };
        if let News::Failed { order, .. } = news {
            self.shelf.forget(&Order::App((**order).clone()));
        }
        if let News::Report(report) = news
            && let Some(said) = self.shelf.hear(report)
        {
            self.say(said);
        }
        if turned {
            let orders = self.shelf.see(&self.known);
            self.pass_all(orders);
        }
    }

    /// Passes on what the parts want, until none of them wants anything more.
    fn settle(&mut self) {
        let goals = self.is_shown("shown.goal");
        self.desk.count_goals(goals);
        self.desk
            .follow_use(self.pages.iter().any(|page| page.name == "panel"));
        let ended = self.desk.take_ended();
        let reads = self.known.read_left(ended, seconds());
        self.pass_all(reads);
        if let Some(planner) = self.planner().map(|planner| planner.profile_id.clone()) {
            self.desk.want_names(&planner);
        }
        self.follow_widgets();
        let ticks = self.widgets.ticks || (goals && self.front && self.desk.goal_ticks());
        self.read_at = ticks.then(|| Instant::now() + Duration::from_secs(1));
        loop {
            self.follow_voice();
            let dirty = self.desk.take_dirty();
            self.listed |= dirty.list || dirty.head || dirty.all;
            let mut orders = std::mem::take(&mut self.desk.out);
            orders.append(&mut self.voice.out);
            if orders.is_empty() {
                break;
            }
            self.pass_all(orders);
        }
        self.tell_returned();
        self.follow_back();
        if self.listed {
            self.known.providers = self.desk.providers();
        }
        let folder = Folder::from(&self.desk);
        if let Some(first) = &mut self.first {
            first.stands(folder);
        }
        self.wants_drawing();
    }

    fn tell_returned(&mut self) {
        let Some(returned) = self.desk.take_returned() else {
            return;
        };
        let words = match returned.done.as_slice() {
            [] => return,
            [file] => tr!("{name} restored", name = name_of(&file.path)),
            files => count!(files.len(), "{n} file restored", "{n} files restored"),
        };
        let files = returned.done;
        self.say_with(words, tr!("Undo"), move |phone| {
            phone.desk.undo_back(files.clone());
            phone.settle();
        });
    }

    // What is said once

    fn say(&mut self, text: impl Into<String>) {
        let toast = Toast {
            id: self.number(),
            text: text.into(),
            undo: None,
            until: Instant::now() + TELLS,
        };
        self.toast = Some(toast);
        self.wants_drawing();
    }

    fn say_with(
        &mut self,
        text: impl Into<String>,
        label: impl Into<String>,
        undo: impl Fn(&mut Self) + 'static,
    ) {
        self.say(text);
        if let Some(toast) = &mut self.toast {
            toast.undo = Some((label.into(), Rc::new(undo)));
        }
    }

    /// Something only the system can do, such as opening a page or a file picker.
    fn want(&self, what: &serde_json::Value) {
        self.screen.show("want", &what.to_string());
    }

    fn open_address(&self, address: &str) {
        self.want(&serde_json::json!({ "kind": "open", "address": address }));
    }

    /// Follows a link of an answer: beside the chat where pages can be read there.
    fn open_link(&mut self, address: &str) {
        if self.book.has_module(argentum_view::desk::READER) {
            self.read_page(address);
        } else {
            self.open_address(address);
        }
    }

    fn copy(&mut self, text: &str) {
        self.want(&serde_json::json!({ "kind": "copy", "text": text }));
    }

    // Pages, lists and questions

    fn show_page(&mut self, layer: Layer) {
        self.sheet = None;
        self.pages.push(layer);
    }

    fn page(
        &mut self,
        name: impl Into<String>,
        draw: impl Fn(&Self, &Layer) -> Option<Paper> + 'static,
    ) {
        self.show_page(Layer::new(name, draw));
    }

    fn show_sheet(
        &mut self,
        name: impl Into<String>,
        draw: impl Fn(&Self, &Layer) -> Option<Paper> + 'static,
    ) {
        self.sheet = Some(Layer::new(name, draw));
    }

    /// The list that is open, else the page that is on top.
    fn top(&mut self) -> Option<&mut Layer> {
        self.sheet.as_mut().or(self.pages.last_mut())
    }

    fn typed(&mut self, field: &str) -> String {
        self.top()
            .map(|layer| layer.typed(field).to_owned())
            .unwrap_or_default()
    }

    fn refuse(&mut self, field: &str, why: impl Into<String>) {
        let why = why.into();
        self.just_refused = true;
        if let Some(layer) = self.top() {
            layer.refused = Some((field.to_owned(), why));
        }
    }

    /// Opens or closes a group of the page or list on top.
    fn unfold(&mut self, group: &str) {
        if let Some(layer) = self.top() {
            match layer.unfolded.iter().position(|name| name == group) {
                Some(ix) => drop(layer.unfolded.remove(ix)),
                None => layer.unfolded.push(group.to_owned()),
            }
        }
    }

    /// Sends what a form asks for and closes it. It comes back if that is refused.
    fn submit(&mut self, orders: Vec<Order>) {
        let layer = self.sheet.take().or_else(|| self.pages.pop());
        self.sent = layer.map(|layer| (layer, orders.clone()));
        self.pass_all(orders);
    }

    fn ask(
        &mut self,
        title: impl Into<String>,
        text: impl Into<String>,
        yes: impl Into<String>,
        act: impl Fn(&mut Self) + 'static,
    ) {
        self.asks = Some(Asked {
            id: self.number(),
            title: title.into(),
            text: text.into(),
            facts: Vec::new(),
            yes: yes.into(),
            no: tr!("Cancel").to_owned(),
            act: Rc::new(act),
            leave: None,
            since: Instant::now(),
        });
    }

    /// What the question is about, word for word.
    fn with_facts(&mut self, facts: Vec<(String, String)>) {
        if let Some(asked) = &mut self.asks {
            asked.facts = facts;
        }
    }

    /// What a no to the question does beyond closing it.
    fn leave_with(&mut self, act: impl Fn(&mut Self) + 'static) {
        if let Some(asked) = &mut self.asks {
            asked.leave = Some(Rc::new(act));
        }
    }

    // Settings

    fn is_shown(&self, part: &str) -> bool {
        self.book.get(part).on()
    }

    /// Turns a setting on that something needs, and stores it at once.
    fn turn_on(&mut self, id: &'static str) {
        // Only words and numbers can be refused.
        let _ = self.set(id, Value::On(true));
        self.store();
    }

    fn set(&mut self, id: &'static str, value: Value) -> Result<(), String> {
        self.book
            .set(id, value, By::Owner)
            .map_err(|refused| refused.why(id))?;
        self.store_at = Some(Instant::now() + REST);
        Ok(())
    }

    /// Something was chosen that is no single setting, such as a color.
    fn changed(&mut self) {
        self.store_at = Some(Instant::now() + REST);
    }

    /// What brings settings and pages of its own, now that it is known.
    fn read_modules(&mut self) {
        self.book.set_modules(self.known.places_there());
    }

    fn store(&mut self) {
        self.store_at = None;
        let orders = self.known.store(&self.book);
        self.pass_all(orders);
    }

    // The message box

    fn draft_written(&mut self) {
        self.draft_at = Some(Instant::now() + DRAFT);
    }

    fn store_drafts(&mut self) {
        self.draft_at = None;
        if !self.desk.ready() {
            return;
        }
        if let Some(drafts) = self.desk.compose.unsaved() {
            self.command(AppCommand::SaveDrafts { drafts });
        }
    }

    fn attach(&mut self, files: Vec<Raw>) {
        if !files.is_empty() {
            self.desk.attach(files);
        }
    }

    // Drawing

    fn give(&mut self, part: &'static str, json: String) {
        if self.given.get(part) != Some(&json) {
            self.screen.show(part, &json);
            self.given.insert(part, json);
        }
    }

    fn give_as(&mut self, part: &'static str, what: &impl serde::Serialize) {
        let json = serde_json::to_string(what).unwrap_or_else(|_| "null".into());
        self.give(part, json);
    }

    /// The screen was made anew and has nothing.
    fn forget_drawn(&mut self) {
        self.given.clear();
        self.chat.forget();
        self.listed = true;
        self.wants_drawing();
    }

    fn drawn(&self, layer: &Layer) -> Option<Paper> {
        let mut paper = (layer.draw)(self, layer)?.done();
        if let Some(why) = &layer.failed {
            why.clone_into(&mut paper.page.trouble);
        }
        if paper.page.find.is_some() {
            paper.page.find = Some(layer.find.clone());
        }
        if let Some((field, why)) = &layer.refused {
            let rows = paper.page.sections.iter_mut();
            let row = rows
                .flat_map(|section| &mut section.rows)
                .find(|row| row.id == *field);
            if let Some(row) = row {
                why.clone_into(&mut row.refused);
            }
        }
        Some(paper)
    }

    fn draw(&mut self) {
        self.draw_at = None;
        self.draw_look();
        self.draw_parts();
        // A page whose subject is gone closes.
        let page = loop {
            let Some(layer) = self.pages.last().cloned() else {
                break None;
            };
            match self.drawn(&layer) {
                Some(paper) => break Some(paper),
                None => drop(self.pages.pop()),
            }
        };
        let first = self.first.is_some().then(|| self.first_page()).flatten();
        let depth = self.pages.len() + usize::from(first.is_some());
        let page = page.or(first);
        let (page, deeds) = page.map_or((None, HashMap::new()), |paper| {
            (Some(paper.page), paper.deeds)
        });
        self.page_deeds = deeds;
        self.give_as("page", &Shown { depth, page });
        let sheet = self.sheet.clone().and_then(|layer| self.drawn(&layer));
        if sheet.is_none() {
            self.sheet = None;
        }
        let (sheet, deeds) = sheet.map_or((None, HashMap::new()), |paper| {
            (Some(paper.page), paper.deeds)
        });
        self.sheet_deeds = deeds;
        self.give_as("sheet", &sheet);
    }
}

#[derive(serde::Serialize)]
struct Shown {
    /// How many pages lie over the chat, so the screen knows which way it goes.
    depth: usize,
    page: Option<Page>,
}
