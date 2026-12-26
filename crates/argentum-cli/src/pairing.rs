// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Pairing this install with another on the local network, for every surface.
//!
//! Both devices show the same six digits and the owner confirms on each. Only that
//! confirmation saves the other device. Being paired grants nothing by itself.

use std::{
    io::{ErrorKind, Read, Write},
    net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use argentum_devices::{
    exchange::{exchange, PairingOutcome},
    DeviceIdentity,
};
use argentum_store::{PairedDeviceRecord, Store, StoreError};

pub const PAIRING_PORT: u16 = 47_910;
pub const PAIRING_WAIT: Duration = Duration::from_secs(120);
const ANSWER_WAIT: Duration = Duration::from_secs(15);
const LOOK_AGAIN: Duration = Duration::from_millis(50);
const LEFT: &str = "Pairing was stopped.";

/// One try to pair, which can be left while it waits.
#[derive(Default)]
pub struct Attempt {
    left: AtomicBool,
}

impl Attempt {
    /// Ends the waiting. Nothing is saved.
    pub fn leave(&self) {
        self.left.store(true, Ordering::SeqCst);
    }

    fn is_left(&self) -> bool {
        self.left.load(Ordering::SeqCst)
    }

    /// Waits for the other device to connect, and exchanges keys with it.
    pub fn wait(&self, port: u16, identity: &DeviceIdentity) -> Result<PairingOutcome, String> {
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|error| error.to_string())?;
        self.wait_on(&listener, identity)
    }

    /// Like [`Self::wait`] on a port that is open already.
    pub fn wait_on(
        &self,
        listener: &TcpListener,
        identity: &DeviceIdentity,
    ) -> Result<PairingOutcome, String> {
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let deadline = Instant::now() + PAIRING_WAIT;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if self.is_left() {
                        return Err(LEFT.into());
                    }
                    if Instant::now() >= deadline {
                        return Err("No device connected within two minutes.".into());
                    }
                    std::thread::sleep(LOOK_AGAIN);
                }
                Err(error) => return Err(error.to_string()),
            }
        };
        self.run(stream, identity, false)
    }

    /// Connects to a device that waits, and exchanges keys with it. The port may be
    /// left out.
    pub fn find(&self, address: &str, identity: &DeviceIdentity) -> Result<PairingOutcome, String> {
        let address = address.trim();
        let unknown = || format!("{address} is not an address.");
        let with_port = if address.contains(':') {
            address.to_owned()
        } else {
            format!("{address}:{PAIRING_PORT}")
        };
        let resolved = with_port
            .to_socket_addrs()
            .map_err(|_| unknown())?
            .next()
            .ok_or_else(unknown)?;
        let stream = TcpStream::connect_timeout(&resolved, ANSWER_WAIT)
            .map_err(|error| error.to_string())?;
        self.run(stream, identity, true)
    }

    fn run(
        &self,
        stream: TcpStream,
        identity: &DeviceIdentity,
        initiator: bool,
    ) -> Result<PairingOutcome, String> {
        stream
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let line = Line {
            stream,
            attempt: self,
            until: Instant::now() + PAIRING_WAIT,
        };
        let result = exchange(line, identity, initiator);
        if self.is_left() {
            return Err(LEFT.into());
        }
        result.map_err(|error| error.to_string())
    }
}

/// A connection whose waiting ends when the attempt is left. Closing it from another
/// thread would not do, because Windows keeps a read that has begun.
struct Line<'a> {
    stream: TcpStream,
    attempt: &'a Attempt,
    until: Instant,
}

impl Line<'_> {
    fn patiently<T>(
        &mut self,
        mut step: impl FnMut(&mut TcpStream) -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        loop {
            match step(&mut self.stream) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if self.attempt.is_left() {
                        return Err(std::io::Error::other(LEFT));
                    }
                    if Instant::now() >= self.until {
                        return Err(ErrorKind::TimedOut.into());
                    }
                    std::thread::sleep(LOOK_AGAIN);
                }
                done => return done,
            }
        }
    }
}

impl Read for Line<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.patiently(|stream| stream.read(buffer))
    }
}

impl Write for Line<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.patiently(|stream| stream.write(bytes))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

/// What is kept of the other device once the owner saw the same digits on both.
pub fn record(outcome: &PairingOutcome, name: &str) -> PairedDeviceRecord {
    let name = name.trim();
    PairedDeviceRecord {
        public_key: outcome
            .peer
            .public_key
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        fingerprint: outcome.peer.fingerprint.clone(),
        name: if name.is_empty() {
            "Paired device".to_owned()
        } else {
            name.to_owned()
        },
        paired_at: argentum_domain::now().unix_timestamp(),
    }
}

/// Saves the other device where no runtime has the data open.
pub fn save(store: &Store, outcome: &PairingOutcome, name: &str) -> Result<(), StoreError> {
    store.save_paired_device(&record(outcome, name))
}

/// The public keys of the paired devices.
pub fn paired_keys(store: &Store) -> Result<Vec<[u8; 32]>, StoreError> {
    Ok(keys(&store.paired_devices()?))
}

pub fn keys(devices: &[PairedDeviceRecord]) -> Vec<[u8; 32]> {
    let keys = devices.iter();
    keys.filter_map(|device| decode_key(&device.public_key))
        .collect()
}

/// A stored public key, 64 hex digits, as bytes.
pub fn decode_key(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    (0..64)
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).ok())
        .collect::<Option<Vec<u8>>>()?
        .try_into()
        .ok()
}

/// The address other devices on this network would use, with this port. Connecting a
/// UDP socket sends nothing. It only picks the outgoing interface.
pub fn reached_at(port: u16) -> String {
    let address = || -> Option<IpAddr> {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    address().map_or_else(|| format!("port {port}"), |ip| format!("{ip}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_platform::{PlatformError, SecretStore};
    use argentum_security::SecretValue;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    #[derive(Default)]
    struct MemoryStore(Mutex<HashMap<String, String>>);

    impl SecretStore for MemoryStore {
        fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
            let kept = self.0.lock().unwrap().get(key).cloned();
            Ok(kept.map(SecretValue::new))
        }
        fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
            let value = value.expose().to_owned();
            self.0.lock().unwrap().insert(key.to_owned(), value);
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

    #[test]
    fn stored_keys_decode_only_when_well_formed() {
        assert_eq!(decode_key(&"0f".repeat(32)), Some([0x0f; 32]));
        assert_eq!(decode_key("0f"), None);
        assert_eq!(decode_key(&"zz".repeat(32)), None);
    }

    #[test]
    fn two_devices_see_the_same_number_and_only_a_yes_saves() {
        let (here, there) = (identity(), identity());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let waiting =
            std::thread::spawn(move || Attempt::default().wait_on(&listener, &here).unwrap());
        let found = Attempt::default().find(&address, &there).unwrap();
        let waited = waiting.join().unwrap();
        assert_eq!(found.comparison_code, waited.comparison_code);

        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().join("argentum.db")).unwrap();
        assert!(paired_keys(&store).unwrap().is_empty());
        save(&store, &found, "  ").unwrap();
        assert_eq!(paired_keys(&store).unwrap(), [found.peer.public_key]);
        assert_eq!(store.paired_devices().unwrap()[0].name, "Paired device");
    }

    #[test]
    fn what_is_not_an_address_is_said_to_be_none() {
        let refused = Attempt::default().find(" no address ", &identity());
        assert_eq!(refused.unwrap_err(), "no address is not an address.");
    }

    #[test]
    fn waiting_ends_when_it_is_left() {
        let attempt = Arc::new(Attempt::default());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let waiting = std::thread::spawn({
            let attempt = attempt.clone();
            move || attempt.wait_on(&listener, &identity())
        });
        std::thread::sleep(Duration::from_millis(50));
        attempt.leave();
        assert_eq!(waiting.join().unwrap().unwrap_err(), LEFT);
    }

    /// A device that connects and then says nothing must not hold the window.
    #[test]
    fn a_silent_device_can_be_left() {
        let attempt = Arc::new(Attempt::default());
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let waiting = std::thread::spawn({
            let attempt = attempt.clone();
            move || attempt.wait_on(&listener, &identity())
        });
        let _silent = TcpStream::connect(address).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        attempt.leave();
        let left = Instant::now();
        assert_eq!(waiting.join().unwrap().unwrap_err(), LEFT);
        assert!(left.elapsed() < Duration::from_secs(5));
    }
}
