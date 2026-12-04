// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Gzip for large chat request bodies.
//!
//! A body is compressed only when all of these hold: it is at least
//! [`MIN_COMPRESSED_BODY_BYTES`], the endpoint host is on
//! [`GZIP_REQUEST_HOSTS`], and the endpoint has not already refused a
//! compressed body in this process. Every other request is sent unchanged.
//! Bodies and keys are never logged here.

use std::collections::HashSet;
use std::io::Write;
use std::sync::{Mutex, MutexGuard, OnceLock};

use flate2::write::GzEncoder;
use flate2::Compression;
use reqwest::StatusCode;
use url::Url;

use futures_util::StreamExt;

use crate::sse::{EventItem, EventStream};

/// Bodies smaller than this are sent as they are.
pub(crate) const MIN_COMPRESSED_BODY_BYTES: usize = 32 * 1024;

/// Hosts whose public API documents gzip request bodies. Add a host only
/// after its documentation says it accepts `Content-Encoding: gzip`.
pub(crate) const GZIP_REQUEST_HOSTS: &[&str] = &["api.cerebras.ai", "api.deepinfra.com"];

static REFUSED_ENDPOINTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn refused_endpoints() -> MutexGuard<'static, HashSet<String>> {
    REFUSED_ENDPOINTS
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether the endpoint is on the allowlist and has not refused gzip yet.
pub(crate) fn may_gzip_request(endpoint: &Url, body_len: usize) -> bool {
    body_len >= MIN_COMPRESSED_BODY_BYTES
        && endpoint.scheme() == "https"
        && endpoint
            .host_str()
            .is_some_and(|host| GZIP_REQUEST_HOSTS.contains(&host))
        && !refused_endpoints().contains(endpoint.as_str())
}

/// Gzip-encodes `body`. Returns `None` when encoding fails, so the caller
/// sends the body unchanged.
pub(crate) fn gzip(body: &[u8]) -> Option<Vec<u8>> {
    let mut encoder = GzEncoder::new(
        Vec::with_capacity(body.len() / 4 + 64),
        Compression::default(),
    );
    encoder.write_all(body).ok()?;
    encoder.finish().ok()
}

/// Whether the first event of a reply refuses the compressed body. A 415 is
/// a refusal of the encoding. A 400 is how a host that ignores
/// `Content-Encoding` usually answers, because it reads gzip bytes as broken
/// JSON. The response body is not read or logged.
pub(crate) fn is_encoding_refusal(first: Option<&EventItem>) -> bool {
    matches!(
        first,
        Some(Err(error))
            if matches!(
                error.as_ref(),
                reqwest_eventsource::Error::InvalidStatusCode(status, _)
                    if *status == StatusCode::UNSUPPORTED_MEDIA_TYPE
                        || *status == StatusCode::BAD_REQUEST
            )
    )
}

/// The next event of `source`, taking a first event that was already read.
pub(crate) async fn next_event(
    pending: &mut Option<EventItem>,
    source: &mut EventStream,
) -> Option<EventItem> {
    match pending.take() {
        Some(event) => Some(event),
        None => source.next().await,
    }
}

/// Remembers that `endpoint` refused gzip, for the rest of the process.
pub(crate) fn remember_refusal(endpoint: &Url) {
    refused_endpoints().insert(endpoint.as_str().to_owned());
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use flate2::read::GzDecoder;

    use super::*;

    fn cerebras(path: &str) -> Url {
        Url::parse(&format!("https://api.cerebras.ai/{path}")).unwrap()
    }

    #[test]
    fn bodies_below_the_threshold_are_not_compressed() {
        let endpoint = cerebras("v1/threshold/");
        assert!(!may_gzip_request(&endpoint, MIN_COMPRESSED_BODY_BYTES - 1));
        assert!(may_gzip_request(&endpoint, MIN_COMPRESSED_BODY_BYTES));
    }

    #[test]
    fn only_allowlisted_https_hosts_are_compressed() {
        let size = MIN_COMPRESSED_BODY_BYTES * 2;
        assert!(may_gzip_request(&cerebras("v1/allow/"), size));
        let deepinfra = Url::parse("https://api.deepinfra.com/v1/openai/").unwrap();
        assert!(may_gzip_request(&deepinfra, size));
        for other in [
            "https://api.openai.com/v1/",
            "https://api.anthropic.com/v1/",
            "https://evil.example.com/api.cerebras.ai/",
            "http://api.cerebras.ai/v1/",
            "http://127.0.0.1:8080/v1/",
        ] {
            let url = Url::parse(other).unwrap();
            assert!(!may_gzip_request(&url, size), "{other} must stay plain");
        }
    }

    #[test]
    fn a_refused_endpoint_is_not_compressed_again() {
        let endpoint = cerebras("v1/refused-for-test/");
        let size = MIN_COMPRESSED_BODY_BYTES;
        assert!(may_gzip_request(&endpoint, size));
        remember_refusal(&endpoint);
        assert!(!may_gzip_request(&endpoint, size));
        assert!(may_gzip_request(&cerebras("v1/other-route/"), size));
    }

    #[test]
    fn gzip_round_trip_is_byte_for_byte() {
        let original: Vec<u8> = (0..200_000u32)
            .map(|index| (index % 251) as u8)
            .chain(b"{\"model\":\"x\",\"messages\":[]}".iter().copied())
            .collect();
        let encoded = gzip(&original).expect("gzip encodes");
        assert!(encoded.len() < original.len());
        let mut decoded = Vec::new();
        GzDecoder::new(encoded.as_slice())
            .read_to_end(&mut decoded)
            .expect("gzip decodes");
        assert_eq!(decoded, original);
    }

    #[test]
    fn no_pending_event_is_not_a_refusal() {
        assert!(!is_encoding_refusal(None));
    }
}
