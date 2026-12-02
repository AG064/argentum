// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Optional local document artifacts. No account connection, automatic process,
//! generic shell, network fetch, or model-authored verification authority.

pub mod artifact;
pub mod layout;
pub mod markdown;
pub mod server;
pub mod verify;

use sha2::{Digest, Sha256};

pub fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("artifact contract: {0}")]
    Contract(&'static str),
    #[error("artifact input, output or private worker is unavailable")]
    Io,
    #[error("artifact operation was cancelled and owned work drained")]
    Cancelled,
}
pub type Result<T> = std::result::Result<T, ArtifactError>;

#[cfg(test)]
mod tests {
    use super::sha256;

    #[test]
    fn sha256_pins_known_digests() {
        // FIPS 180-4 test vectors: the empty message and "abc".
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
