// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Settings > Devices: pairing this install with another on the local network.
//!
//! The exchange runs on its own thread. Both devices show the same six digits
//! and the owner confirms on each; only that confirmation saves the other
//! device. Being paired grants nothing by itself.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use argentum_cli::pairing::{self, reached_at, Attempt, PAIRING_PORT};
use argentum_devices::exchange::PairingOutcome;
use argentum_devices::DeviceIdentity;
use argentum_platform::SecretStore;
use argentum_store::Store;
use argentum_ui::{App, DeviceView, MainWindow, UiHandle};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

#[derive(Clone)]
pub struct DevicesContext {
    pub database: Option<PathBuf>,
    pub secrets: Arc<dyn SecretStore>,
    /// Present when paired devices may be offered control of this app.
    pub remote: Option<argentum_cli::remote_server::RemoteHost>,
}

pub fn connect(ui: &UiHandle, context: DevicesContext) {
    let app = ui.window().global::<App>();
    let pending: Arc<Mutex<Option<PairingOutcome>>> = Arc::default();
    let server = argentum_cli::remote_server::RemoteServer::default();

    {
        let context = context.clone();
        let weak = ui.weak_window();
        app.on_device_refresh(move || {
            if let Some(window) = weak.upgrade() {
                refresh(&window, &context);
            }
        });
    }
    {
        let context = context.clone();
        let weak = ui.weak_window();
        let pending = pending.clone();
        app.on_device_listen(move || {
            let address = reached_at(PAIRING_PORT);
            set_state(
                &weak,
                "waiting",
                "",
                &format!("Waiting up to two minutes. On the other device, connect to {address}."),
            );
            let (context, weak, pending) = (context.clone(), weak.clone(), pending.clone());
            std::thread::spawn(move || {
                let result = identity(&context)
                    .and_then(|identity| Attempt::default().wait(PAIRING_PORT, &identity));
                finish(&weak, &pending, result);
            });
        });
    }
    {
        let context = context.clone();
        let weak = ui.weak_window();
        let pending = pending.clone();
        app.on_device_connect(move |address| {
            set_state(
                &weak,
                "connecting",
                "",
                &format!("Connecting to {address}..."),
            );
            let (context, weak, pending) = (context.clone(), weak.clone(), pending.clone());
            let address = address.trim().to_owned();
            std::thread::spawn(move || {
                let result = identity(&context)
                    .and_then(|identity| Attempt::default().find(&address, &identity));
                finish(&weak, &pending, result);
            });
        });
    }
    {
        let context = context.clone();
        let weak = ui.weak_window();
        let pending = pending.clone();
        app.on_device_confirm(move |matched, name| {
            let Some(window) = weak.upgrade() else { return };
            let outcome = pending.lock().ok().and_then(|mut slot| slot.take());
            let app = window.global::<App>();
            app.set_device_pair_code(SharedString::default());
            app.set_device_pair_detail(SharedString::default());
            app.set_device_pair_state("idle".into());
            let (Some(outcome), true) = (outcome, matched) else {
                return;
            };
            let saved = open_store(&context).and_then(|store| {
                pairing::save(&store, &outcome, &name).map_err(|error| error.to_string())
            });
            if let Err(error) = saved {
                app.set_device_pair_state("error".into());
                app.set_device_pair_detail(error.into());
            }
            refresh(&window, &context);
        });
    }
    if let Some(remote) = context.remote.clone() {
        app.set_device_remote_available(true);
        let context = context.clone();
        let weak = ui.weak_window();
        let server = server.clone();
        app.on_device_set_remote(move |on| {
            let Some(window) = weak.upgrade() else { return };
            let app = window.global::<App>();
            if !on {
                server.stop();
                app.set_device_remote_on(false);
                app.set_device_remote_detail(SharedString::default());
                return;
            }
            let keys = open_store(&context)
                .and_then(|store| pairing::paired_keys(&store).map_err(|error| error.to_string()));
            match (keys, identity(&context)) {
                (Ok(keys), Ok(identity)) if !keys.is_empty() => {
                    match server.start(remote.clone(), identity, keys) {
                        Ok(port) => {
                            let address = reached_at(port);
                            app.set_device_remote_on(true);
                            app.set_device_remote_detail(
                                format!("On. Paired devices can connect to {address}.").into(),
                            );
                        }
                        Err(error) => {
                            app.set_device_remote_on(false);
                            app.set_device_remote_detail(
                                format!("Could not start: {error}").into(),
                            );
                        }
                    }
                }
                (Ok(_), Ok(_)) => {
                    app.set_device_remote_on(false);
                    app.set_device_remote_detail("Pair a device first.".into());
                }
                (Err(error), _) | (_, Err(error)) => {
                    app.set_device_remote_on(false);
                    app.set_device_remote_detail(format!("Could not start: {error}").into());
                }
            }
        });
    }
    {
        let weak = ui.weak_window();
        app.on_device_forget(move |fingerprint| {
            let Some(window) = weak.upgrade() else { return };
            if let Ok(store) = open_store(&context) {
                let _ = store.forget_paired_device(fingerprint.as_str());
                server.set_paired(pairing::paired_keys(&store).unwrap_or_default());
            }
            refresh(&window, &context);
        });
    }
}

fn refresh(window: &MainWindow, context: &DevicesContext) {
    let app = window.global::<App>();
    // Opening the page writes nothing; the key is made when pairing starts.
    match DeviceIdentity::load(context.secrets.as_ref()) {
        Ok(Some(identity)) => app.set_device_fingerprint(identity.fingerprint().into()),
        Ok(None) => app.set_device_fingerprint("Created when you first pair".into()),
        Err(error) => app.set_device_fingerprint(format!("Unavailable: {error}").into()),
    }
    // Read only, so showing the page never runs the schema check on the
    // interface thread.
    let devices = context
        .database
        .as_ref()
        .and_then(|path| Store::open_existing_read_only(path).ok())
        .and_then(|store| store.paired_devices().ok())
        .unwrap_or_default()
        .into_iter()
        .map(|device| DeviceView {
            name: device.name.into(),
            fingerprint: device.fingerprint.into(),
        })
        .collect::<Vec<_>>();
    app.set_devices(ModelRc::new(VecModel::from(devices)));
}

fn open_store(context: &DevicesContext) -> Result<Store, String> {
    match &context.database {
        Some(path) => Store::open(path).map_err(|error| error.to_string()),
        None => Err("This session keeps no database.".into()),
    }
}

fn identity(context: &DevicesContext) -> Result<DeviceIdentity, String> {
    DeviceIdentity::load_or_create(context.secrets.as_ref()).map_err(|error| error.to_string())
}

fn finish(
    weak: &slint::Weak<MainWindow>,
    pending: &Arc<Mutex<Option<PairingOutcome>>>,
    result: Result<PairingOutcome, String>,
) {
    match result {
        Ok(outcome) => {
            let code = outcome.comparison_code.clone();
            let detail = format!("Other device: {}", outcome.peer.fingerprint);
            if let Ok(mut slot) = pending.lock() {
                *slot = Some(outcome);
            }
            set_state(weak, "code", &code, &detail);
        }
        Err(error) => set_state(
            weak,
            "error",
            "",
            &format!("Pairing did not finish: {error}"),
        ),
    }
}

fn set_state(weak: &slint::Weak<MainWindow>, state: &str, code: &str, detail: &str) {
    let (weak, state, code, detail) = (
        weak.clone(),
        state.to_owned(),
        code.to_owned(),
        detail.to_owned(),
    );
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(window) = weak.upgrade() {
            let app = window.global::<App>();
            app.set_device_pair_state(state.into());
            app.set_device_pair_code(code.into());
            app.set_device_pair_detail(detail.into());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_platform::PlatformError;
    use argentum_security::SecretValue;
    use slint::Model;
    use std::{collections::HashMap, net::TcpListener};

    #[derive(Default)]
    struct MemorySecrets(Mutex<HashMap<String, String>>);

    impl SecretStore for MemorySecrets {
        fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(key)
                .map(|value| SecretValue::new(value.clone())))
        }
        fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
            self.0
                .lock()
                .unwrap()
                .insert(key.to_owned(), value.expose().to_owned());
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), PlatformError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    fn context(database: Option<PathBuf>) -> DevicesContext {
        DevicesContext {
            database,
            secrets: Arc::new(MemorySecrets::default()),
            remote: None,
        }
    }

    /// Two installs pair over loopback; both see the same six-digit code.
    fn pair(left: &DevicesContext, right: &DevicesContext) -> (PairingOutcome, PairingOutcome) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let accepting = {
            let right = right.clone();
            std::thread::spawn(move || {
                Attempt::default().wait_on(&listener, &identity(&right).unwrap())
            })
        };
        let initiator = Attempt::default()
            .find(&address, &identity(left).unwrap())
            .unwrap();
        (initiator, accepting.join().unwrap().unwrap())
    }

    #[test]
    #[cfg_attr(
        target_os = "macos",
        ignore = "Slint opens its event loop on the main thread on macOS; cargo test runs tests on worker threads"
    )]
    fn pairing_and_the_devices_page_work_without_the_network() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("argentum.db");
        let left = context(Some(database.clone()));
        let right = context(Some(directory.path().join("other.db")));

        let (mine, theirs) = pair(&left, &right);
        assert_eq!(mine.comparison_code, theirs.comparison_code);
        assert_eq!(mine.comparison_code.len(), 6);
        assert_ne!(mine.peer.fingerprint, theirs.peer.fingerprint);

        let ui = UiHandle::new().unwrap();
        connect(&ui, left.clone());
        let app = ui.window().global::<App>();
        app.invoke_device_refresh();
        assert_eq!(app.get_devices().row_count(), 0);
        let own = DeviceIdentity::load(left.secrets.as_ref())
            .unwrap()
            .unwrap();
        assert_eq!(app.get_device_fingerprint(), own.fingerprint());

        // Confirming with nothing pending, or a code that did not match, saves nothing.
        app.set_device_pair_state("code".into());
        app.invoke_device_confirm(true, "Phone".into());
        assert_eq!(app.get_device_pair_state(), "idle");
        app.invoke_device_confirm(false, "Phone".into());
        assert_eq!(app.get_devices().row_count(), 0);

        // A saved device is listed, then forgotten.
        pairing::save(&Store::open(&database).unwrap(), &mine, "Phone").unwrap();
        app.invoke_device_refresh();
        assert_eq!(app.get_devices().row_count(), 1);
        app.invoke_device_forget(mine.peer.fingerprint.clone().into());
        assert_eq!(app.get_devices().row_count(), 0);

        // A finished exchange is held for confirmation; a failed one is not.
        let pending: Arc<Mutex<Option<PairingOutcome>>> = Arc::default();
        finish(&ui.weak_window(), &pending, Err("closed".into()));
        assert!(pending.lock().unwrap().is_none());
        finish(&ui.weak_window(), &pending, Ok(mine));
        assert!(pending.lock().unwrap().is_some());

        // An install without a database lists nothing and says why.
        let memory = context(None);
        assert_eq!(
            open_store(&memory).unwrap_err(),
            "This session keeps no database."
        );
        connect(&ui, memory);
        app.invoke_device_refresh();
        assert_eq!(app.get_device_fingerprint(), "Created when you first pair");
        assert_eq!(app.get_devices().row_count(), 0);
    }
}
