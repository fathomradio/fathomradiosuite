// SPDX-License-Identifier: GPL-2.0-or-later

//! Answers players. It reads the first line of a request and nothing else of it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::{dlna::FEATURES, lock, near, Inner};

/// Connections at once.
const MOST: usize = 24;
const LARGEST: usize = 8 * 1024;
const PATIENCE: Duration = Duration::from_secs(5);

/// Counts down whatever way the thread ends.
struct One<'a>(&'a AtomicUsize);

impl Drop for One<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn serve(inner: &Arc<Inner>, listener: &TcpListener) {
    let open = Arc::new(AtomicUsize::new(0));
    while !inner.over() {
        let Ok((to, who)) = listener.accept() else {
            thread::sleep(Duration::from_millis(30));
            continue;
        };
        if !near(who.ip()) {
            continue;
        }
        if open.fetch_add(1, Ordering::SeqCst) >= MOST {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (inner, count) = (Arc::clone(inner), Arc::clone(&open));
        let started = thread::Builder::new()
            .name("video-player".into())
            .spawn(move || {
                let _one = One(&count);
                // A player that goes away is no problem of ours.
                let _ = answer(&inner, to);
            });
        if started.is_err() {
            open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// The method and the path, or none for anything that is no short request.
fn request(from: &mut TcpStream) -> std::io::Result<Option<(String, String)>> {
    let (mut head, mut part, start) = (Vec::new(), [0; 1024], Instant::now());
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = from.read(&mut part)?;
        head.extend_from_slice(&part[..n]);
        if n == 0 || head.len() > LARGEST || start.elapsed() > PATIENCE {
            return Ok(None);
        }
    }
    let text = String::from_utf8_lossy(&head);
    let mut words = text.lines().next().unwrap_or_default().split(' ');
    Ok(match (words.next(), words.next()) {
        (Some(method), Some(path)) => Some((method.into(), path.into())),
        _ => None,
    })
}

fn answer(inner: &Inner, mut to: TcpStream) -> std::io::Result<()> {
    to.set_nonblocking(false)?;
    to.set_read_timeout(Some(PATIENCE))?;
    to.set_write_timeout(Some(PATIENCE))?;
    let Some((method, path)) = request(&mut to)? else {
        return Ok(());
    };
    let no = |to: &mut TcpStream, code: &str| {
        write!(
            to,
            "HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
    };
    let only_head = method == "HEAD";
    if !only_head && method != "GET" {
        return no(&mut to, "405 Method Not Allowed");
    }
    let Some(file) = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(inner.key.as_str()))
        .and_then(|p| p.strip_prefix('/'))
    else {
        return no(&mut to, "404 Not Found");
    };
    let (kind, body) = match file {
        // The same under the two names that players know it by.
        "map.ts" | "map.mpg" => {
            let kind = if file == "map.ts" {
                "video/mp2t"
            } else {
                "video/mpeg"
            };
            write!(to, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\ntransferMode.dlna.org: Streaming\r\ncontentFeatures.dlna.org: {FEATURES}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n")?;
            return if only_head {
                Ok(())
            } else {
                stream(inner, &mut to)
            };
        }
        "map.m3u8" if only_head => ("application/vnd.apple.mpegurl", Vec::new()),
        "map.m3u8" => match inner.list() {
            Some(list) => ("application/vnd.apple.mpegurl", list.into_bytes()),
            None => return no(&mut to, "503 Service Unavailable"),
        },
        _ => {
            let number = file.strip_suffix(".ts").and_then(|n| n.parse().ok());
            let Some(piece) = number.and_then(|n| inner.piece(n)) else {
                return no(&mut to, "404 Not Found");
            };
            *lock(&inner.asked) = Some(Instant::now());
            ("video/mp2t", piece.to_vec())
        }
    };
    write!(
        to,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if only_head {
        Ok(())
    } else {
        to.write_all(&body)
    }
}

fn stream(inner: &Inner, to: &mut TcpStream) -> std::io::Result<()> {
    inner.streaming.fetch_add(1, Ordering::SeqCst);
    let _one = One(&inner.streaming);
    let parts = inner.join();
    while !inner.over() {
        match parts.recv_timeout(Duration::from_millis(500)) {
            Ok(part) => to.write_all(&part)?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}
