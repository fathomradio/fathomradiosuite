// SPDX-License-Identifier: GPL-2.0-or-later

//! The consuming side.

use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::frame::{self, Event, FrameError};
use crate::negotiate::{Agreement, StreamRequest};
use crate::require_loopback;

/// Longest handshake line either side reads, in bytes.
pub(crate) const MAX_LINE: usize = 4096;

/// The source's one-line answer to a request.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Answer {
    Agreed(Agreement),
    Refused(String),
}

/// Why a stream could not be opened or read.
#[derive(Debug)]
pub enum StreamError {
    Io(io::Error),
    /// The source answered no, with its reason.
    Refused(String),
    /// The other end does not speak this protocol.
    Protocol(String),
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Refused(why) => write!(f, "the source refused: {why}"),
            Self::Protocol(why) => write!(f, "not a receive stream: {why}"),
        }
    }
}

impl std::error::Error for StreamError {}

impl From<io::Error> for StreamError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// One open stream.
#[derive(Debug)]
pub struct StreamClient {
    agreement: Agreement,
    from: BufReader<TcpStream>,
}

impl StreamClient {
    /// Connect to the source at `addr`, which must be loopback, and agree on
    /// a stream. `timeout` bounds the connection and the answer. After that a
    /// source may be quiet for as long as it likes.
    pub fn connect(
        addr: SocketAddr,
        request: &StreamRequest,
        timeout: Duration,
    ) -> Result<Self, StreamError> {
        require_loopback(addr)?;
        let mut to = TcpStream::connect_timeout(&addr, timeout)?;
        to.set_nodelay(true)?;
        to.set_read_timeout(Some(timeout))?;
        to.set_write_timeout(Some(timeout))?;
        let mut line = serde_json::to_vec(request).map_err(io::Error::from)?;
        line.push(b'\n');
        to.write_all(&line)?;
        let mut from = BufReader::with_capacity(64 * 1024, to);
        let line = read_line(&mut from)?;
        match serde_json::from_slice(&line) {
            Ok(Answer::Agreed(agreement)) if agreement.payload == request.payload => {
                from.get_ref().set_read_timeout(None)?;
                Ok(Self { agreement, from })
            }
            Ok(Answer::Agreed(_)) => Err(StreamError::Protocol("another payload".into())),
            Ok(Answer::Refused(why)) => Err(StreamError::Refused(why)),
            Err(err) => Err(StreamError::Protocol(err.to_string())),
        }
    }

    #[must_use]
    pub fn agreement(&self) -> &Agreement {
        &self.agreement
    }

    /// A handle another thread can use to end a blocked read.
    pub fn closer(&self) -> io::Result<impl Fn() + Send + 'static> {
        let stream = self.from.get_ref().try_clone()?;
        Ok(move || {
            let _ = stream.shutdown(Shutdown::Both);
        })
    }

    /// Wait for the next event, however long it takes;
    /// [`StreamClient::closer`] ends the wait. `Ok(None)` means the source
    /// closed the connection without saying why. Any error ends the stream:
    /// open a new one to go on.
    pub fn next_event(&mut self) -> Result<Option<Event>, StreamError> {
        frame::read(&mut self.from, self.agreement.payload).map_err(|err| match err {
            FrameError::Io(err) => StreamError::Io(err),
            other => StreamError::Protocol(other.to_string()),
        })
    }
}

/// Read up to a newline, refusing a line over [`MAX_LINE`].
pub(crate) fn read_line(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0];
    loop {
        from.read_exact(&mut byte)?;
        if byte[0] == b'\n' {
            return Ok(line);
        }
        if line.len() == MAX_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the first line is too long",
            ));
        }
        line.push(byte[0]);
    }
}
