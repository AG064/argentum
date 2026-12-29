// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Messages of the Language Server Protocol: JSON behind a header with its length.

use std::io;

use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MAX_HEADER_BYTES: u64 = 8 * 1024;
/// A server that sends more than this in one message is not believed.
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

fn wrong(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

/// The next message, or nothing when the server is gone.
pub(super) async fn read<R>(reader: &mut R) -> io::Result<Option<Value>>
where
    R: AsyncBufRead + Unpin,
{
    let mut length = None;
    let mut left = MAX_HEADER_BYTES;
    loop {
        let mut line = String::new();
        let read = (&mut *reader).take(left).read_line(&mut line).await?;
        if read == 0 {
            return if left == MAX_HEADER_BYTES {
                Ok(None)
            } else {
                Err(wrong("the header is cut or too long"))
            };
        }
        left -= read as u64;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let length = length
        .filter(|length| *length <= MAX_MESSAGE_BYTES)
        .ok_or_else(|| wrong("the message has no length or is too long"))?;
    let mut body = Vec::new();
    // It grows with what comes, not with what the header promises.
    (&mut *reader)
        .take(length as u64)
        .read_to_end(&mut body)
        .await?;
    if body.len() != length {
        return Err(wrong("the message is cut"));
    }
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| wrong("the message is not JSON"))
}

pub(super) async fn write<W>(writer: &mut W, message: &Value) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let body = message.to_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(body.as_bytes()).await?;
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::io::BufReader;

    use super::*;

    #[tokio::test]
    async fn messages_come_back_one_after_the_other() {
        let mut sent = Vec::new();
        for text in ["one", "zwei \u{e4}"] {
            write(&mut sent, &json!({ "text": text })).await.unwrap();
        }
        let mut reader = BufReader::with_capacity(5, sent.as_slice());
        for text in ["one", "zwei \u{e4}"] {
            let message = read(&mut reader).await.unwrap();
            assert_eq!(message, Some(json!({ "text": text })));
        }
        assert_eq!(read(&mut reader).await.unwrap(), None);
    }

    #[tokio::test]
    async fn what_is_no_message_is_refused() {
        let long = "x".repeat(10_000);
        for bytes in [
            "Content-Length: 5\r\n\r\n{}",
            "Content-Length: 2\r\n",
            "Content-Length: 99999999999\r\n\r\n{}",
            "Content-Length: 2\r\n\r\n{]",
            "Other: 2\r\n\r\n{}",
            "plain text\n",
            long.as_str(),
        ] {
            let mut reader = BufReader::new(bytes.as_bytes());
            assert!(read(&mut reader).await.is_err(), "{:.20}", bytes);
        }
    }
}
