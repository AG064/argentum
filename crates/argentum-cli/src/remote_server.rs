// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Serves a running app to paired devices while the owner allows it.
//!
//! Each connection must open a secure channel from a paired device. It then
//! becomes a second frontend for the app's runtime, limited to the commands
//! in [`crate::remote_app::allowed_remotely`]. Turning the setting off stops
//! accepting and closes every open connection. Forgetting a device closes its own.

use std::{
    collections::HashMap,
    net::{Shutdown, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
    thread::JoinHandle,
    time::Duration,
};

use argentum_devices::{channel::SecureChannel, DeviceIdentity};

use crate::{remote::bridge_channel, remote_app::serve_remote_client, InProcessClient};

/// The default port for remote sessions between paired devices.
pub const SESSION_PORT: u16 = 47_911;
const HANDSHAKE_WAIT: Duration = Duration::from_secs(15);
/// How long the end of accepting may go unnoticed.
const LOOK: Duration = Duration::from_millis(100);
/// How many connections may wait at once to say who they are.
const MAX_UNKNOWN: usize = 32;

type Key = [u8; 32];

/// What a connection needs from the running app.
#[derive(Clone)]
pub struct RemoteHost {
    pub client: InProcessClient,
    pub workspace: PathBuf,
    pub runtime: tokio::runtime::Handle,
}

struct Connection {
    stream: TcpStream,
    /// Who it is, once that is proven.
    peer: Option<Key>,
}

#[derive(Default)]
struct ServerState {
    stop: Option<Arc<AtomicBool>>,
    accepting: Option<JoinHandle<()>>,
    port: u16,
    paired: Vec<Key>,
    last: u64,
    connections: HashMap<u64, Connection>,
}

/// The on and off switch. Cloning shares the same server.
#[derive(Clone, Default)]
pub struct RemoteServer {
    state: Arc<Mutex<ServerState>>,
}

impl RemoteServer {
    fn state(&self) -> MutexGuard<'_, ServerState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts accepting paired devices, or keeps the running server. Returns the port.
    pub fn start(
        &self,
        host: RemoteHost,
        identity: DeviceIdentity,
        paired: Vec<Key>,
    ) -> Result<u16, String> {
        self.start_on(SESSION_PORT, host, identity, paired)
    }

    /// Like [`Self::start`] on a chosen port. 0 picks a free one.
    pub fn start_on(
        &self,
        port: u16,
        host: RemoteHost,
        identity: DeviceIdentity,
        paired: Vec<Key>,
    ) -> Result<u16, String> {
        let mut state = self.state();
        if state.stop.is_some() {
            return Ok(state.port);
        }
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        state.port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        state.paired = paired;
        let stop = Arc::new(AtomicBool::new(false));
        let server = self.clone();
        let stopped = Arc::clone(&stop);
        let identity = Arc::new(identity);
        let accepting = std::thread::Builder::new()
            .name("argentum-remote".into())
            .spawn(move || {
                while !stopped.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let Some(id) = server.add(&stream) else {
                                let _ = stream.shutdown(Shutdown::Both);
                                continue;
                            };
                            let (server, host, identity) =
                                (server.clone(), host.clone(), Arc::clone(&identity));
                            std::thread::spawn(move || {
                                server.serve(id, &stream, &host, &identity);
                                let _ = stream.shutdown(Shutdown::Both);
                                server.state().connections.remove(&id);
                            });
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(LOOK);
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        state.accepting = Some(accepting);
        state.stop = Some(stop);
        Ok(state.port)
    }

    /// Where paired devices connect, while they may.
    pub fn port(&self) -> Option<u16> {
        let state = self.state();
        state.stop.is_some().then_some(state.port)
    }

    /// Changes who may connect. A device that is no longer there is cut off at once.
    pub fn set_paired(&self, paired: Vec<Key>) {
        let mut state = self.state();
        state.connections.retain(|_, connection| {
            let stays = connection.peer.is_none_or(|peer| paired.contains(&peer));
            if !stays {
                let _ = connection.stream.shutdown(Shutdown::Both);
            }
            stays
        });
        state.paired = paired;
    }

    /// Stops accepting and closes every open connection.
    pub fn stop(&self) {
        let accepting = {
            let mut state = self.state();
            if let Some(stop) = state.stop.take() {
                stop.store(true, Ordering::SeqCst);
            }
            for (_, connection) in state.connections.drain() {
                let _ = connection.stream.shutdown(Shutdown::Both);
            }
            state.accepting.take()
        };
        // The port is free again when this returns.
        if let Some(accepting) = accepting {
            let _ = accepting.join();
        }
    }

    /// Keeps a connection, so that it can be closed. Not after the server stopped.
    fn add(&self, stream: &TcpStream) -> Option<u64> {
        let stream = stream.try_clone().ok()?;
        let mut state = self.state();
        state.stop.as_ref()?;
        // Nobody knows yet who these are. The oldest one makes room, so a stranger who
        // opens many and says nothing keeps no paired device out.
        let connections = &state.connections;
        let unknown = connections.iter().filter(|(_, one)| one.peer.is_none());
        let mut unknown: Vec<u64> = unknown.map(|(id, _)| *id).collect();
        if unknown.len() >= MAX_UNKNOWN {
            unknown.sort_unstable();
            if let Some(oldest) = state.connections.remove(&unknown[0]) {
                let _ = oldest.stream.shutdown(Shutdown::Both);
            }
        }
        state.last += 1;
        let id = state.last;
        state
            .connections
            .insert(id, Connection { stream, peer: None });
        Some(id)
    }

    /// Whether this connection may go on, now that it is known who it is. The device
    /// may have been forgotten, or the server stopped, in the meantime.
    fn admit(&self, id: u64, peer: Key) -> bool {
        let mut state = self.state();
        let known = state.stop.is_some() && state.paired.contains(&peer);
        match state.connections.get_mut(&id) {
            Some(connection) if known => {
                connection.peer = Some(peer);
                true
            }
            _ => false,
        }
    }

    fn serve(&self, id: u64, stream: &TcpStream, host: &RemoteHost, identity: &DeviceIdentity) {
        if stream.set_nonblocking(false).is_err()
            || stream.set_read_timeout(Some(HANDSHAKE_WAIT)).is_err()
        {
            return;
        }
        let (Ok(writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
            return;
        };
        // An unpaired device is refused here and learns nothing else.
        let Ok(channel) =
            SecureChannel::accept(reader, identity, |key| self.state().paired.contains(key))
        else {
            return;
        };
        if !self.admit(id, channel.peer()) || stream.set_read_timeout(None).is_err() {
            return;
        }
        let (sender, receiver) = channel.split(writer);
        if receiver.get_ref().set_read_timeout(None).is_err() {
            return;
        }
        let host = host.clone();
        let _ = host.runtime.clone().block_on(async move {
            let (read, write) = tokio::io::split(bridge_channel(receiver, sender));
            serve_remote_client(
                host.client,
                host.workspace,
                tokio::io::BufReader::new(read),
                write,
            )
            .await
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::RequestEnvelope;
    use crate::{CommandHost, HostConfig};
    use argentum_domain::AppCommand;
    use argentum_platform::{PlatformError, SecretStore};
    use argentum_security::SecretValue;
    use std::collections::HashMap;

    #[derive(Default)]
    struct MemoryStore(Mutex<HashMap<String, String>>);

    impl SecretStore for MemoryStore {
        fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(key)
                .cloned()
                .map(SecretValue::new))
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

    fn identity() -> DeviceIdentity {
        DeviceIdentity::load_or_create(&MemoryStore::default()).unwrap()
    }

    /// The other side hung up. It did not just say nothing for a while.
    fn assert_closed(mut receiver: argentum_devices::channel::ChannelReceiver<TcpStream>) {
        use std::io::ErrorKind::{TimedOut, WouldBlock};
        let closed = loop {
            if let Err(error) = receiver.receive() {
                break error;
            }
        };
        assert!(
            !matches!(closed, argentum_devices::channel::ChannelError::Io(ref error) if matches!(error.kind(), WouldBlock | TimedOut))
        );
    }

    /// A paired phone drives the app and an unpaired one is refused. Forgetting the
    /// phone closes its connection, and turning the setting off frees the port.
    #[test]
    fn paired_devices_drive_the_app_until_it_is_turned_off() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let host = runtime
            .block_on(CommandHost::start_composed(HostConfig::in_memory(
                workspace.path(),
            )))
            .unwrap();
        let (app, phone, stranger) = (identity(), identity(), identity());
        let phone_key = phone.public_key();
        let app_key = app.public_key();
        let server = RemoteServer::default();
        let port = server
            .start_on(
                0,
                RemoteHost {
                    client: host.client(),
                    workspace: workspace.path().to_path_buf(),
                    runtime: runtime.handle().clone(),
                },
                app,
                vec![phone_key],
            )
            .unwrap();

        let connect = |who: &DeviceIdentity| {
            let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            let writer = stream.try_clone().unwrap();
            SecureChannel::connect(stream.try_clone().unwrap(), who, |key| *key == app_key)
                .map(|channel| (stream, channel.split(writer)))
        };
        assert!(connect(&stranger).is_err());

        let (_stream, (mut sender, mut receiver)) = connect(&phone).unwrap();
        let request = serde_json::to_string(&RequestEnvelope::command(
            "list",
            AppCommand::ListSessions {
                query: String::new(),
                filter: Default::default(),
                limit: 20,
                cursor: None,
            },
        ))
        .unwrap();
        sender.send(format!("{request}\n").as_bytes()).unwrap();
        let mut received = String::new();
        while !received.contains("SessionListLoaded") {
            received.push_str(&String::from_utf8(receiver.receive().unwrap()).unwrap());
        }
        assert!(received.starts_with("{\"protocol_version\""));
        assert!(received.contains("\"type\":\"ready\""));

        // Many that say nothing neither keep a paired device out nor pile up.
        let silent: Vec<_> = (0..MAX_UNKNOWN + 8)
            .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
            .collect();
        let (again, _) = connect(&phone).unwrap();
        let unknown = {
            let state = server.state();
            let all = state.connections.values();
            all.filter(|one| one.peer.is_none()).count()
        };
        assert!(unknown <= MAX_UNKNOWN, "{unknown}");
        drop((silent, again));

        // Forgotten, it is cut off at once and cannot come back.
        server.set_paired(Vec::new());
        assert_closed(receiver);
        assert!(connect(&phone).is_err());

        server.set_paired(vec![phone_key]);
        let (_stream, (_, receiver)) = connect(&phone).unwrap();
        assert_eq!(server.port(), Some(port));
        server.stop();
        assert_eq!(server.port(), None);
        assert_closed(receiver);
        TcpListener::bind(("0.0.0.0", port)).unwrap();
        drop(host);
    }
}
