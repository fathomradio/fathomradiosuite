// SPDX-License-Identifier: GPL-2.0-or-later

//! One connection to a Hamlib program that takes a line and answers in
//! lines, as rotctld and ampctld do.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// After an error the next command connects again.
pub(crate) struct Line {
    program: &'static str,
    addr: SocketAddr,
    stream: Option<BufReader<TcpStream>>,
}

impl Line {
    /// Nothing is sent yet.
    pub(crate) fn new(program: &'static str, addr: SocketAddr) -> io::Result<Self> {
        require_loopback(addr)?;
        Ok(Self {
            program,
            addr,
            stream: None,
        })
    }

    /// Ask for something that answers with this many lines. A refusal is an
    /// error of the kind `Other`.
    pub(crate) fn get(&mut self, command: &str, lines: usize) -> io::Result<Vec<String>> {
        self.exchange(command, lines, false)
    }

    /// Order something. The answer only says how it went.
    pub(crate) fn set(&mut self, command: &str) -> io::Result<()> {
        self.exchange(command, 1, true).map(|_| ())
    }

    fn exchange(&mut self, command: &str, lines: usize, order: bool) -> io::Result<Vec<String>> {
        let answer = self.try_exchange(command, lines, order);
        if answer.is_err() {
            // A late answer must not be read as the next one's.
            self.stream = None;
        }
        answer
    }

    fn try_exchange(
        &mut self,
        command: &str,
        lines: usize,
        order: bool,
    ) -> io::Result<Vec<String>> {
        if self.stream.is_none() {
            let stream = TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT)?;
            stream.set_read_timeout(Some(IO_TIMEOUT))?;
            stream.set_write_timeout(Some(IO_TIMEOUT))?;
            stream.set_nodelay(true)?;
            self.stream = Some(BufReader::new(stream));
        }
        let stream = self.stream.as_mut().expect("connected");
        stream
            .get_mut()
            .write_all(format!("{command}\n").as_bytes())?;
        let program = self.program;
        let mut out = Vec::new();
        while out.len() < lines {
            let mut line = String::new();
            if stream.read_line(&mut line)? == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let line = line.trim();
            match line.strip_prefix("RPRT ").map(str::trim) {
                Some("0") if order => {}
                Some(code) => {
                    return Err(io::Error::other(format!(
                        "{program} refused '{command}' (Hamlib error {code})"
                    )))
                }
                None if order => {
                    return Err(io::Error::other(format!(
                        "{program} gave an unexpected answer"
                    )))
                }
                None => {}
            }
            out.push(line.to_string());
        }
        Ok(out)
    }
}
