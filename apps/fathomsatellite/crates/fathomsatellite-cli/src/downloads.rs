//! The commands that may use the network: `fetch` and `app`.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use fathomsatellite_fetch::{default_dir, App, Get, Https, Keeper, Records, Store};
use fathomsatellite_station::{chosen_radio, default_stream, Follower, StationAt};

use crate::help::USAGE;
use crate::utc;

/// Satellite's own port next to the other apps'.
const PORT: u16 = 43121;

#[derive(Default)]
struct Options {
    data: Option<PathBuf>,
    page: Option<PathBuf>,
    watch: Vec<PathBuf>,
    port: Option<u16>,
    station: Option<SocketAddr>,
    recordings: Option<PathBuf>,
    stream: Option<SocketAddr>,
    names: Vec<String>,
}

fn options(args: &[String], allowed: &[&str]) -> Result<Options, String> {
    let mut found = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if !arg.starts_with("--") {
            found.names.push(arg.clone());
            continue;
        }
        if !allowed.contains(&arg.as_str()) {
            return Err(format!("unknown option {arg}"));
        }
        let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--data" => found.data = Some(value.into()),
            "--page" => found.page = Some(value.into()),
            "--watch" => found.watch.push(value.into()),
            "--recordings" => found.recordings = Some(value.into()),
            "--station" => found.station = Some(here(value, "station")?),
            "--stream" => found.stream = Some(here(value, "receive stream")?),
            _ => found.port = Some(value.parse().map_err(|_| "invalid port")?),
        }
    }
    Ok(found)
}

/// An address on this computer.
fn here(value: &str, what: &str) -> Result<SocketAddr, String> {
    let at: SocketAddr = value
        .parse()
        .map_err(|_| format!("invalid {what} address"))?;
    if !at.ip().is_loopback() {
        return Err(format!("the {what} must be on this computer"));
    }
    Ok(at)
}

fn store(data: Option<PathBuf>) -> Result<Store, String> {
    let dir = data
        .or_else(default_dir)
        .ok_or("name a folder for the downloads with --data")?;
    Store::open(&dir)
}

/// Ask for files once, now.
pub fn fetch(args: &[String]) -> Result<(), String> {
    let options = options(args, &["--data"])?;
    let mut store = store(options.data)?;
    let feeds = store.feeds();
    let known = |name: &String| feeds.iter().any(|f| f.id == *name);
    if let Some(name) = options.names.iter().find(|name| !known(name)) {
        let names: Vec<&str> = feeds.iter().map(|f| f.id.as_str()).collect();
        return Err(format!(
            "there is no download {name}, only {}",
            names.join(", ")
        ));
    }
    let chosen = feeds.iter().filter(|f| {
        if options.names.is_empty() {
            f.on
        } else {
            options.names.contains(&f.id)
        }
    });
    let https = Https::new()?;
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_secs() as i64)
    };
    let mut wrong = Vec::new();
    for feed in chosen {
        let done = store.begin(&feed.id, now()).and_then(|want| {
            let answer = https.get(&want);
            store.finish(&feed.id, now(), answer)
        });
        if let Err(why) = done {
            wrong.push(format!("{}: {why}", feed.id));
        }
        let standing = store.standing(&feed.id);
        if let Some(good) = standing.good {
            println!(
                "{} | {} records, {} skipped | {} | {}",
                feed.id,
                standing.count,
                standing.skipped,
                utc(good as f64),
                store.path(&feed.id).display()
            );
            if !feed.credit.is_empty() {
                println!("  {}", feed.credit);
            }
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}

/// The built page: next to this program, or where a checkout builds it.
fn usual_page() -> PathBuf {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("page")));
    beside
        .filter(|page| page.join("index.html").is_file())
        .unwrap_or_else(|| "dist".into())
}

/// Serve the page to a browser on this computer, until stopped.
pub fn app(args: &[String]) -> Result<(), String> {
    let options = options(
        args,
        &[
            "--data",
            "--page",
            "--watch",
            "--port",
            "--station",
            "--recordings",
            "--stream",
        ],
    )?;
    if !options.names.is_empty() {
        return Err(USAGE.into());
    }
    let records = Records {
        folder: options
            .recordings
            .or_else(|| {
                Some(
                    options
                        .data
                        .clone()
                        .or_else(default_dir)?
                        .join("recordings"),
                )
            })
            .ok_or("name a folder for the recordings with --recordings")?,
        stream: options.stream.unwrap_or_else(default_stream),
        library: fathom_recordings::library_dir(),
    };
    let radio = options
        .data
        .clone()
        .or_else(default_dir)
        .map(|d| d.join("radio.json"));
    let keeper = Keeper::start(store(options.data)?, options.watch, Https::new()?, None)?;
    let page = options.page.unwrap_or_else(usual_page);
    // An address that was named stays. Otherwise the page can choose a radio.
    let station = options.station.map_or_else(
        || StationAt::from(Arc::new(chosen_radio(radio))),
        StationAt::from,
    );
    let port = options.port.unwrap_or(PORT);
    let app = App::start(keeper, Follower::at(station), records, &page, port)?;
    println!("Open http://{} in a browser. Ctrl+C stops it.", app.addr());
    loop {
        std::thread::park();
    }
}
