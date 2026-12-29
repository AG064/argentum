// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The server-sent event stream of a provider reply.
//!
//! This takes the place of `reqwest_eventsource::EventSource`, which drops
//! the reply's headers once the stream opens. The headers are needed for the
//! provider's rate limits, so the request is sent here and its headers are
//! recorded before any event is read. The items match what `EventSource`
//! yields, so the callers' handling of open, message, status and end is
//! unchanged, and the stream never reconnects.

use std::pin::Pin;

use bytes::Bytes;
use eventsource_stream::Eventsource;
use futures_util::stream::{self, BoxStream, Stream, StreamExt};
use reqwest::header::ACCEPT;
use reqwest::{RequestBuilder, Response};
use reqwest_eventsource::{Error, Event};
use url::Url;

use crate::rate_limits;

/// One item of a provider's event stream. The error is boxed: the transport
/// error holds the whole response, which is too large to return by value.
pub(crate) type EventItem = Result<Event, Box<Error>>;

/// A provider's event stream, opened with the request already sent.
pub(crate) struct EventStream {
    inner: Pin<Box<dyn Stream<Item = EventItem> + Send>>,
}

impl EventStream {
    /// Sends the request and returns its events. The reply's rate-limit
    /// headers are recorded for `endpoint` first, including on a failed
    /// status. A failed status is the first item, as
    /// `Error::InvalidStatusCode` with the response, and a transport failure
    /// is the first item as `Error::Transport`.
    pub(crate) fn open(request: RequestBuilder, endpoint: Url) -> Self {
        let opening = async move {
            let response = match request.header(ACCEPT, "text/event-stream").send().await {
                Ok(response) => response,
                Err(error) => {
                    return stream::once(async move { Err(Box::new(Error::Transport(error))) })
                        .boxed();
                }
            };
            rate_limits::record_reply_headers(&endpoint, response.headers());
            events_of(response)
        };
        Self {
            inner: stream::once(opening).flatten().boxed(),
        }
    }
}

/// The events of a sent reply: a status failure, or open, then messages, then
/// the end marker that `EventSource` also yields.
fn events_of(response: Response) -> BoxStream<'static, EventItem> {
    let status = response.status();
    if !status.is_success() {
        return stream::once(
            async move { Err(Box::new(Error::InvalidStatusCode(status, response))) },
        )
        .boxed();
    }
    let messages = without_marks(response.bytes_stream())
        .eventsource()
        .map(|item| {
            item.map(Event::Message)
                .map_err(|error| Box::new(Error::from(error)))
        });
    stream::once(async { Ok(Event::Open) })
        .chain(messages)
        .chain(stream::once(async { Err(Box::new(Error::StreamEnded)) }))
        .boxed()
}

/// The UTF-8 byte order mark.
const MARK: &[u8] = b"\xEF\xBB\xBF";

/// Leaves out byte order marks at the start of a reply. The format allows one there,
/// but the parser behind this panics at it (RUSTSEC-2026-0733), and a provider could
/// stop a run that way.
fn without_marks<E: Send + 'static>(
    bytes: impl Stream<Item = Result<Bytes, E>> + Send + 'static,
) -> BoxStream<'static, Result<Bytes, E>> {
    // What may still become a mark. There is none once the reply has begun.
    let start = Some(Vec::new());
    stream::unfold(
        (bytes.boxed(), start),
        |(mut bytes, mut start)| async move {
            while let Some(held) = start.as_mut() {
                match bytes.next().await {
                    Some(Ok(chunk)) => {
                        held.extend_from_slice(&chunk);
                        let mut rest = held.as_slice();
                        while let Some(after) = rest.strip_prefix(MARK) {
                            rest = after;
                        }
                        if MARK.starts_with(rest) {
                            *held = rest.to_vec();
                        } else {
                            let rest = Bytes::copy_from_slice(rest);
                            return Some((Ok(rest), (bytes, None)));
                        }
                    }
                    Some(Err(error)) => return Some((Err(error), (bytes, start))),
                    None => {
                        let held = start.take().filter(|held| !held.is_empty())?;
                        return Some((Ok(held.into()), (bytes, None)));
                    }
                }
            }
            let item = bytes.next().await?;
            Some((item, (bytes, None)))
        },
    )
    .boxed()
}

impl EventStream {
    /// Stops reading the reply. The connection is dropped with the stream.
    pub(crate) fn close(&mut self) {
        self.inner = stream::empty().boxed();
    }
}

impl Stream for EventStream {
    type Item = EventItem;

    fn poll_next(
        mut self: Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(context)
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    fn cut(reply: &[u8], size: usize) -> impl Stream<Item = Result<Bytes, Infallible>> {
        let parts: Vec<_> = reply
            .chunks(size)
            .map(|part| Ok(Bytes::copy_from_slice(part)))
            .collect();
        stream::iter(parts)
    }

    /// A reply may start with a byte order mark, and a provider can send several. None of
    /// them may stop the run, however the reply is cut into parts.
    #[tokio::test]
    async fn a_reply_may_start_with_byte_order_marks() {
        for marks in 0..4 {
            let mut reply = MARK.repeat(marks);
            reply.extend_from_slice("data: one \u{feff} two\n\ndata: three\n\n".as_bytes());
            for size in 1..=reply.len() {
                let events: Vec<_> = without_marks(cut(&reply, size))
                    .eventsource()
                    .map(|event| event.expect("an event").data)
                    .collect()
                    .await;
                assert_eq!(
                    events,
                    ["one \u{feff} two", "three"],
                    "{marks} marks, parts of {size}"
                );
            }
        }
    }

    #[tokio::test]
    async fn an_unfinished_mark_is_passed_on() {
        for (reply, rest) in [
            (&b"\xEF\xBB"[..], &b"\xEF\xBB"[..]),
            (b"\xEF\xBB\xBF\xEF", b"\xEF"),
            (b"\xEF\xBB\xBF", b""),
            (b"", b""),
            (b"\xEF\xBBdata", b"\xEF\xBBdata"),
        ] {
            for size in 1..=4 {
                let parts: Vec<_> = without_marks(cut(reply, size)).collect().await;
                let whole: Vec<u8> = parts
                    .into_iter()
                    .flat_map(|part| part.expect("bytes").to_vec())
                    .collect();
                assert_eq!(whole, rest, "{reply:?} in parts of {size}");
            }
        }
    }
}
