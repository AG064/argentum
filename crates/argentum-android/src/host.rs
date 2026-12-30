// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Starts the runtime of Argentum in the app's own folder, or in one the owner shared.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use argentum_cli::HostConfig;
use argentum_host::{voice::Computer, Given, Host, Source, Starts};
use argentum_phone::{Act, Pictures};
use argentum_platform::{android_app_private_workspace_for_app, AndroidSecretStore, AppPaths};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::bridge::Bridge;
use crate::core::{run, Shown};
use crate::folders;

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

/// The runtime of Argentum, with the folder that was open last.
pub fn start(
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
