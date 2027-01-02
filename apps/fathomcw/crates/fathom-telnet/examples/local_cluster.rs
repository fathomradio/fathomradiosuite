//! Interactive loopback fixture. No CAT, audio or external network clients.
use fathom_core::{format_cluster_spot_now, SkimQuality, Spot};
use fathom_telnet::{click_line, serve, LoggerDesk, QsyRequest, SpotHistory, TelnetIdentity};
use parking_lot::Mutex;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc,
};
use tokio::sync::broadcast;

#[tokio::main]
async fn main() -> Result<(), String> {
    let (spots, _) = broadcast::channel(32);
    let history = Arc::new(Mutex::new(SpotHistory::new()));
    let dial = Arc::new(Mutex::new(7000.0));
    let identity = TelnetIdentity {
        spotter: Arc::new(Mutex::new("N0CALL".into())),
        version: env!("CARGO_PKG_VERSION").into(),
        password: None,
        grid: "FN31".into(),
        qth: "simulation".into(),
        dial_khz: dial.clone(),
        logger: Arc::new(LoggerDesk::new()),
        stats: Arc::new(Mutex::new(Vec::new())),
    };
    let (tx, rx) = mpsc::channel::<QsyRequest>();
    std::thread::spawn(move || {
        for (hz, reply) in rx {
            *dial.lock() = hz / 1000.0;
            println!("Simulated dial {hz} Hz");
            let _ = reply.send(Ok(None));
        }
    });
    let (input, mut commands) = tokio::sync::mpsc::channel(8);
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if input.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let ready = Arc::new(AtomicBool::new(false));
    let clients = Arc::new(AtomicUsize::new(0));
    let server = serve(
        "127.0.0.1:7300".into(),
        spots.clone(),
        history.clone(),
        identity,
        ready.clone(),
        clients.clone(),
        Some(tx),
    );
    let fixture = async {
        while !ready.load(Ordering::Acquire) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        println!("Simulation ready on 127.0.0.1:7300. Commands: spot, click, status, quit");
        while let Some(cmd) = commands.recv().await {
            match cmd.trim() {
                "spot" => {
                    let line = format_cluster_spot_now(
                        "N0CALL",
                        &Spot {
                            callsign: "W1AMXY".into(),
                            frequency_khz: 7000.4,
                            rf_hz: 7_000_400.0,
                            frequency_hz: 400.0,
                            wpm: 18.0,
                            snr_db: 24.0,
                            time_utc: "0000".into(),
                            text: "CQ DE W1AMXY W1AMXY".into(),
                            confirmed: true,
                            copies: 2,
                            copies_needed: 2,
                            in_master: false,
                            stale: false,
                            quality: SkimQuality::Valid,
                        },
                    );
                    history.lock().push(line.clone());
                    let _ = spots.send(line);
                }
                "click" => {
                    let _ = spots.send(click_line("W1AMXY", 7000.4));
                }
                "status" => println!("Connections {}", clients.load(Ordering::Relaxed)),
                "quit" => break,
                _ => println!("Use spot, click, status or quit"),
            }
        }
        Ok(())
    };
    tokio::select! {result = server => result, result = fixture => result}
}
