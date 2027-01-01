//! The map as a video stream while the window is open. Off until the operator
//! turns it on. The stream itself is in `fathomlogger-video`.

use std::io::Cursor;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::prelude::{Engine as _, BASE64_STANDARD};
use fathomlogger_video::{is_key, new_key, Setup, Video, View, DEFAULT_PORT};

const PICTURE: &str = "data:image/png;base64,";

pub struct Stream {
    /// Keeps the secret part of the address, so that a program set up with it
    /// once finds the stream again.
    file: PathBuf,
    running: Mutex<Option<Video>>,
}

impl Stream {
    pub fn open(logbook: &Path) -> Self {
        Self {
            file: logbook.with_file_name("video-key"),
            running: Mutex::default(),
        }
    }

    fn running(&self) -> MutexGuard<'_, Option<Video>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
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
    pub fn start(&self, setup: Setup, fresh: bool) -> Result<(), String> {
        let mut running = self.running();
        *running = None;
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT));
        let at = crate::screens::free_port(at);
        *running = Some(Video::start(at, &self.key(fresh)?, setup)?);
        Ok(())
    }

    pub fn stop(&self) {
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
        std::fs::remove_dir_all(folder).unwrap();
    }
}
