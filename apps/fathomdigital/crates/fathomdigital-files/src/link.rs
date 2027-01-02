//! The modem's native port: one JSON object on each line, each way.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};

const TIMEOUT: Duration = Duration::from_secs(5);

/// The payload of an event.
#[must_use]
pub fn bytes(event: &Value) -> Vec<u8> {
    let text = event["base64"].as_str().unwrap_or_default();
    STANDARD.decode(text).unwrap_or_default()
}

#[must_use]
pub fn base64(data: &[u8]) -> String {
    STANDARD.encode(data)
}

/// A connection to a running modem.
pub struct Link {
    stream: TcpStream,
    lines: Receiver<Value>,
    /// Events that came while a reply was awaited.
    early: Vec<Value>,
    asked: u64,
}

impl Link {
    pub fn open(addr: SocketAddr) -> Result<Self, String> {
        if !addr.ip().is_loopback() {
            return Err(format!("{addr} is not on this computer"));
        }
        let why = |e: io::Error| format!("no modem at {addr}: {e}");
        let stream = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(why)?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(why)?;
        let reader = stream.try_clone().map_err(why)?;
        let (to, lines) = sync_channel(4096);
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                let Ok(value) = serde_json::from_str(&line) else {
                    continue;
                };
                if to.send(value).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            stream,
            lines,
            early: Vec::new(),
            asked: 0,
        })
    }

    /// Send a request and wait for its reply.
    pub fn ask(&mut self, mut request: Value) -> Result<Value, String> {
        self.asked += 1;
        request["id"] = json!(self.asked);
        let mut line = request.to_string();
        line.push('\n');
        self.stream
            .write_all(line.as_bytes())
            .map_err(|e| format!("the modem connection ended: {e}"))?;
        let until = Instant::now() + TIMEOUT;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let value = self.lines.recv_timeout(left).map_err(|e| match e {
                RecvTimeoutError::Timeout => "the modem did not answer".to_string(),
                RecvTimeoutError::Disconnected => "the modem connection ended".to_string(),
            })?;
            if value.get("reply").is_none() {
                self.early.push(value);
            } else if value["id"] == request["id"] {
                return match value["error"].as_str() {
                    Some(why) => Err(why.to_string()),
                    None => Ok(value),
                };
            }
        }
    }

    /// Have the modem answer stations that call, or not. It goes back to its
    /// own setting when this connection ends, so the radio does not go on
    /// answering without a program that takes the call.
    pub fn answer(&mut self, on: bool) -> Result<(), String> {
        self.ask(json!({"op": "listen", "on": on, "while_connected": true}))
            .map(|_| ())
    }

    /// The next event, or `None` when none came in `wait`.
    pub fn next(&mut self, wait: Duration) -> Result<Option<Value>, String> {
        if !self.early.is_empty() {
            return Ok(Some(self.early.remove(0)));
        }
        match self.lines.recv_timeout(wait) {
            Ok(value) => Ok(Some(value)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err("the modem connection ended".into()),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}
