//! [`Files`] on a thread of its own, for a window that must not wait.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use fathom_ipc::StationAt;

use crate::{Entry, Files, Teller};

/// Try a modem that is not there again after this long.
const RETRY: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);
/// Progress is shown at most this often.
const SHOW: Duration = Duration::from_millis(250);

/// What the window can ask. `send`, `broadcast` and `resume` lead to a
/// transmission, each once. `modem` lets the modem answer callers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Ask {
    /// Stay connected to the modem at this address, or to none. While
    /// connected, the modem answers stations that call.
    Modem {
        addr: Option<SocketAddr>,
    },
    Send {
        to: String,
        path: PathBuf,
        resumable: bool,
    },
    Broadcast {
        path: PathBuf,
    },
    Pause {
        number: u32,
    },
    Resume {
        number: u32,
    },
    Save {
        number: u32,
        path: PathBuf,
    },
    Remove {
        number: u32,
    },
}

/// The transfers as the window shows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct View {
    /// This station's call while the modem is connected.
    pub call: Option<String>,
    pub entries: Vec<Entry>,
    /// Why there is no connection, when one is wanted.
    pub problem: Option<String>,
}

type Job = (Ask, Sender<Result<(), String>>);

pub struct Worker {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Open the folder `dir` and pass each change to `show`. The station at
    /// `station` hears how each transfer goes, when it runs.
    ///
    /// # Errors
    ///
    /// The folder cannot be used, or another program has it.
    pub fn start(
        dir: PathBuf,
        station: Option<StationAt>,
        show: impl FnMut(View) + Send + 'static,
    ) -> Result<Self, String> {
        let files = Files::open(&dir)?;
        let teller = station.map(Teller::start);
        let (to, jobs) = channel();
        let thread = thread::spawn(move || run(files, &jobs, teller, show));
        Ok(Self {
            jobs: Some(to),
            thread: Some(thread),
        })
    }

    /// Do one thing, and say how it went.
    ///
    /// # Errors
    ///
    /// What went wrong, for the operator.
    pub fn ask(&self, ask: Ask) -> Result<(), String> {
        let gone = || "the file transfers have stopped".to_string();
        let (to, answer) = channel();
        let jobs = self.jobs.as_ref().ok_or_else(gone)?;
        jobs.send((ask, to)).map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    mut files: Files,
    jobs: &Receiver<Job>,
    mut teller: Option<Teller>,
    mut show: impl FnMut(View),
) {
    let mut wanted: Option<SocketAddr> = None;
    let mut problem = None;
    let mut retry = Instant::now();
    let mut shown = View::default();
    let mut shown_at = Instant::now();
    let mut first = true;
    loop {
        // While connected, waiting for the modem paces the loop.
        let wait = if files.call().is_some() {
            Duration::ZERO
        } else {
            POLL
        };
        let mut asked = false;
        match jobs.recv_timeout(wait) {
            Ok((ask, answer)) => {
                asked = true;
                let done = match ask {
                    Ask::Modem { addr } => {
                        if wanted != addr {
                            files.disconnect();
                        }
                        (wanted, problem, retry) = (addr, None, Instant::now());
                        Ok(())
                    }
                    other => perform(&mut files, other),
                };
                let _ = answer.send(done);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if files.call().is_some() {
            if let Err(why) = files.poll(POLL) {
                problem = Some(why);
                retry = Instant::now() + RETRY;
            }
        } else if let Some(addr) = wanted.filter(|_| Instant::now() >= retry) {
            let ready = files.connect(addr).and_then(|()| files.receive());
            problem = ready.err();
            retry = Instant::now() + RETRY;
        }
        if first || asked || shown_at.elapsed() >= SHOW {
            let view = View {
                call: files.call().map(str::to_string),
                entries: files.entries().to_vec(),
                problem: problem.clone(),
            };
            if let Some(teller) = &mut teller {
                teller.tell(&view.entries);
            }
            if first || asked || view != shown {
                shown = view.clone();
                show(view);
            }
            (first, shown_at) = (false, Instant::now());
        }
    }
}

fn perform(files: &mut Files, ask: Ask) -> Result<(), String> {
    let read = |path: &PathBuf| {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Ok::<_, String>((name.into_owned(), data))
    };
    match ask {
        Ask::Modem { .. } => Ok(()),
        Ask::Send {
            to,
            path,
            resumable,
        } => {
            let (name, data) = read(&path)?;
            files.send(&to, &name, &data, resumable).map(|_| ())
        }
        Ask::Broadcast { path } => {
            let (name, data) = read(&path)?;
            files.broadcast(&name, &data).map(|_| ())
        }
        Ask::Pause { number } => files.pause(number),
        Ask::Resume { number } => files.resume(number),
        Ask::Save { number, path } => files.save_as(number, &path),
        Ask::Remove { number } => files.remove(number),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    use serde_json::{json, Value};

    use super::*;
    use crate::State;

    /// A modem that answers requests and sends `events` after a broadcast.
    fn modem(events: &'static [&'static str]) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                for line in lines.map_while(Result::ok) {
                    let ask: Value = serde_json::from_str(&line).unwrap();
                    let reply = json!({"reply": ask["op"], "id": ask["id"], "call": "N0CALL"});
                    writeln!(stream, "{reply}").unwrap();
                    if ask["op"] == "broadcast" {
                        for event in events {
                            writeln!(stream, "{event}").unwrap();
                        }
                        // The modem goes away.
                        break;
                    }
                }
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        });
        addr
    }

    #[test]
    fn a_window_sees_a_broadcast_go_out_and_the_modem_come_back() {
        let dir = std::env::temp_dir().join(format!("fathom-worker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("net.txt");
        std::fs::write(&file, "QST").unwrap();
        let (to, views) = mpsc::channel();
        let worker = Worker::start(dir.join("files"), None, move |view| {
            let _ = to.send(view);
        })
        .unwrap();
        let until = |what: &str, done: &dyn Fn(&View) -> bool| loop {
            let view = views.recv_timeout(Duration::from_secs(10)).expect(what);
            if done(&view) {
                break view;
            }
        };
        until("first", &|v| v.call.is_none() && v.entries.is_empty());
        let send = Ask::Broadcast { path: file };
        assert!(worker
            .ask(send.clone())
            .unwrap_err()
            .contains("not connected"));
        let addr = modem(&[r#"{"event":"sent"}"#]);
        worker.ask(Ask::Modem { addr: Some(addr) }).unwrap();
        until("connected", &|v| v.call.as_deref() == Some("N0CALL"));
        worker.ask(send).unwrap();
        let sent = until("sent", &|v| {
            v.entries.iter().any(|e| e.state == State::Sent)
        });
        assert_eq!(sent.entries[0].name, "net.txt");
        until("lost", &|v| v.call.is_none() && v.problem.is_some());
        until("back", &|v| v.call.is_some() && v.problem.is_none());
        worker.ask(Ask::Remove { number: 1 }).unwrap();
        until("removed", &|v| v.entries.is_empty());
        drop(worker);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
