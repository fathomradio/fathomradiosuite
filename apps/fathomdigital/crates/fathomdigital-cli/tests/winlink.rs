//! `fathomdigital winlink`, without a gateway.

use fathomdigital_cli::winlink;

fn run(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let dir = dir.to_str().unwrap();
    let place = ["--dir", dir];
    let args = args.iter().chain(&place).map(ToString::to_string);
    let mut out = Vec::new();
    winlink::run(&args.collect::<Vec<String>>(), &mut out)?;
    Ok(String::from_utf8(out).unwrap())
}

#[test]
fn messages_wait_and_nothing_connects_until_it_is_allowed() {
    let dir = std::env::temp_dir().join(format!("winlink-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("plan.txt");
    std::fs::write(&file, "At seven.").unwrap();
    let book = dir.join("book");
    let run = |args: &[&str]| run(&book, args);

    let write = ["write", "--call", "n0call", "--to", "K1ABC,a@example.org"];
    let more = ["--subject", "Net", "--attach", file.to_str().unwrap(), "Hi"];
    let said = run(&[&write[..], &more].concat()).unwrap();
    assert_eq!(said, "message 1 waits; nothing was sent\n");
    let place = ["position", "--call", "N0CALL", "--lat", "-1.5"];
    assert!(run(&place).is_err(), "half a position");
    run(&[&place[..], &["--lon", "2.25", "camp"]].concat()).unwrap();
    let list = run(&["list"]).unwrap();
    assert!(list.starts_with("internet off\n1\tto K1ABC,SMTP:a@example.org\tNet\twaits"));
    assert!(list.contains("2\tto QTH\tPOSITION REPORT\twaits"), "{list}");
    let shown = run(&["show", "1"]).unwrap();
    assert!(
        shown.contains("File 1: plan.txt, 9 bytes\n\nHi\n"),
        "{shown}"
    );
    let out = dir.join("out.txt");
    run(&["save", "1", "1", out.to_str().unwrap()]).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), b"At seven.");

    // Port 9 of this computer would refuse in other words.
    let connect = ["connect", "internet", "--call", "N0CALL"];
    let why = run(&[&connect[..], &["--server", "127.0.0.1:9"]].concat()).unwrap_err();
    assert!(why.contains("turned off"), "{why}");
    let far = ["connect", "packet", "K1ABC", "--call", "N0CALL", "--tnc"];
    assert!(run(&[&far[..], &["192.0.2.1:8000"]].concat()).is_err());
    assert!(run(&["wait", "internet", "--call", "N0CALL"]).is_err());
    let wait = ["wait", "packet", "--call", "N0CALL", "--tnc"];
    assert!(run(&[&wait[..], &["192.0.2.1:8000"]].concat()).is_err());
    run(&["remove", "1"]).unwrap();
    assert!(run(&["show", "1"]).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}
