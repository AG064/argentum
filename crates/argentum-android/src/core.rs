// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the app in Kotlin calls. The core starts once for the process.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use argentum_cli::HostConfig;
use argentum_host::{voice::Computer, Given, Host, Source, Starts};
use argentum_phone::{Act, Pictures, Screen};
use argentum_platform::{
    android_app_private_workspace_for_app, AndroidApp, AndroidSecretStore, AppPaths,
};
use argentum_view::desk::{News, Order};
use jni::errors::LogErrorAndDefault;
use jni::objects::{JByteArray, JClass, JObject, JString};
use jni::EnvUnowned;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::bridge::Bridge;
use crate::folders;

struct Running {
    acts: UnboundedSender<Act>,
    pictures: Pictures,
    bridge: Bridge,
}

static RUNNING: OnceLock<Running> = OnceLock::new();

/// The screen, and what the core asks of it that needs no screen.
struct Shown {
    bridge: Bridge,
    acts: UnboundedSender<Act>,
    own: PathBuf,
}

impl Screen for Shown {
    fn show(&self, part: &'static str, json: &str) {
        if part == "want" && json == r#"{"kind":"own-folder"}"# {
            let path = self.own.clone();
            let _ = self.acts.send(Act::Folder { path, skill: false });
            return;
        }
        self.bridge.show(part, json);
    }
}

/// The app's own folder. Its real path, as the projects of the runtime have it.
fn own_folder(app: &AndroidApp) -> PathBuf {
    match android_app_private_workspace_for_app(app) {
        Ok(validated) => validated.workspace().to_path_buf(),
        Err(error) => {
            // Starting tells the owner that it does not work.
            eprintln!("The folder of the app cannot be used: {error}");
            app.files().join("workspace")
        }
    }
}

fn starts(bridge: Bridge) -> Starts {
    Box::new(move |folder| {
        let app = &bridge.0;
        let own = android_app_private_workspace_for_app(app).map_err(|error| {
            eprintln!("The folder of the app cannot be used: {error}");
            tr!("Android does not give Argentum its own folder. Restart the phone and try again.")
                .to_owned()
        })?;
        let own = if folder == own.workspace() {
            own
        } else {
            let shared = folders::open(folder, bridge.access(), bridge.storage().as_deref())?;
            own.with_shared_workspace(shared)
        };
        let secrets = Arc::new(AndroidSecretStore::new(app.clone()));
        HostConfig::discover_with_validated_app_paths(own, secrets).map_err(|error| {
            eprintln!("The host cannot be set up: {error}");
            tr!("The saved data could not be read. Nothing was changed.").to_owned()
        })
    })
}

/// Keeps which folder was open last. The app's own one is what is opened without a word.
fn remember(bridge: &Bridge, paths: &AppPaths, own: &Path, folder: &Path) {
    let kept = if folder == own {
        paths.clear_shared_workspace_choice()
    } else {
        folders::open(folder, bridge.access(), bridge.storage().as_deref())
            .is_ok_and(|shared| paths.save_shared_workspace_choice(&shared).is_ok())
    };
    if !kept {
        eprintln!("The project is open, but it is not remembered");
    }
}

fn start(app: AndroidApp) {
    let (acts, from_screen) = unbounded_channel();
    let bridge = Bridge(app.clone());
    let pictures = Pictures::default();
    let running = Running {
        acts: acts.clone(),
        pictures: pictures.clone(),
        bridge: bridge.clone(),
    };
    if RUNNING.set(running).is_err() {
        return;
    }
    crate::log::connect();
    std::panic::set_hook(Box::new(|info| {
        let trace = std::backtrace::Backtrace::force_capture();
        eprintln!("argentum panicked: {info}\n{trace}");
    }));
    argentum_speech::phone::connect(Arc::new(bridge.clone()));
    argentum_extensions::phone::connect(Arc::new(bridge.clone()));

    let own = own_folder(&app);
    #[cfg(feature = "sample")]
    {
        let (orders, news) = crate::sample::start();
        let screen = Box::new(Shown { bridge, acts, own });
        run(screen, orders, news, from_screen, pictures, || {});
    }
    #[cfg(not(feature = "sample"))]
    start_host(bridge, acts, own, from_screen, pictures);
}

/// The runtime of Argentum, with the folder that was open last.
#[cfg(not(feature = "sample"))]
fn start_host(
    bridge: Bridge,
    acts: UnboundedSender<Act>,
    own: PathBuf,
    from_screen: UnboundedReceiver<Act>,
    pictures: Pictures,
) {
    let app = &bridge.0;
    let paths = AppPaths::from_data_dir(app.files());
    let first = paths
        .load_shared_workspace_choice()
        .unwrap_or_else(|| own.clone());
    let browser = bridge.clone();
    let (keeper, kept, own_too) = (bridge.clone(), paths.clone(), own.clone());
    let (host, news) = Host::start(Source::Given(Given {
        config: starts(bridge.clone()),
        first: Some(first),
        data: Some(paths.data_dir),
        speech: Arc::new(Computer),
        remember: Box::new(move |folder| remember(&keeper, &kept, &own_too, folder)),
        opens: Arc::new(move |page| browser.open(page)),
    }));
    let screen = Box::new(Shown { bridge, acts, own });
    let orders = host.orders();
    run(screen, orders, news, from_screen, pictures, || {
        host.close();
    });
}

/// Runs the core on a thread of its own until the app ends.
fn run(
    screen: Box<Shown>,
    orders: UnboundedSender<Order>,
    news: UnboundedReceiver<News>,
    from_screen: UnboundedReceiver<Act>,
    pictures: Pictures,
    closes: impl FnOnce() + Send + 'static,
) {
    let core = move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build();
        match runtime {
            Ok(runtime) => {
                runtime.block_on(argentum_phone::run(
                    screen,
                    orders,
                    news,
                    from_screen,
                    pictures,
                ));
            }
            Err(error) => eprintln!("The core cannot start: {error}"),
        }
        closes();
    };
    if let Err(error) = std::thread::Builder::new()
        .name("argentum-core".into())
        // Pages are built from many small functions that call each other.
        .stack_size(8 * 1024 * 1024)
        .spawn(core)
    {
        eprintln!("The core cannot start: {error}");
    }
}

/// Starts the core. A second call does nothing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_argentum_Core_start<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
    bridge: JObject<'caller>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        if RUNNING.get().is_none() {
            start(AndroidApp::new(env, &context, &bridge)?);
        }
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

/// Something was done on the screen.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_argentum_Core_act<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    json: JString<'caller>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let json = json.try_to_string(env)?;
        match serde_json::from_str(&json) {
            Ok(act) => {
                if let Some(running) = RUNNING.get() {
                    let _ = running.acts.send(act);
                }
            }
            // The act may hold a key that was typed, so it is not written down.
            Err(_) => eprintln!("The screen sent something that is no act"),
        }
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

/// The bytes of a picture that is on screen, or nothing.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_argentum_Core_picture<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    name: JString<'caller>,
) -> JByteArray<'caller> {
    env.with_env(|env| -> jni::errors::Result<_> {
        let name = name.try_to_string(env)?;
        let found = RUNNING.get().and_then(|running| {
            let pictures = running.pictures.lock().ok()?;
            pictures.get(&name).cloned()
        });
        match found {
            Some(bytes) => env.byte_array_from_slice(&bytes),
            None => Ok(JByteArray::null()),
        }
    })
    .resolve::<LogErrorAndDefault>()
}

/// A folder was chosen in the picker of the system.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_argentum_Core_folder<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    authority: JString<'caller>,
    tree: JString<'caller>,
    skill: jni::sys::jboolean,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let (authority, tree) = (authority.try_to_string(env)?, tree.try_to_string(env)?);
        let Some(running) = RUNNING.get() else {
            return Ok(());
        };
        let root = running.bridge.storage();
        let act = match folders::chosen(&authority, &tree, root.as_deref()) {
            Ok(path) => Act::Folder { path, skill },
            Err(text) => Act::Told { text },
        };
        let _ = running.acts.send(act);
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

/// The owner pressed Stop on the sign over another app.
///
/// # Safety
///
/// Only the JVM may call this, on a thread attached to it. The pointers are not read here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_argentum_bridge_ArgentumPhoneUse_nativeOnStop(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    argentum_extensions::phone::stop_by_owner();
}
