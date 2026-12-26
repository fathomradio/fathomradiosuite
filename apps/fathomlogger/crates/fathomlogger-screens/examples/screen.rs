//! Serves the page with a map and lines from two files, for looking at it in a
//! browser: `cargo run -p fathomlogger-screens --example screen -- FOLDER MAP.svg SPOTS.json`.
//! `SCREEN_AT` names another address than loopback. Prints the address and a
//! code, and accepts every screen that sends it. With `SCREEN_LOG` it
//! shows a made-up log instead.

use std::path::Path;
use std::time::Duration;

use fathomlogger_screens::{Book, Contact, Screens, Show, Written, DEFAULT_PORT};

fn made_up(text: &str, most: usize) -> Result<Vec<Contact>, String> {
    let calls = ["K1ABC", "K1ABD", "N0CALL/P"];
    let all = (0..180).map(|n| Contact {
        date: "2026-12-17".into(),
        time: format!("{:02}{:02}", 23 - n / 60, 59 - n % 60),
        call: calls[n % 3].into(),
        band: "20M".into(),
        mode: "CW".into(),
        sent: "599".into(),
        received: "579".into(),
        place: if n % 3 == 2 { "US-0001" } else { "" }.into(),
    });
    let wanted = text.to_uppercase();
    Ok(all
        .filter(|c| c.call.contains(&wanted))
        .take(most)
        .collect())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, map, spots] = args.as_slice() else {
        return Err("give a folder, a map and a file of spots".into());
    };
    let read = |path: &str| std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"));
    let at = std::env::var("SCREEN_AT").unwrap_or_else(|_| format!("127.0.0.1:{DEFAULT_PORT}"));
    let at = at.parse().map_err(|e| format!("{at}: {e}"))?;
    let book = Book {
        log: Box::new(made_up),
        write: Box::new(|entry| Written::Saved(format!("{}, not really", entry.call))),
        dial: Box::new(|| None),
    };
    let screens = Screens::start(at, Path::new(folder), book)?;
    screens.invite(true)?;
    let view = screens.view();
    println!(
        "{} {}",
        view.address,
        view.invitation.map_or(String::new(), |i| i.code)
    );
    loop {
        let lines = serde_json::from_str(&read(spots)?).map_err(|e| e.to_string())?;
        screens.show(Some(read(map)?), lines)?;
        for asking in screens.view().asking {
            println!(
                "{} accepted: {}",
                asking.name,
                screens.decide(&asking.id, true)
            );
            if std::env::var_os("SCREEN_LOG").is_some() {
                let _ = screens.choose(&asking.id, Show::Log);
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
