//! Lines and bytes over whatever leads to the other station.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A way to another station, which carries bytes in order and whole. Dropping
/// it ends the connection at once.
pub trait Pipe {
    /// Wait a moment for data. Empty when nothing came yet.
    ///
    /// # Errors
    ///
    /// The connection is over.
    fn read(&mut self) -> Result<Vec<u8>, String>;

    /// Take as much of `data` as there is room for, and say how much.
    ///
    /// # Errors
    ///
    /// The connection is over.
    fn write(&mut self, data: &[u8]) -> Result<usize, String>;

    /// About how many bytes were taken and are not with the other station.
    fn waiting(&self) -> usize {
        0
    }

    /// End the connection in good order, after all has gone out.
    fn close(&mut self) {}
}

/// Longest line that makes sense.
const LONGEST_LINE: usize = 2048;

pub struct Wire<'a> {
    pipe: Box<dyn Pipe>,
    got: VecDeque<u8>,
    stop: &'a AtomicBool,
    patience: Duration,
    /// When something last moved, and what was waiting then.
    moved: (Instant, usize),
    /// The connection is over, so nothing more can be said.
    pub over: bool,
    /// The other station hung up, and all it said before was read.
    pub hung_up: bool,
    /// The last line of the other station, which often says why it hung up.
    said: String,
    /// The same as it came, without its end.
    raw: Vec<u8>,
}

impl<'a> Wire<'a> {
    /// Give up after `patience` in which nothing moved, or once `stop` is set.
    pub fn new(pipe: Box<dyn Pipe>, stop: &'a AtomicBool, patience: Duration) -> Self {
        Self {
            pipe,
            got: VecDeque::new(),
            stop,
            patience,
            moved: (Instant::now(), 0),
            over: false,
            hung_up: false,
            said: String::new(),
            raw: Vec::new(),
        }
    }

    fn end(&mut self, why: &str) -> String {
        self.over = true;
        if self.said.is_empty() {
            why.into()
        } else {
            format!("{why}. The last line was: {}", self.said)
        }
    }

    /// Take in what came, and see that it still makes sense to wait.
    fn look(&mut self) -> Result<(), String> {
        if self.stop.load(Ordering::SeqCst) {
            self.over = true;
            return Err("stopped".into());
        }
        let came = self.pipe.read().map_err(|why| {
            self.hung_up = self.got.is_empty();
            self.end(&why)
        })?;
        let waiting = self.pipe.waiting();
        if !came.is_empty() || waiting != self.moved.1 {
            self.moved = (Instant::now(), waiting);
        }
        self.got.extend(came);
        if self.moved.0.elapsed() > self.patience {
            return Err(self.end("nothing came for too long"));
        }
        Ok(())
    }

    /// Wait until `done` finds what it wants in what came.
    pub fn until<T>(
        &mut self,
        mut done: impl FnMut(&mut VecDeque<u8>) -> Option<T>,
    ) -> Result<T, String> {
        self.moved.0 = Instant::now();
        loop {
            if let Some(found) = done(&mut self.got) {
                return Ok(found);
            }
            self.look()?;
        }
    }

    pub fn byte(&mut self) -> Result<u8, String> {
        self.until(VecDeque::pop_front)
    }

    pub fn bytes(&mut self, count: usize) -> Result<Vec<u8>, String> {
        self.until(|got| (got.len() >= count).then(|| got.drain(..count).collect()))
    }

    /// The next line that is not empty. Lines end with a carriage return, and
    /// some stations add a line feed.
    pub fn line(&mut self) -> Result<String, String> {
        loop {
            let line = self.until(|got| {
                let end = got.iter().position(|b| *b == b'\r' || *b == b'\n');
                match end {
                    Some(end) => Some(Ok(got.drain(..=end).collect::<Vec<u8>>())),
                    None => (got.len() > LONGEST_LINE).then_some(Err(())),
                }
            })?;
            let mut line = line.map_err(|()| "the other station sent no lines".to_string())?;
            line.pop();
            let text = crate::words::read(&line);
            let text: String = text.chars().filter(|c| !c.is_control()).collect();
            if !text.trim().is_empty() {
                self.raw = line;
                self.said = text.trim().chars().take(200).collect();
                return Ok(self.said.clone());
            }
        }
    }

    /// The bytes of the last line.
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    pub fn write(&mut self, mut data: &[u8]) -> Result<(), String> {
        self.moved.0 = Instant::now();
        while !data.is_empty() {
            let took = self.pipe.write(data).map_err(|why| self.end(&why))?;
            data = &data[took..];
            if took > 0 {
                self.moved.0 = Instant::now();
            } else {
                self.look()?;
            }
        }
        Ok(())
    }

    pub fn say(&mut self, line: &str) -> Result<(), String> {
        self.write(format!("{line}\r").as_bytes())
    }

    /// Hang up once all has gone out.
    pub fn finish(mut self) {
        self.moved.0 = Instant::now();
        while self.pipe.waiting() > 0 {
            if self.look().is_err() {
                return;
            }
        }
        self.pipe.close();
    }
}
