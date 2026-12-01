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
    let messages = response.bytes_stream().eventsource().map(|item| {
        item.map(Event::Message)
            .map_err(|error| Box::new(Error::from(error)))
    });
    stream::once(async { Ok(Event::Open) })
        .chain(messages)
        .chain(stream::once(async { Err(Box::new(Error::StreamEnded)) }))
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
