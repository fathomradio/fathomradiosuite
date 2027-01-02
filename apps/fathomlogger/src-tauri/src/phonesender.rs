//! Starting `fathom-voice`, the station's program that sends recorded
//! messages and the operator's voice, from the window.
//!
//! The logger itself still keys nothing. The program is told to end with the
//! logger: it watches an input that closes when the logger ends, however it
//! does, and then unkeys the radio. It never starts without a press.

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How long it gets to unkey and end.
const TO_END: Duration = Duration::from_secs(5);

/// What the operator chose for it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cards {
    /// The sound card that feeds the radio.
    pub output: String,
    /// The operator's microphone, or empty for messages alone.
    pub mic: String,
    /// The operator's headphones, or empty.
    pub monitor: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SenderView {
    /// The logger started it and it runs.
    pub running: bool,
    /// What it said last, or why it is not running.
    pub said: String,
}

struct Running {
    child: Child,
    /// Closing it ends the program.
    input: Option<ChildStdin>,
}

/// The one program that this window started.
#[derive(Default)]
pub struct PhoneSender {
    running: Mutex<Option<Running>>,
    said: Arc<Mutex<String>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Beside the logger, or where the system looks for programs.
fn program() -> PathBuf {
    let name = format!("fathom-voice{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(&name)))
        .filter(|beside| beside.is_file())
        .unwrap_or_else(|| name.into())
}

fn command(program: &Path, cards: &Cards, messages: &Path, station: SocketAddr) -> Command {
    let mut command = Command::new(program);
    command.arg("--messages").arg(messages);
    command.args(["--output", &cards.output, "--station", &station.to_string()]);
    for (flag, card) in [("--mic", &cards.mic), ("--monitor", &cards.monitor)] {
        if !card.is_empty() {
            command.args([flag, card]);
        }
    }
    command.args(["--send", "--until-stdin-ends"]);
    command
}

impl PhoneSender {
    pub fn view(&self) -> SenderView {
        let mut running = lock(&self.running);
        if let Some(now) = &mut *running {
            if !matches!(now.child.try_wait(), Ok(None)) {
                *running = None;
            }
        }
        SenderView {
            running: running.is_some(),
            said: lock(&self.said).clone(),
        }
    }

    /// Start it for the station at `station`.
    ///
    /// # Errors
    ///
    /// No sound card was chosen, or the program is not here.
    pub fn start(
        &self,
        cards: &Cards,
        messages: &Path,
        station: SocketAddr,
    ) -> Result<SenderView, String> {
        self.start_program(&program(), cards, messages, station)
    }

    fn start_program(
        &self,
        program: &Path,
        cards: &Cards,
        messages: &Path,
        station: SocketAddr,
    ) -> Result<SenderView, String> {
        if cards.output.is_empty() {
            return Err("Choose the sound card that feeds the radio first".into());
        }
        if cards.monitor == cards.output {
            return Err("Your headphones cannot be the card that feeds the radio".into());
        }
        if self.view().running {
            return Err("The voice sender runs already".into());
        }
        std::fs::create_dir_all(messages).map_err(|e| e.to_string())?;
        let mut command = command(program, cards, messages, station);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window beside the logger.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => "fathom-voice is not on this computer. It comes with Fathom Station. Install that, or put the program beside FathomLogger".into(),
                _ => format!("The voice sender did not start: {e}"),
            })?;
        lock(&self.said).clear();
        if let Some(words) = child.stderr.take() {
            let said = Arc::clone(&self.said);
            std::thread::spawn(move || {
                for line in BufReader::new(words).lines().map_while(Result::ok) {
                    let line = line.trim().trim_start_matches("fathom-voice:").trim();
                    if !line.is_empty() {
                        *lock(&said) = line.chars().take(300).collect();
                    }
                }
            });
        }
        let input = child.stdin.take();
        *lock(&self.running) = Some(Running { child, input });
        Ok(self.view())
    }

    /// End it. It unkeys the radio first.
    pub fn stop(&self) {
        let Some(mut now) = lock(&self.running).take() else {
            return;
        };
        drop(now.input.take());
        let until = Instant::now() + TO_END;
        while matches!(now.child.try_wait(), Ok(None)) {
            if Instant::now() > until {
                // The station unkeys when the connection closes.
                let _ = now.child.kill();
                let _ = now.child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        lock(&self.said).clear();
    }
}

impl Drop for PhoneSender {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards() -> Cards {
        Cards {
            output: "Radio".into(),
            mic: String::new(),
            monitor: "Headset".into(),
        }
    }

    #[test]
    fn the_command_ends_with_the_logger_and_names_what_was_chosen() {
        let station = "127.0.0.1:7312".parse().unwrap();
        let built = command(Path::new("fathom-voice"), &cards(), Path::new("m"), station);
        let args: Vec<_> = built.get_args().map(|a| a.to_str().unwrap()).collect();
        let expected = "--messages m --output Radio --station 127.0.0.1:7312 --monitor Headset --send --until-stdin-ends";
        assert_eq!(args.join(" "), expected);
    }

    #[test]
    fn it_does_not_start_without_a_card_or_a_program() {
        let sender = PhoneSender::default();
        let station = "127.0.0.1:9".parse().unwrap();
        let folder = std::env::temp_dir();
        let start = |cards: &Cards, program: &str| {
            sender.start_program(Path::new(program), cards, &folder, station)
        };
        assert!(start(&Cards::default(), "none").is_err());
        let same = Cards {
            monitor: "Radio".into(),
            ..cards()
        };
        assert!(start(&same, "none").unwrap_err().contains("headphones"));
        let missing = start(&cards(), "no-such-program-here").unwrap_err();
        assert!(missing.contains("not on this computer"), "{missing}");
        assert!(!sender.view().running);
    }

    /// Stands in for the program: it says something, then waits for its input to close.
    #[cfg(unix)]
    #[test]
    fn it_runs_until_it_is_stopped_or_ends_by_itself() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("phonesender-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("stand-in");
        let put = |script: &str| {
            std::fs::write(&program, script).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let sender = PhoneSender::default();
        let station = "127.0.0.1:9".parse().unwrap();
        let start = || sender.start_program(&program, &cards(), &folder, station);
        let wait = |until: &dyn Fn(&SenderView) -> bool| {
            let began = Instant::now();
            while !until(&sender.view()) {
                assert!(began.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        put("#!/bin/sh\necho 'fathom-voice: ready' >&2\ncat > /dev/null\n");
        assert!(start().unwrap().running);
        assert!(start().is_err(), "one is enough");
        wait(&|v| v.said == "ready");
        let began = Instant::now();
        sender.stop();
        assert!(
            began.elapsed() < Duration::from_secs(3),
            "it ended by itself"
        );
        assert_eq!(sender.view(), SenderView::default());

        put("#!/bin/sh\necho 'fathom-voice: no such card' >&2\nexit 2\n");
        start().unwrap();
        wait(&|v| !v.running && v.said == "no such card");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
