use std::io::{Read, Write};
use std::net::TcpStream;

use super::*;

const KEY: &str = "0123456789abcdef01234567";
const SMALL: Setup = Setup {
    lines: 480,
    rate: 10,
};

fn video() -> Video {
    let video = Video::start("127.0.0.1:0".parse().unwrap(), KEY, SMALL).unwrap();
    let (width, height) = video.size();
    let rgb: Vec<u8> = (0..width * height)
        .flat_map(|n| {
            if n % width < width / 2 {
                [200, 40, 40]
            } else {
                [20, 40, 160]
            }
        })
        .collect();
    video.show(&rgb).unwrap();
    video
}

/// The head, and the body up to so many bytes.
fn ask(method: &str, url: &str, most: usize) -> (String, Vec<u8>) {
    let (host, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    let mut to = TcpStream::connect(host).unwrap();
    to.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(to, "{method} /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let (mut all, mut part) = (Vec::new(), [0; 4096]);
    while all.len() < most {
        let n = to.read(&mut part).unwrap();
        if n == 0 {
            break;
        }
        all.extend_from_slice(&part[..n]);
    }
    let cut = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8(all[..cut].to_vec()).unwrap(),
        all[cut + 4..].to_vec(),
    )
}

#[test]
fn a_player_gets_whole_packets_from_the_start() {
    let video = video();
    assert_eq!(video.view().watching, 0);
    let (head, body) = ask("GET", &video.view().stream, 30_000);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!((body[0], body[188], body[376]), (0x47, 0x47, 0x47));
    // The first packet is the list of programs, where a player starts.
    assert_eq!(&body[1..3], &[0x40, 0]);
    assert_eq!(video.view().problem, None);
}

#[test]
fn the_list_names_pieces_that_are_there_and_it_rests_when_nobody_watches() {
    let video = video();
    let list_at = video.view().list;
    let (_, list) = ask("GET", &list_at, usize::MAX);
    let list = String::from_utf8(list).unwrap();
    assert!(list.starts_with("#EXTM3U\n"), "{list}");
    let piece = list
        .lines()
        .find(|l| l.strip_suffix(".ts").is_some())
        .unwrap();
    let (head, body) = ask("GET", &list_at.replace("map.m3u8", piece), usize::MAX);
    assert!(head.starts_with("HTTP/1.1 200"));
    assert!(body.len() > 188 && body.len() % 188 == 0);
    assert_eq!(video.view().watching, 1);
    *lock(&video.inner.asked) = None;
    thread::sleep(Duration::from_millis(2_500));
    assert!(lock(&video.inner.pieces).all.is_empty());
}

#[test]
fn nothing_else_is_answered() {
    let video = video();
    let at = video.view().stream;
    let code = |method: &str, url: &str| ask(method, url, usize::MAX).0[9..12].to_string();
    assert_eq!(code("POST", &at), "405");
    assert_eq!(code("HEAD", &at), "200");
    let (tv, _) = ask("HEAD", &at.replace(".ts", ".mpg"), usize::MAX);
    assert!(tv.contains("video/mpeg") && tv.contains("DLNA.ORG_OP=00"));
    assert_eq!(code("GET", &at.replace(KEY, "0123")), "404");
    assert_eq!(code("GET", &at.replace("map.ts", "../x")), "404");
    assert_eq!(code("GET", &at.replace("map.ts", "99.ts")), "404");
    assert_eq!(code("GET", &format!("http://{}/", video.inner.addr)), "404");
}

#[test]
fn only_near_addresses_and_only_what_is_offered() {
    let open = |at: &str, setup| Video::start(at.parse().unwrap(), KEY, setup).map(drop);
    assert!(open("0.0.0.0:0", SMALL).is_err());
    assert!(open("203.0.113.5:0", SMALL).is_err());
    // A private address is taken, but this one is none of this computer.
    let said = open("10.255.255.254:0", SMALL).unwrap_err();
    assert!(said.contains("no longer has"), "{said}");
    assert!(open(
        "127.0.0.1:0",
        Setup {
            lines: 481,
            rate: 5
        }
    )
    .is_err());
    assert!(open(
        "127.0.0.1:0",
        Setup {
            lines: 480,
            rate: 31
        }
    )
    .is_err());
    let video = video();
    assert!(video.show(&[0; 30]).is_err());
    assert!(is_key(&new_key().unwrap()) && !is_key("../0123456789abcdef01234"));
    assert_ne!(new_key(), new_key());
}

/// For a look with other programs: `cargo test -p fathomlogger-video -- --ignored --nocapture`.
#[test]
#[ignore = "stays open for 40 seconds"]
fn stays_open() {
    let lines = std::env::var("LINES_OF").map_or(1080, |l| l.parse().unwrap());
    let setup = Setup { lines, rate: 30 };
    let video = Video::start(
        "127.0.0.1:7359".parse().unwrap(),
        &new_key().unwrap(),
        setup,
    )
    .unwrap();
    let (w, h) = video.size();
    let noise = |n: usize| {
        [
            (n * 7 % 251) as u8,
            (n / w % 200) as u8,
            (n % w * 255 / w) as u8,
        ]
    };
    video
        .show(&(0..w * h).flat_map(noise).collect::<Vec<_>>())
        .unwrap();
    std::fs::write(std::env::temp_dir().join("video.txt"), video.view().stream).unwrap();
    thread::sleep(Duration::from_secs(40));
}
