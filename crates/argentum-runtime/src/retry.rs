// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::time::Duration;

use argentum_providers::{ProviderError, ProviderRetryClass};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Attempts for one provider request, the first included. The app and
/// `argentum chat` show each wait as "Retrying in 12s, attempt 2 of 6".
pub(crate) const MAX_ATTEMPTS: u8 = 6;
/// The longest wait the provider's Retry-After can ask for. A longer one is
/// not waited for: a rate-limit reset is offered to the owner instead.
pub(crate) const MAX_RETRY_AFTER: Duration = Duration::from_secs(120);
/// The waits of one request added together.
pub(crate) const MAX_TOTAL_WAIT: Duration = Duration::from_secs(300);
const INITIAL_DELAY: Duration = Duration::from_millis(500);
/// The longest backoff when the provider gave no Retry-After.
const MAX_BACKOFF: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitOutcome {
    Ready,
    Cancelled,
    Shutdown,
    Deadline,
}

pub(crate) fn class(error: &ProviderError) -> Option<ProviderRetryClass> {
    error.retry_class()
}

/// The reason the provider reports when its reply stream ends before the
/// response is complete.
pub(crate) const STREAM_ENDED_EARLY: &str = "provider stream ended before completion";

/// A reply stream that broke. Retried only when the response has not been
/// finished, because tool calls run only after their response completes.
pub(crate) fn stream_broke(error: &ProviderError) -> bool {
    match error {
        ProviderError::Stream | ProviderError::StreamSetup | ProviderError::Http(_) => true,
        ProviderError::InvalidResponse(reason) => reason == STREAM_ENDED_EARLY,
        _ => false,
    }
}

pub(crate) fn error_class(error: &ProviderError) -> Option<&'static str> {
    if matches!(error, ProviderError::ApiHttpStatus { .. }) {
        return Some("http_status");
    }
    if stream_broke(error) {
        return Some("stream_broken");
    }
    match error.retry_class()? {
        ProviderRetryClass::PreDispatchConnection => Some("pre_dispatch_connection"),
        ProviderRetryClass::TransientHttpStatus { .. } => Some("transient_http_status"),
    }
}

pub(crate) fn status(error: &ProviderError) -> Option<u16> {
    if let ProviderError::ApiHttpStatus { status, .. } = error {
        return Some(*status);
    }
    match error.retry_class()? {
        ProviderRetryClass::PreDispatchConnection => None,
        ProviderRetryClass::TransientHttpStatus { status, .. } => Some(status),
    }
}

pub(crate) fn planned_delay(
    run_id: Uuid,
    retry_number: u8,
    retry_after_ms: Option<u64>,
    waited: Duration,
) -> Option<Duration> {
    if retry_number == 0 {
        return None;
    }
    let exponent = u32::from(retry_number.saturating_sub(1)).min(4);
    let base_ms = INITIAL_DELAY.as_millis().saturating_mul(1_u128 << exponent);
    let jitter_ms = (run_id.as_u128() ^ u128::from(retry_number)) % 101;
    let fallback_ms = base_ms
        .saturating_add(jitter_ms)
        .min(MAX_BACKOFF.as_millis());
    let requested_ms = retry_after_ms.map(u128::from).unwrap_or(0);
    if requested_ms > MAX_RETRY_AFTER.as_millis() {
        return None;
    }
    let delay_ms = fallback_ms.max(requested_ms);
    let delay = Duration::from_millis(u64::try_from(delay_ms).ok()?);
    if delay > MAX_RETRY_AFTER || waited.checked_add(delay)? > MAX_TOTAL_WAIT {
        None
    } else {
        Some(delay)
    }
}

pub(crate) async fn wait(
    delay: Duration,
    cancellation: &CancellationToken,
    shutdown: &CancellationToken,
    deadline: Option<tokio::time::Instant>,
) -> WaitOutcome {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => WaitOutcome::Cancelled,
        _ = shutdown.cancelled() => WaitOutcome::Shutdown,
        _ = async {
            if let Some(deadline) = deadline {
                tokio::time::sleep_until(deadline).await;
            } else {
                std::future::pending::<()>().await;
            }
        } => WaitOutcome::Deadline,
        _ = &mut sleep => WaitOutcome::Ready,
    }
}

pub(crate) fn stop_reason(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::PreDispatchConnection | ProviderError::TransientHttpStatus { .. } => {
            "retry_exhausted_or_wait_bound"
        }
        _ => "non_retryable_error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_backoff_is_deterministic_and_finite() {
        let run = Uuid::from_u128(7);
        let first = planned_delay(run, 1, None, Duration::ZERO).unwrap();
        assert!(first >= INITIAL_DELAY && first <= MAX_BACKOFF);
        assert!(planned_delay(run, 1, Some(120_001), Duration::ZERO).is_none());
        assert_eq!(
            planned_delay(run, 1, Some(120_000), Duration::ZERO),
            Some(MAX_RETRY_AFTER)
        );
        assert_eq!(
            planned_delay(run, 1, Some(12_000), Duration::ZERO),
            Some(Duration::from_secs(12))
        );
        assert!(planned_delay(run, 2, None, MAX_TOTAL_WAIT).is_none());
        assert_eq!(Some(first), planned_delay(run, 1, None, Duration::ZERO));
    }

    #[test]
    fn non_retryable_http_status_keeps_safe_terminal_metadata() {
        let error = ProviderError::ApiHttpStatus {
            status: 400,
            safe_detail: String::new(),
        };
        assert_eq!(error_class(&error), Some("http_status"));
        assert_eq!(status(&error), Some(400));
        assert!(class(&error).is_none());
    }

    #[test]
    fn only_a_broken_reply_stream_counts_as_a_stream_break() {
        assert!(stream_broke(&ProviderError::Stream));
        assert!(stream_broke(&ProviderError::InvalidResponse(
            STREAM_ENDED_EARLY.into()
        )));
        assert!(!stream_broke(&ProviderError::Api("refused".into())));
        assert_eq!(error_class(&ProviderError::Stream), Some("stream_broken"));
        assert!(class(&ProviderError::Stream).is_none());
    }

    #[tokio::test]
    async fn cancellation_interrupts_backoff_before_the_deadline() {
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let outcome = wait(
            Duration::from_secs(5),
            &cancellation,
            &CancellationToken::new(),
            None,
        )
        .await;
        assert_eq!(outcome, WaitOutcome::Cancelled);
    }
}
