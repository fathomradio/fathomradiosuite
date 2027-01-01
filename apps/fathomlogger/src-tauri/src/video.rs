//! The map as a video stream while the window is open. Off until the operator
//! turns it on. The stream itself, and how a TV is told to play it, is in
//! `fathomlogger-video`.

use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::prelude::{Engine as _, BASE64_STANDARD};
use fathomlogger_video::dlna::{self, Doing, Player};
use fathomlogger_video::{is_key, new_key, Setup, Video, View, DEFAULT_PORT};

const PICTURE: &str = "data:image/png;base64,";

pub struct Stream {
    /// Keeps the secret part of the address, so that a program set up with it
    /// once finds the stream again.
    file: PathBuf,
    running: Mutex<Option<Video>>,
    /// Those that answered the last search.
    found: Mutex<Vec<Player>>,
    /// The one that was told to play, and the address it was told.
    tv: Mutex<Option<(Player, String)>>,
}

/// The TV that was told to play.
#[derive(Debug, serde::Serialize)]
pub struct Tv {
    id: String,
    name: String,
    /// Null when it does not answer.
    doing: Option<Doing>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The private addresses of this computer that a TV can reach.
pub fn addresses() -> Vec<Ipv4Addr> {
    fathomlogger_live::own_addresses()
        .into_iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        })
        .collect()
}

impl Stream {
    pub fn open(logbook: &Path) -> Self {
        Self {
            file: logbook.with_file_name("video-key"),
            running: Mutex::default(),
            found: Mutex::default(),
            tv: Mutex::default(),
        }
    }

    fn running(&self) -> MutexGuard<'_, Option<Video>> {
        lock(&self.running)
    }

    fn key(&self, fresh: bool) -> Result<String, String> {
        let kept = std::fs::read_to_string(&self.file).unwrap_or_default();
        if !fresh && is_key(kept.trim()) {
            return Ok(kept.trim().into());
        }
        let key = new_key()?;
        std::fs::write(&self.file, &key).map_err(|e| format!("{}: {e}", self.file.display()))?;
        Ok(key)
    }

    /// Starts, or starts again with another setup. `fresh` makes the old address useless.
    pub fn start(&self, setup: Setup, address: Ipv4Addr, fresh: bool) -> Result<(), String> {
        self.let_go();
        let mut running = self.running();
        *running = None;
        let at = SocketAddr::from((address, DEFAULT_PORT));
        let at = crate::screens::free_port(at);
        *running = Some(Video::start(at, &self.key(fresh)?, setup)?);
        Ok(())
    }

    /// The TV stops too. Nobody waits for its answer.
    fn let_go(&self) {
        if let Some((tv, url)) = lock(&self.tv).take() {
            std::thread::spawn(move || tv.stop(&url));
        }
    }

    /// Ask the network of `address` for TVs. This takes some seconds.
    pub fn look(&self, address: Ipv4Addr) -> Result<Vec<Player>, String> {
        let found = dlna::find(address)?;
        lock(&self.found).clone_from(&found);
        Ok(found)
    }

    /// Tell one of those that were found to play.
    pub fn play(&self, id: &str) -> Result<(), String> {
        let tv = lock(&self.found).iter().find(|p| p.id == id).cloned();
        let tv = tv.ok_or("Look for TVs again")?;
        let url = self.view().ok_or("Turn the video on first")?.stream;
        self.let_go();
        let url = tv.play(&url)?;
        *lock(&self.tv) = Some((tv, url));
        Ok(())
    }

    /// Null when none was told to play, or when it plays something else by now.
    pub fn tv(&self) -> Option<Tv> {
        let (tv, url) = lock(&self.tv).clone()?;
        let doing = tv.doing(&url).ok();
        if doing == Some(Doing::Other) {
            let mut now = lock(&self.tv);
            if now.as_ref().is_some_and(|n| n.0.id == tv.id) {
                *now = None;
            }
            return None;
        }
        Some(Tv {
            id: tv.id,
            name: tv.name,
            doing,
        })
    }

    pub fn tv_stop(&self) -> Result<(), String> {
        let told = lock(&self.tv).take();
        told.map_or(Ok(()), |(tv, url)| tv.stop(&url))
    }

    pub fn stop(&self) {
        self.let_go();
        *self.running() = None;
    }

    pub fn view(&self) -> Option<View> {
        self.running().as_ref().map(Video::view)
    }

    /// A PNG picture of the size that was chosen, as a data address.
    pub fn show(&self, picture: &str) -> Result<(), String> {
        let running = self.running();
        let Some(video) = running.as_ref() else {
            return Ok(());
        };
        video.show(&rgb(picture, video.size())?)
    }
}

fn rgb(picture: &str, (width, height): (usize, usize)) -> Result<Vec<u8>, String> {
    let odd = || "this is no picture for the video".to_string();
    let bytes = picture
        .strip_prefix(PICTURE)
        .and_then(|b| BASE64_STANDARD.decode(b).ok())
        .ok_or_else(odd)?;
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(|_| odd())?;
    let info = reader.info();
    if (info.width as usize, info.height as usize) != (width, height)
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(odd());
    }
    let mut points = vec![0; reader.output_buffer_size().ok_or_else(odd)?];
    let got = reader.next_frame(&mut points).map_err(|_| odd())?;
    match got.color_type {
        png::ColorType::Rgb => Ok(points),
        png::ColorType::Rgba => Ok(points
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect()),
        _ => Err(odd()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> String {
        let mut out = Vec::new();
        let mut to = png::Encoder::new(&mut out, width, height);
        to.set_color(png::ColorType::Rgba);
        let points = [10, 20, 30, 255].repeat((width * height) as usize);
        to.write_header()
            .unwrap()
            .write_image_data(&points)
            .unwrap();
        format!("{PICTURE}{}", BASE64_STANDARD.encode(out))
    }

    #[test]
    fn a_picture_of_the_right_size_is_taken_and_no_other() {
        assert_eq!(rgb(&png(4, 2), (4, 2)).unwrap(), [10, 20, 30].repeat(8));
        assert!(rgb(&png(4, 2), (2, 4)).is_err());
        assert!(rgb("data:image/png;base64,AAAA", (4, 2)).is_err());
        assert!(rgb("data:image/jpeg;base64,", (4, 2)).is_err());
    }

    #[test]
    fn the_address_stays_until_a_new_one_is_asked_for() {
        let folder = std::env::temp_dir().join(format!("fathom-video-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let stream = Stream::open(&folder.join("log.sqlite"));
        let first = stream.key(false).unwrap();
        assert_eq!(stream.key(false).unwrap(), first);
        assert_ne!(stream.key(true).unwrap(), first);
        std::fs::write(&stream.file, "../..").unwrap();
        assert!(is_key(&stream.key(false).unwrap()));
        assert_eq!(stream.view(), None);
        stream.show("anything while it is off").unwrap();
        assert!(stream.tv().is_none() && stream.tv_stop().is_ok());
        assert!(stream.play("uuid:1").is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
