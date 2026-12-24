//! Serves the page with a map and lines from two files, for looking at it in a
//! browser: `cargo run -p fathomlogger-screens --example screen -- FOLDER MAP.svg SPOTS.json`.
//! `SCREEN_AT` names another address than loopback. Prints the address and a
//! code, and accepts every screen that sends it.

use std::path::Path;
use std::time::Duration;

use fathomlogger_screens::{Screens, DEFAULT_PORT};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, map, spots] = args.as_slice() else {
        return Err("give a folder, a map and a file of spots".into());
    };
    let read = |path: &str| std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"));
    let at = std::env::var("SCREEN_AT").unwrap_or_else(|_| format!("127.0.0.1:{DEFAULT_PORT}"));
    let at = at.parse().map_err(|e| format!("{at}: {e}"))?;
    let screens = Screens::start(at, Path::new(folder))?;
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
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
