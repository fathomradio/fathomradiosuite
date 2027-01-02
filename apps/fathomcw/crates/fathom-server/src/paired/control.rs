//! The operator's commands: one line of JSON each way on a loopback port. A
//! file that only this user can read holds the port and the key.

use std::future::Future;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use fathom_pairing::{secret, store};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

use super::desk::Desk;
use super::Paired;

const FILE: &str = "control.json";
const MAX_LINE: u64 = 4_096;
const WAIT: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
struct Door {
    addr: SocketAddr,
    key: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(crate) enum Command {
    View,
    Code { on: bool },
    Decide { id: String, accept: bool },
    Send { id: String, on: bool },
    Remove { id: String },
    Stop,
    Open,
}

#[derive(Serialize, Deserialize)]
struct Order {
    key: String,
    #[serde(flatten)]
    command: Command,
}

fn act(desk: &mut Desk, command: Command) -> Result<(), String> {
    let now = Instant::now();
    match command {
        Command::View => Ok(()),
        Command::Code { on } => desk.code(on, now),
        Command::Decide { id, accept } => desk.decide(&id, accept, now),
        Command::Send { id, on } => desk.grant(&id, on),
        Command::Remove { id } => desk.remove(&id),
        Command::Stop => {
            desk.end("stopped at the station");
            Ok(())
        }
        Command::Open => {
            desk.reopen = true;
            Ok(())
        }
    }
}

/// Open the port and write the file.
pub(super) async fn listen(
    paired: &Paired,
) -> io::Result<impl Future<Output = io::Result<()>> + use<>> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let door = Door {
        addr: listener.local_addr()?,
        key: secret::key().map_err(io::Error::other)?,
    };
    store::write_private(&paired.dir.join(FILE), &serde_json::to_vec(&door)?)?;
    let paired = paired.clone();
    Ok(async move {
        loop {
            // One at a time is enough for one operator.
            match listener.accept().await {
                Ok((stream, _)) => {
                    let _ = tokio::time::timeout(WAIT, answer(&paired, &door.key, stream)).await;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    })
}

async fn answer(paired: &Paired, key: &str, mut stream: tokio::net::TcpStream) -> io::Result<()> {
    let (read, mut write) = stream.split();
    let mut line = String::new();
    tokio::io::BufReader::new(read.take(MAX_LINE))
        .read_line(&mut line)
        .await?;
    let Ok(order) = serde_json::from_str::<Order>(&line) else {
        return Ok(());
    };
    // Compared as hashes, so the time taken tells nothing about the key.
    if secret::hash(&order.key) != secret::hash(key) {
        return Ok(());
    }
    let reply = paired
        .ask(move |desk| {
            let error = act(desk, order.command).err();
            json!({"error": error, "view": desk.overview(Instant::now())})
        })
        .await;
    write.write_all(format!("{reply}\n").as_bytes()).await
}

/// Give the running listener that uses `dir` a command. Returns its state.
pub(super) fn order(dir: &Path, command: Command) -> Result<Value, String> {
    let path = dir.join(FILE);
    let door: Door = std::fs::read(&path)
        .map_err(|err| {
            format!(
                "{}: {err}. Is `fathom serve` running with `pair` set, as this user?",
                path.display()
            )
        })
        .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|err| err.to_string()))?;
    let ask = || -> io::Result<String> {
        let mut stream = TcpStream::connect_timeout(&door.addr, WAIT)?;
        stream.set_read_timeout(Some(WAIT))?;
        let order = Order {
            key: door.key.clone(),
            command,
        };
        stream.write_all(format!("{}\n", serde_json::to_string(&order)?).as_bytes())?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line)?;
        Ok(line)
    };
    let line = ask().map_err(|err| format!("the listener did not answer: {err}"))?;
    let mut reply: Value =
        serde_json::from_str(&line).map_err(|_| "the listener did not answer".to_string())?;
    match reply["error"].as_str() {
        Some(why) => Err(why.into()),
        None => Ok(reply["view"].take()),
    }
}
