//! Content-Length framed JSON messages, the wire format shared by the
//! Language Server Protocol and the Debug Adapter Protocol.
//!
//! [`Transport`] owns the writing half of a connection and a background
//! thread that reads the other half and hands every message to a callback.
//! Matching requests to responses is left to the protocol crates, since LSP
//! (JSON-RPC `id`) and DAP (`seq` / `request_seq`) do it differently.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

/// Writes one framed message.
pub fn write_message<W: Write + ?Sized>(w: &mut W, body: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(body)?;
    let mut framed = format!("Content-Length: {}\r\n\r\n", bytes.len()).into_bytes();
    framed.extend_from_slice(&bytes);
    // One write so a message is never interleaved with another thread's.
    w.write_all(&framed)?;
    w.flush()
}

/// Reads one framed message. `Ok(None)` means the stream ended cleanly
/// between messages.
pub fn read_message<R: BufRead + ?Sized>(r: &mut R) -> io::Result<Option<Value>> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return if length.is_none() {
                Ok(None)
            } else {
                Err(io::Error::new(io::ErrorKind::UnexpectedEof, "stream ended inside headers"))
            };
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            if length.is_some() {
                break;
            }
            // Blank line before any header: tolerate stray newlines.
            continue;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            let n = value
                .trim()
                .parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("bad Content-Length: {value}")))?;
            length = Some(n);
        }
    }
    let mut body = vec![0u8; length.unwrap_or(0)];
    r.read_exact(&mut body)?;
    let value = serde_json::from_slice(&body)?;
    Ok(Some(value))
}

type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

/// A running connection: a writer plus a reader thread.
#[derive(Clone)]
pub struct Transport {
    writer: SharedWriter,
}

impl Transport {
    /// Starts reading `reader` on a background thread. `on_message` gets every
    /// message; `on_close` runs once when the stream ends or fails.
    pub fn start<R, W, M, C>(reader: R, writer: W, mut on_message: M, on_close: C) -> Self
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
        M: FnMut(Value) + Send + 'static,
        C: FnOnce(Option<io::Error>) + Send + 'static,
    {
        thread::Builder::new()
            .name("hutaca-rpc-reader".into())
            .spawn(move || {
                let mut reader = BufReader::with_capacity(64 * 1024, reader);
                let error = loop {
                    match read_message(&mut reader) {
                        Ok(Some(message)) => on_message(message),
                        Ok(None) => break None,
                        Err(e) => break Some(e),
                    }
                };
                on_close(error);
            })
            .expect("spawn reader thread");
        Self { writer: Arc::new(Mutex::new(Box::new(writer))) }
    }

    /// Sends one message.
    pub fn send(&self, message: &Value) -> io::Result<()> {
        let mut writer = self.writer.lock().map_err(|_| io::Error::other("writer poisoned"))?;
        write_message(&mut **writer, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn round_trips_messages() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"a": 1})).unwrap();
        write_message(&mut buf, &json!({"b": "xin chào"})).unwrap();
        let mut r = Cursor::new(buf);
        assert_eq!(read_message(&mut r).unwrap(), Some(json!({"a": 1})));
        assert_eq!(read_message(&mut r).unwrap(), Some(json!({"b": "xin chào"})));
        assert_eq!(read_message(&mut r).unwrap(), None);
    }

    #[test]
    fn length_counts_bytes_not_chars() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!("đặt")).unwrap();
        let text = String::from_utf8(buf).unwrap();
        // "đặt" quoted: 2 quotes + 2 + 3 + 1 bytes = 8.
        assert!(text.starts_with("Content-Length: 8\r\n\r\n"), "{text}");
    }

    #[test]
    fn tolerates_extra_headers_and_case() {
        let raw = "content-length: 2\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}";
        let mut r = Cursor::new(raw.as_bytes());
        assert_eq!(read_message(&mut r).unwrap(), Some(json!({})));
    }

    #[test]
    fn rejects_bad_length_and_truncation() {
        let mut r = Cursor::new(b"Content-Length: x\r\n\r\n{}".as_slice());
        assert!(read_message(&mut r).is_err());
        let mut r = Cursor::new(b"Content-Length: 10\r\n\r\n{}".as_slice());
        assert!(read_message(&mut r).is_err());
    }

    #[test]
    fn transport_delivers_and_closes() {
        let (tx, rx) = mpsc::channel();
        let (closed_tx, closed_rx) = mpsc::channel();
        let mut input = Vec::new();
        write_message(&mut input, &json!({"n": 1})).unwrap();
        write_message(&mut input, &json!({"n": 2})).unwrap();
        let out: Vec<u8> = Vec::new();
        let t = Transport::start(
            Cursor::new(input),
            out,
            move |m| tx.send(m).unwrap(),
            move |e| closed_tx.send(e.is_none()).unwrap(),
        );
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), json!({"n": 1}));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), json!({"n": 2}));
        assert!(closed_rx.recv_timeout(Duration::from_secs(2)).unwrap());
        t.send(&json!({"ok": true})).unwrap();
    }
}
