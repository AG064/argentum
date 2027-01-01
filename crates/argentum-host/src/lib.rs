// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The runtime behind a surface, on threads of its own.
//!
//! The desktop window and the phone send [`Order`]s and get [`News`]. Nothing here waits
//! for the surface, and the surface waits for nothing here.

// The texts: `tr!` and `count!`.
#[macro_use]
extern crate argentum_view;

use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::RecvTimeoutError,
    },
    task::Poll,
    thread::JoinHandle,
    time::Duration,
};

use argentum_cli::{
    CommandHost, HostConfig, HostError, LocalCommandHandle,
    attach_input::{load_file, load_picture, stored_file, stored_seen},
    market::Market,
};
use argentum_platform::{AppPaths, check_workspace_folder};
use argentum_runtime::{
    RuntimeError, SteeringSubmission, SubmissionTarget, TaskSubmission, TaskSubmissionResult,
};
use argentum_store::{Store, StoreError};
use argentum_update::addon;
use argentum_view::{
    compose::{Attached, Loaded, Place, Raw},
    desk::{News, Order, is_unused},
    domain::{AppCommand, AppEvent, GoalId, ProjectId, SessionId, attachments::FileAttachment},
    jobs::Job,
};
use tokio::{
    sync::{
        broadcast::{
            Receiver,
            error::{RecvError, TryRecvError},
        },
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        oneshot,
    },
    task::JoinSet,
};

mod goal;
mod jobs;
mod market;
mod side;
mod sign;
#[cfg(any(test, feature = "stand-in"))]
pub mod stand_in;
#[cfg(test)]
mod tests;
pub mod voice;

use self::{
    jobs::Tools,
    market::Turn,
    voice::{Computer, Speech},
};

/// Between two tries to add to a run that is busy.
const AGAIN: Duration = Duration::from_millis(150);
const CLOSED: &str = "Argentum is closing";
/// How many chats of a project that is not open are listed.
const CHATS_OF_ANOTHER: u16 = 40;

/// Where the data and the first project come from.
pub enum Source {
    /// The owner's own data on a computer, and the project that was open last.
    Own,
    Given(Given),
}

/// How the runtime starts in a folder.
pub type Starts = Box<dyn Fn(&Path) -> Result<HostConfig, String> + Send>;

/// What a surface brings itself, such as a phone, where every app has its own folders.
pub struct Given {
    pub config: Starts,
    /// The first project.
    pub first: Option<PathBuf>,
    /// The folder with the engine, the models and downloads.
    pub data: Option<PathBuf>,
    pub speech: Arc<dyn Speech>,
    /// Takes the project that was opened, for the next start.
    pub remember: Box<dyn Fn(&Path) + Send>,
    /// Shows a page in the browser, and says whether it did.
    pub opens: Opens,
}

pub type Opens = Arc<dyn Fn(&str) -> bool + Send + Sync>;

impl Source {
    fn first(&self) -> Result<Option<PathBuf>, String> {
        match self {
            Self::Own => {
                if let Some(folder) = std::env::var_os("ARGENTUM_WORKSPACE") {
                    return Ok(Some(folder.into()));
                }
                AppPaths::discover()
                    .and_then(|paths| paths.load_workspace())
                    .map_err(|_| tr!("The last project could not be read.").to_owned())
            }
            Self::Given(given) => Ok(given.first.clone()),
        }
    }

    fn config(&self, folder: &Path) -> Result<HostConfig, String> {
        match self {
            Self::Own => HostConfig::discover(folder).map_err(|error| why_not(&error)),
            Self::Given(given) => (given.config)(folder),
        }
    }

    /// The folder with the engine, the models and downloads.
    fn data(&self) -> Option<PathBuf> {
        match self {
            Self::Own => AppPaths::discover().ok().map(|paths| paths.data_dir),
            Self::Given(given) => given.data.clone(),
        }
    }

    fn speech(&self) -> Arc<dyn Speech> {
        match self {
            Self::Own => Arc::new(Computer),
            Self::Given(given) => given.speech.clone(),
        }
    }

    /// Nothing for a computer, where the sign-in opens the browser itself.
    fn opens(&self) -> Option<Opens> {
        match self {
            Self::Own => None,
            Self::Given(given) => Some(given.opens.clone()),
        }
    }

    fn remember(&self, folder: &Path) {
        match self {
            Self::Own => {
                let saved = AppPaths::discover().and_then(|paths| paths.save_workspace(folder));
                if let Err(error) = saved {
                    eprintln!("The project is open, but it is not remembered: {error}");
                }
            }
            Self::Given(given) => (given.remember)(folder),
        }
    }
}

pub struct Host {
    orders: UnboundedSender<Order>,
    /// Gone once the host has to end.
    open: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    /// Closed once all work is over.
    over: std::sync::mpsc::Receiver<()>,
    /// Whether another version was put in place while this one ran.
    updated: Arc<AtomicBool>,
}

/// What the window asks for, until the host is closed. The window may keep its end for
/// longer, so this does not wait for that.
struct Orders {
    from_window: UnboundedReceiver<Order>,
    open: Option<oneshot::Receiver<()>>,
}

impl Orders {
    /// The next order. What was asked before the end is still done.
    async fn recv(&mut self) -> Option<Order> {
        if let Some(open) = &mut self.open {
            tokio::select! {
                biased;
                order = self.from_window.recv() => return order,
                _ = open => self.from_window.close(),
            }
            self.open = None;
        }
        self.from_window.recv().await
    }
}

impl Host {
    pub fn start(source: Source) -> (Self, UnboundedReceiver<News>) {
        let (orders, from_window) = unbounded_channel();
        let (to_window, news) = unbounded_channel();
        let (open, closed) = oneshot::channel();
        let from_window = Orders {
            from_window,
            open: Some(closed),
        };
        argentum_cli::sign::speak(sign::say);
        let failed = to_window.clone();
        let updated = Arc::new(AtomicBool::new(false));
        let newer = updated.clone();
        let (works, over) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("argentum-host".into())
            .spawn(move || {
                let _works = works;
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .thread_name("argentum-work")
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(serve(source, from_window, to_window, newer)),
                    Err(error) => {
                        let _ = to_window.send(News::NotStarted(error.to_string()));
                    }
                }
            });
        if let Err(error) = &thread {
            let _ = failed.send(News::NotStarted(error.to_string()));
        }
        let host = Self {
            orders,
            open: Some(open),
            thread: thread.ok(),
            over,
            updated,
        };
        (host, news)
    }

    pub fn orders(&self) -> UnboundedSender<Order> {
        self.orders.clone()
    }

    /// Stops what runs, writes it down and waits for it. Says whether another version
    /// is in place now and has to start.
    pub fn close(mut self) -> bool {
        self.stop();
        self.updated.load(Ordering::SeqCst)
    }

    fn stop(&mut self) {
        self.open = None;
        if let Some(thread) = self.thread.take() {
            // Nothing is sent. The other end goes when the work is over.
            let over = self.over.recv_timeout(LONGEST);
            if matches!(over, Err(RecvTimeoutError::Timeout)) {
                eprintln!("Something did not end in time. It ends with the program.");
                return;
            }
            let _ = thread.join();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The longest that closing takes. What did not end by then ends with the program: the
/// window is gone, and nobody could see that something still works or takes memory.
const LONGEST: Duration = Duration::from_secs(60);

/// How long closing waits for changes that are not stored yet.
const LAST: Duration = Duration::from_secs(3);

/// What goes one after the other.
enum InLine {
    Order(Box<Order>),
    /// Everything before it was done.
    End(oneshot::Sender<()>),
}

/// What ends the work in one project.
enum Next {
    Project(PathBuf),
    Close,
}

async fn serve(
    source: Source,
    mut orders: Orders,
    news: UnboundedSender<News>,
    updated: Arc<AtomicBool>,
) {
    let mut open: Option<PathBuf> = None;
    let mut next = match source.first() {
        Ok(folder) => folder,
        Err(why) => {
            let _ = news.send(News::NotStarted(why));
            None
        }
    };
    let mut told = false;
    loop {
        let Some(folder) = next.take() else {
            if !std::mem::replace(&mut told, true) {
                let _ = news.send(News::NoProject);
            }
            match project(&mut orders, None).await {
                Some(folder) => {
                    next = Some(folder);
                    continue;
                }
                None => return,
            }
        };
        let (host, tools) = match start(&source, &folder, open.as_deref(), &updated).await {
            Ok(started) => started,
            Err(why) => {
                let _ = news.send(match &open {
                    // The project that was open comes back, with the reason.
                    Some(_) => News::NotOpened(tr!(
                        "{name} could not be opened. {why}",
                        name = name(&folder),
                        why
                    )),
                    None => News::NotStarted(why),
                });
                next = open.take();
                if next.is_none() {
                    match project(&mut orders, Some(&folder)).await {
                        Some(folder) => next = Some(folder),
                        None => return,
                    }
                }
                continue;
            }
        };
        source.remember(&folder);
        open = Some(folder);
        match work(host, tools, &mut orders, &news).await {
            Next::Project(folder) => next = Some(folder),
            Next::Close => return,
        }
    }
}

fn name(folder: &Path) -> String {
    folder
        .file_name()
        .unwrap_or(folder.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Waits for a folder, or for the word to try the last one again. Other orders have
/// nothing to act on.
async fn project(orders: &mut Orders, last: Option<&Path>) -> Option<PathBuf> {
    loop {
        match (orders.recv().await?, last) {
            (Order::Project(folder), _) => return Some(folder),
            (Order::Again, Some(folder)) => return Some(folder.to_path_buf()),
            _ => {}
        }
    }
}

fn why_not(error: &HostError) -> String {
    match error {
        HostError::Store(StoreError::HostOwnershipLive) => {
            tr!("Argentum is already open. Close it and try again.").to_owned()
        }
        HostError::Store(StoreError::HostRecoveryRequired) => {
            tr!("Argentum did not close cleanly, and its data needs a check first.").to_owned()
        }
        HostError::Store(_) => {
            tr!("The saved data could not be read. Nothing was changed.").to_owned()
        }
        other => argentum_view::desk::problem(&other.to_string()).text,
    }
}

async fn start(
    source: &Source,
    folder: &Path,
    before: Option<&Path>,
    updated: &Arc<AtomicBool>,
) -> Result<(CommandHost, Tools), String> {
    let folder =
        check_workspace_folder(folder).map_err(|_| tr!("The folder is not there.").to_owned())?;
    let mut config = source.config(&folder)?;
    if let Some(before) = before {
        // A folder opened for the first time starts with the providers and modules of
        // the one before it. Approvals are never copied.
        config = config.with_setup_from(before);
    }
    if let Some(database) = config.database.clone().filter(|path| path.exists()) {
        // Work that was cut off is written down as such. Nothing is done again.
        let recovered =
            tokio::task::spawn_blocking(move || Store::recover_after_unclean_exit(&database)).await;
        match recovered {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => return Err(why_not(&HostError::Store(error))),
            Err(_) => return Err(tr!("The saved data could not be checked.").to_owned()),
        }
    }
    let secrets = config.secret_store();
    let database = config.database.clone();
    let host = CommandHost::start_composed(config)
        .await
        .map_err(|error| why_not(&error))?;
    let data = source.data();
    let market = data.as_deref().zip(database.as_deref());
    let market = market.and_then(|(data, database)| {
        Market::new(host.local_handle(), host.workspace_root(), data, database).ok()
    });
    if let Some(layout) = data.as_deref().and_then(argentum_cli::local_setup::layout) {
        // Parts of an installation that was cut off go. Nothing else touches them yet.
        let recovered = tokio::task::spawn_blocking(move || addon::recover(&layout)).await;
        if let Ok(Err(error)) = recovered {
            eprintln!("Parts of an earlier download are still there: {error}");
        }
    }
    let speech = source.speech();
    let mut tools = Tools::new(&host, secrets, data, market, speech, updated.clone());
    tools.opens = source.opens();
    if let Some(folder) = tools.voice_folder() {
        // What a download that was cut off left behind is of no use.
        let _ = argentum_update::voice::recover(&folder);
        argentum_speech::set_own_voice_folder(folder);
    }
    Ok((host, tools))
}

/// Works in one project until another is chosen or the window closes.
async fn work(
    mut host: CommandHost,
    tools: Tools,
    orders: &mut Orders,
    news: &UnboundedSender<News>,
) -> Next {
    host.ask_beside_applications(&tokio::runtime::Handle::current());
    let observer = host.lifecycle_observer();
    let (own, after) = unbounded_channel();
    let relay = tokio::spawn(relay(host.subscribe(), after, news.clone(), move || {
        observer.publish_ui_state().is_ok()
    }));
    if let Err(error) = host.lifecycle_observer().publish_ui_state() {
        let _ = news.send(News::Failed {
            order: Box::new(AppCommand::ListProviderProfiles),
            error: error.to_string(),
        });
    }
    let local = host.local_handle();
    for profile in local.provider_profiles().unwrap_or_default() {
        let names = local.model_labels(&profile).unwrap_or_default();
        if !names.is_empty() {
            let _ = news.send(News::Names {
                provider: profile.id,
                names,
            });
        }
    }
    match local.project_chats(CHATS_OF_ANOTHER) {
        Ok(projects) => drop(news.send(News::Folders(projects))),
        // The list then shows the open project alone.
        Err(error) => eprintln!("The chats of other projects could not be read: {error}"),
    }
    let _ = news.send(News::Ready);

    let desk = Arc::new(Desk {
        local: host.local_handle(),
        folder: host.workspace_root().to_path_buf(),
        project: host
            .workspace_snapshot()
            .map(|snapshot| snapshot.project.id)
            .unwrap_or_default(),
        news: own,
        tools,
    });
    let mut tasks = JoinSet::new();
    tasks.spawn(desk.clone().tell_access());
    tasks.spawn(desk.clone().tell_memory());
    let (lane, mut line) = unbounded_channel::<InLine>();
    let next = {
        // What depends on order goes through one lane.
        let ordered = async {
            let mut runs = JoinSet::new();
            while let Some(next) = line.recv().await {
                match next {
                    InLine::Order(order) => desk.in_order(*order, &mut runs).await,
                    InLine::End(end) => drop(end.send(())),
                }
                while runs.try_join_next().is_some() {}
            }
            runs
        };
        let taken = async {
            let next = loop {
                match orders.recv().await {
                    Some(Order::Project(folder)) => break Next::Project(folder),
                    Some(order) if in_order(&order) => {
                        let _ = lane.send(InLine::Order(Box::new(order)));
                    }
                    Some(order) => {
                        let turn = match &order {
                            Order::Job(job) => desk.tools.expect(job),
                            _ => None,
                        };
                        let desk = desk.clone();
                        tasks.spawn(async move { desk.beside(order, turn).await });
                        while tasks.try_join_next().is_some() {}
                    }
                    None => break Next::Close,
                }
            };
            // What was changed just before is still stored.
            let (end, done) = oneshot::channel();
            let _ = lane.send(InLine::End(end));
            let _ = tokio::time::timeout(LAST, done).await;
            desk.tools.close();
            // Runs end first, so nothing below waits for them.
            let _ = host.request_shutdown();
            drop(lane);
            next
        };
        let (next, mut runs) = tokio::join!(taken, ordered);
        while runs.join_next().await.is_some() {}
        next
    };
    while tasks.join_next().await.is_some() {}
    let mut wait = Duration::from_millis(25);
    while host.shutdown().await.is_err() {
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(1));
    }
    relay.abort();
    next
}

/// Hands every report to the window. After a gap the runtime says everything again.
///
/// What an order came to is told after everything the runtime said before it. Else a
/// run would seem to be over before its last report.
async fn relay(
    mut events: Receiver<AppEvent>,
    mut after: UnboundedReceiver<News>,
    news: UnboundedSender<News>,
    again: impl Fn() -> bool,
) {
    let gap = || {
        let _ = news.send(News::Gap);
        again();
    };
    let tell = |event| drop(news.send(News::Event(Box::new(event))));
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(event) => tell(event),
                Err(RecvError::Lagged(_)) => gap(),
                Err(RecvError::Closed) => return,
            },
            Some(own) = after.recv() => {
                loop {
                    match events.try_recv() {
                        Ok(event) => tell(event),
                        Err(TryRecvError::Lagged(_)) => gap(),
                        Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                    }
                }
                let _ = news.send(own);
            }
        }
    }
}

/// A message has to see everything that was set before it, and a value that is changed
/// twice has to end as the second one.
fn in_order(order: &Order) -> bool {
    matches!(
        order,
        Order::Send { .. }
            | Order::BringBack { .. }
            | Order::Goal(_)
            | Order::App(
                AppCommand::SelectSession { .. }
                    | AppCommand::SetSessionModel { .. }
                    | AppCommand::SelectProviderModel { .. }
                    | AppCommand::ActivateProviderModel { .. }
                    | AppCommand::SelectProviderProfile { .. }
                    | AppCommand::SetThinkingMode { .. }
                    | AppCommand::UpdateUiPreferences { .. }
                    | AppCommand::SelectExecutionProfile { .. }
                    | AppCommand::SetHarnessCapabilityEnabled { .. }
                    | AppCommand::SetSurfaceVisibility { .. }
                    | AppCommand::SetModuleSetting { .. }
                    | AppCommand::SetLocalPreset { .. }
                    | AppCommand::SaveLimits { .. }
                    | AppCommand::SetCompactAt { .. }
                    | AppCommand::SaveUsageSettings { .. }
                    | AppCommand::SaveModelTiers { .. }
                    | AppCommand::SetPlanFirst { .. }
                    | AppCommand::SetChatWorktree { .. }
                    | AppCommand::SetWorktreesAlways { .. }
                    | AppCommand::SetPlanModel { .. }
                    | AppCommand::SetRecapAfter { .. }
                    | AppCommand::SaveProviderProfile { .. }
                    | AppCommand::SaveProviderBudget { .. }
                    | AppCommand::ResetProviderBudget { .. }
                    | AppCommand::SaveProviderContext { .. }
                    | AppCommand::SetProviderSpendLimit { .. }
                    | AppCommand::RevokeStandingApproval { .. }
                    | AppCommand::AddMemoryNote { .. }
                    | AppCommand::UpdateMemoryNote { .. }
                    | AppCommand::DeleteMemoryNote { .. }
                    | AppCommand::AddAgentHook { .. }
                    | AppCommand::RemoveAgentHook { .. }
                    | AppCommand::SaveWidget { .. }
                    | AppCommand::MoveWidget { .. }
                    | AppCommand::ShowWidgetEverywhere { .. }
                    | AppCommand::RemoveWidget { .. }
                    | AppCommand::SetSessionTitle { .. }
                    | AppCommand::SetSessionPinned { .. }
                    | AppCommand::SetSessionArchived { .. }
                    | AppCommand::ForkSession { .. }
                    | AppCommand::KeepFromModel { .. }
                    | AppCommand::TakeBackSummary { .. }
                    | AppCommand::SaveDrafts { .. }
                    | AppCommand::PauseGoal
                    | AppCommand::ResumeGoal
                    | AppCommand::ClearGoal
                    | AppCommand::ConfirmGoalReport { .. }
                    | AppCommand::DismissGoalReport { .. }
            )
            | Order::Job(
                Job::SaveKey { .. }
                    | Job::RemoveKey { .. }
                    | Job::AddProvider { .. }
                    | Job::RemoveProvider { .. }
                    | Job::AddSource { .. }
                    | Job::RemoveSource { .. }
                    | Job::SetLocal { .. }
                    | Job::SaveSearchKey { .. }
                    | Job::RemoveSearchKey { .. }
            )
    )
}

type Submission = Pin<Box<dyn Future<Output = TaskSubmissionResult> + Send>>;

/// One project's runtime, as the orders see it.
struct Desk {
    local: LocalCommandHandle,
    folder: PathBuf,
    project: ProjectId,
    news: UnboundedSender<News>,
    tools: Tools,
}

impl Desk {
    fn say(&self, news: News) {
        let _ = self.news.send(news);
    }

    async fn app(&self, command: AppCommand) {
        if let Err(error) = self.local.dispatch(command.clone()).await {
            self.say(News::Failed {
                order: Box::new(command),
                error: error.to_string(),
            });
        }
    }

    fn target(&self, chat: SessionId) -> SubmissionTarget {
        SubmissionTarget {
            project_id: self.project,
            session_id: chat,
            workspace: self.folder.clone(),
        }
    }

    async fn in_order(self: &Arc<Self>, order: Order, runs: &mut JoinSet<()>) {
        let (run, task, chat, prompt, files, skill, goal, plan, worktree, back) = match order {
            Order::Job(job) => return self.job(job, None).await,
            Order::Goal(order) => return self.goal(order, runs).await,
            Order::BringBack { chat, files } => return self.bring_back(chat, files).await,
            Order::Send {
                run,
                task,
                chat,
                prompt,
                files,
                skill,
                goal,
                plan,
                worktree,
                back,
            } => (
                run, task, chat, prompt, files, skill, goal, plan, worktree, back,
            ),
            Order::App(command) => {
                if let AppCommand::SetSessionArchived {
                    session_id,
                    archived: true,
                } = command
                {
                    self.step_aside(session_id).await;
                }
                return self.app(command).await;
            }
            _ => return,
        };
        let refused = |error: String| News::Sent {
            run,
            taken: false,
            error: Some(error),
        };
        let skill = match skill.map(|name| self.local.select_skill(&name)) {
            Some(Ok(skill)) => Some(skill),
            None => None,
            Some(Err(error)) => return self.say(refused(error.to_string())),
        };
        let files = match self.files(chat, files).await {
            Ok(files) => files,
            Err(error) => return self.say(refused(error)),
        };
        let went = match (chat, back) {
            (Some(chat), Some(back)) => match self.go_back(chat, back).await {
                Ok(went) => Some(went),
                Err(error) => return self.say(refused(error)),
            },
            _ => None,
        };
        let made = match chat {
            Some(chat) => Ok(chat),
            None => self.new_chat().await,
        };
        let chat = match made {
            Ok(made) => {
                if chat.is_none() {
                    self.say(News::Sending { run, chat: made });
                }
                made
            }
            Err(error) => return self.say(refused(error)),
        };
        if let Some(on) = worktree {
            // It has to stand before the message, which makes the worktree.
            let first = AppCommand::SetChatWorktree {
                session_id: chat,
                on,
            };
            if let Err(error) = self.local.dispatch(first).await {
                return self.say(refused(error.to_string()));
            }
        }
        if plan {
            // Were this lost, the message would start the work instead.
            let first = AppCommand::SetPlanFirst {
                session_id: chat,
                on: true,
            };
            if let Err(error) = self.local.dispatch(first).await {
                if let Some(went) = went {
                    self.go_forth(chat, went).await;
                }
                return self.say(refused(error.to_string()));
            }
        }
        let submit = || TaskSubmission {
            id: task,
            run_id: run,
            target: self.target(chat),
            prompt: prompt.clone(),
            skill: skill.clone(),
            answer_contract: None,
        };
        let mut started = self.submit(submit(), files.clone(), goal).await;
        let elsewhere = |result: &TaskSubmissionResult| {
            !result.admitted && matches!(result.result, Err(RuntimeError::SubmissionTargetChanged))
        };
        if matches!(&started, Ok(result) if elsewhere(result)) {
            // Another window or a phone had opened another chat.
            if let Err(error) = self
                .local
                .dispatch(AppCommand::SelectSession { session_id: chat })
                .await
            {
                if let Some(went) = went {
                    self.go_forth(chat, went).await;
                }
                return self.say(refused(error.to_string()));
            }
            started = self.submit(submit(), files, goal).await;
        }
        if let Some(went) = went {
            if matches!(&started, Ok(result) if !result.admitted) {
                self.go_forth(chat, went).await;
            } else {
                self.went(chat, went);
            }
        }
        match started {
            Ok(result) => self.say(ended(result)),
            Err(run) => {
                let desk = self.clone();
                runs.spawn(async move { desk.say(ended(run.await)) });
            }
        }
    }

    /// The runtime decides at the first step whether it takes a message, and in which
    /// chat. After that the run goes on beside the lane, and another chat can open.
    async fn submit(
        &self,
        task: TaskSubmission,
        files: Vec<FileAttachment>,
        goal: Option<GoalId>,
    ) -> Result<TaskSubmissionResult, Submission> {
        let local = self.local.clone();
        let mut run: Submission = Box::pin(async move {
            match goal {
                Some(goal) => local.submit_goal_entry_with_files(task, files, goal).await,
                None => local.submit_bound_task_with_files(task, files).await,
            }
        });
        let first = std::future::poll_fn(|cx| Poll::Ready(run.as_mut().poll(cx))).await;
        match first {
            Poll::Ready(result) => Ok(result),
            Poll::Pending => Err(run),
        }
    }

    /// The files that go with a message. Those of an earlier message are read from there.
    async fn files(
        &self,
        chat: Option<SessionId>,
        files: Vec<Attached>,
    ) -> Result<Vec<FileAttachment>, String> {
        let local = self.local.clone();
        let read = move || {
            let one = |file: Attached| match file.place {
                Place::Here(loaded) => Ok(loaded.file.clone()),
                Place::Stored(message, ordinal) => chat
                    .and_then(|chat| {
                        let stored = local.message_attachment_content(chat, message, ordinal);
                        stored.ok().flatten()
                    })
                    .map(stored_file)
                    .ok_or_else(|| tr!("{name} is not here any more", name = file.meta.name)),
            };
            files.into_iter().map(one).collect()
        };
        let read = tokio::task::spawn_blocking(read).await;
        read.unwrap_or_else(|error| Err(error.to_string()))
    }

    /// The runtime puts no chat away that is selected.
    async fn step_aside(&self, chat: SessionId) {
        let selected = self
            .local
            .workspace_snapshot()
            .is_ok_and(|snapshot| snapshot.active_session_id == Some(chat));
        if selected {
            // If this fails, putting the chat away says why.
            let _ = self.new_chat().await;
        }
    }

    /// Selects a chat nothing was written to, and makes one if there is none.
    async fn new_chat(&self) -> Result<SessionId, String> {
        let known = self
            .local
            .workspace_snapshot()
            .map_err(|error| error.to_string())?;
        let unused = known
            .sessions
            .iter()
            .find(|session| !session.archived && is_unused(&session.title));
        self.local
            .dispatch(unused.map_or(AppCommand::NewSession, |session| {
                AppCommand::SelectSession {
                    session_id: session.id,
                }
            }))
            .await
            .map_err(|error| error.to_string())?;
        self.local
            .workspace_snapshot()
            .map_err(|error| error.to_string())?
            .active_session_id
            .ok_or_else(|| "the new chat was not made".to_owned())
    }

    async fn beside(self: Arc<Self>, order: Order, turn: Option<Turn>) {
        match order {
            Order::App(command) => self.app(command).await,
            Order::Look { chat, what } => {
                let seen = self.local.look(chat, what.clone()).await;
                self.say(News::Seen {
                    chat,
                    seen: seen
                        .map(Box::new)
                        .map_err(|error| (Box::new(what), error.to_string())),
                });
            }
            Order::Steer {
                id,
                run,
                chat,
                text,
            } => {
                loop {
                    let sent = self.local.steer_active_run(SteeringSubmission {
                        id,
                        run_id: run,
                        target: self.target(chat),
                        text: text.clone(),
                    });
                    match sent {
                        Ok(_) => break,
                        // The run takes it when its step is over, or it ends.
                        Err(HostError::Runtime(RuntimeError::SteeringBusy(_))) => {
                            tokio::time::sleep(AGAIN).await;
                        }
                        Err(error) => {
                            self.say(News::NotSteered {
                                id,
                                why: error.to_string(),
                            });
                            break;
                        }
                    }
                }
            }
            Order::Older { chat, before } => {
                let local = self.local.clone();
                let page = tokio::task::spawn_blocking(move || {
                    local.conversation_page_before(chat, before)
                });
                if let Ok(Ok(page)) = page.await {
                    self.say(News::Older(Box::new(page)));
                }
            }
            Order::Output { chat, call } => {
                let text = self.local.command_output(chat, call).unwrap_or_default();
                self.say(News::Output { call, text });
            }
            Order::Read { id, raw } => {
                let read = tokio::task::spawn_blocking(move || read(&raw)).await;
                let read = read.unwrap_or_else(|error| Err(error.to_string()));
                self.say(News::Read { id, read });
            }
            Order::File {
                chat,
                message,
                ordinal,
            } => {
                let local = self.local.clone();
                let seen = tokio::task::spawn_blocking(move || {
                    let content = local.message_attachment_content(chat, message, ordinal);
                    content.ok().flatten().map(stored_seen)
                });
                self.say(News::File {
                    message,
                    ordinal,
                    seen: seen.await.ok().flatten(),
                });
            }
            Order::Job(job) => self.job(job, turn).await,
            Order::Send { .. }
            | Order::BringBack { .. }
            | Order::Goal(_)
            | Order::Project(_)
            | Order::Again => {}
        }
    }
}

/// Reads a file for the message box.
pub fn read(raw: &Raw) -> Result<Arc<Loaded>, String> {
    let loaded = match raw {
        Raw::File(path) => load_file(path),
        Raw::Copy(path) => {
            let loaded = load_file(path);
            let _ = std::fs::remove_file(path);
            if let Some(folder) = path.parent() {
                // Only when nothing else is in it.
                let _ = std::fs::remove_dir(folder);
            }
            loaded
        }
        Raw::Picture(bytes) => load_picture(bytes, &raw.name()),
    };
    loaded.map(Arc::new)
}

fn ended(result: TaskSubmissionResult) -> News {
    let error = result.result.err().map(|error| error.to_string());
    News::Sent {
        run: result.run_id,
        taken: result.admitted,
        error: if result.admitted {
            error
        } else {
            error.or_else(|| Some(CLOSED.to_owned()))
        },
    }
}
