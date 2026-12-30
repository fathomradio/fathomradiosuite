// SPDX-License-Identifier: GPL-2.0-or-later

//! ALSA devices, with the library loaded at run time.
//!
//! Only the simple PCM calls are used: open, one call that sets format,
//! channels, rate and buffering, then blocking reads or writes. The
//! device is asked for one channel in 32-bit float; where it cannot do
//! that, two channels, then 16-bit samples. With two channels, capture
//! keeps the left channel and playback sends the same audio on both.

use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::io;
use std::ptr;
use std::sync::OnceLock;

use libloading::Library;

use crate::{Capture, DeviceConfig, DeviceInfo, Playback};

/// File name of the ALSA library.
const LIBRARY: &str = "libasound.so.2";

const STREAM_PLAYBACK: c_int = 0;
const STREAM_CAPTURE: c_int = 1;
const FORMAT_S16_LE: c_int = 2;
const FORMAT_FLOAT_LE: c_int = 14;
const ACCESS_RW_INTERLEAVED: c_int = 3;
/// Errno values the PCM calls return, negated.
const EPIPE: c_int = 32;
const ESTRPIPE: c_int = 86;
const EINTR: c_int = 4;
const EAGAIN: c_int = 11;

type Handle = *mut c_void;

/// The functions used from the library.
struct Api {
    _lib: Library,
    open: unsafe extern "C" fn(*mut Handle, *const c_char, c_int, c_int) -> c_int,
    set_params: unsafe extern "C" fn(Handle, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
    readi: unsafe extern "C" fn(Handle, *mut c_void, c_ulong) -> c_long,
    writei: unsafe extern "C" fn(Handle, *const c_void, c_ulong) -> c_long,
    recover: unsafe extern "C" fn(Handle, c_int, c_int) -> c_int,
    prepare: unsafe extern "C" fn(Handle) -> c_int,
    drain: unsafe extern "C" fn(Handle) -> c_int,
    close: unsafe extern "C" fn(Handle) -> c_int,
    strerror: unsafe extern "C" fn(c_int) -> *const c_char,
    name_hint: unsafe extern "C" fn(c_int, *const c_char, *mut *mut *mut c_void) -> c_int,
    name_get_hint: unsafe extern "C" fn(*const c_void, *const c_char) -> *mut c_char,
    name_free_hint: unsafe extern "C" fn(*mut *mut c_void) -> c_int,
}

extern "C" {
    /// The C library's `free`, for strings ALSA allocates.
    fn free(p: *mut c_void);
}

fn api() -> io::Result<&'static Api> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(load)
        .as_ref()
        .map_err(|e| io::Error::new(io::ErrorKind::NotFound, e.clone()))
}

fn load() -> Result<Api, String> {
    // SAFETY: loading ALSA runs only its library constructors, which
    // have no preconditions.
    let lib = unsafe { Library::new(LIBRARY) }
        .map_err(|e| format!("ALSA is not installed ({LIBRARY}: {e})"))?;
    macro_rules! symbol {
        ($name:literal) => {
            // SAFETY: the field's type is the C signature of this ALSA
            // function, from the ALSA headers.
            *unsafe { lib.get(concat!($name, "\0").as_bytes()) }
                .map_err(|e| format!("{LIBRARY} lacks {}: {e}", $name))?
        };
    }
    Ok(Api {
        open: symbol!("snd_pcm_open"),
        set_params: symbol!("snd_pcm_set_params"),
        readi: symbol!("snd_pcm_readi"),
        writei: symbol!("snd_pcm_writei"),
        recover: symbol!("snd_pcm_recover"),
        prepare: symbol!("snd_pcm_prepare"),
        drain: symbol!("snd_pcm_drain"),
        close: symbol!("snd_pcm_close"),
        strerror: symbol!("snd_strerror"),
        name_hint: symbol!("snd_device_name_hint"),
        name_get_hint: symbol!("snd_device_name_get_hint"),
        name_free_hint: symbol!("snd_device_name_free_hint"),
        _lib: lib,
    })
}

fn error(api: &Api, what: &str, code: c_int) -> io::Error {
    // SAFETY: snd_strerror returns a static string for any code.
    let text = unsafe { CStr::from_ptr((api.strerror)(code)) }.to_string_lossy();
    let kind = match -code {
        2 | 19 => io::ErrorKind::NotFound,
        16 => io::ErrorKind::ResourceBusy,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("{what}: {text}"))
}

/// Every PCM device ALSA lists.
pub(crate) fn devices() -> io::Result<Vec<DeviceInfo>> {
    let api = api()?;
    let mut hints: *mut *mut c_void = ptr::null_mut();
    // SAFETY: `hints` receives a null-terminated array that is freed below.
    let code = unsafe { (api.name_hint)(-1, c"pcm".as_ptr(), &mut hints) };
    if code < 0 {
        return Err(error(api, "listing devices", code));
    }
    let take = |hint: *const c_void, id: &CStr| -> Option<String> {
        // SAFETY: `hint` is an entry of the array; the result is a
        // malloc'd string or null.
        let p = unsafe { (api.name_get_hint)(hint, id.as_ptr()) };
        if p.is_null() {
            return None;
        }
        // SAFETY: `p` is a valid C string until it is freed here.
        let text = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        // SAFETY: ALSA allocated `p` with malloc for the caller to free.
        unsafe { free(p.cast()) };
        Some(text)
    };
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        // SAFETY: the array ends with a null entry.
        let hint = unsafe { *hints.add(i) };
        if hint.is_null() {
            break;
        }
        i += 1;
        let Some(name) = take(hint, c"NAME") else {
            continue;
        };
        if name == "null" {
            continue;
        }
        let description = take(hint, c"DESC")
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let io_id = take(hint, c"IOID");
        out.push(DeviceInfo {
            name,
            description,
            input: io_id.as_deref() != Some("Output"),
            output: io_id.as_deref() != Some("Input"),
        });
    }
    // SAFETY: frees the array returned above, once.
    unsafe { (api.name_free_hint)(hints) };
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Capture,
    Playback,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    F32,
    S16,
}

/// An open PCM device, in one direction.
pub(crate) struct Pcm {
    api: &'static Api,
    handle: Handle,
    name: String,
    rate: u32,
    channels: usize,
    format: Format,
    /// Interleaved samples as the device takes them.
    raw: Vec<u8>,
}

// SAFETY: an ALSA PCM handle may be used from any thread, one at a
// time; `Pcm` owns its handle and needs `&mut self` to use it.
unsafe impl Send for Pcm {}

impl Pcm {
    pub(crate) fn open(config: &DeviceConfig, direction: Direction) -> io::Result<Self> {
        let api = api()?;
        let name = CString::new(config.name.as_str())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad device name"))?;
        let stream = match direction {
            Direction::Capture => STREAM_CAPTURE,
            Direction::Playback => STREAM_PLAYBACK,
        };
        let latency_us = c_uint::try_from(config.latency.as_micros()).unwrap_or(c_uint::MAX);
        let what = |verb: &str| format!("{verb} {}", config.name);
        let mut last = None;
        for channels in [1u32, 2] {
            for format in [Format::F32, Format::S16] {
                let mut handle: Handle = ptr::null_mut();
                // SAFETY: `handle` receives a new PCM handle on success.
                let code = unsafe { (api.open)(&mut handle, name.as_ptr(), stream, 0) };
                if code < 0 {
                    return Err(error(api, &what("opening"), code));
                }
                let alsa_format = match format {
                    Format::F32 => FORMAT_FLOAT_LE,
                    Format::S16 => FORMAT_S16_LE,
                };
                // SAFETY: `handle` is open.
                let code = unsafe {
                    (api.set_params)(
                        handle,
                        alsa_format,
                        ACCESS_RW_INTERLEAVED,
                        channels,
                        config.rate,
                        1,
                        latency_us,
                    )
                };
                if code >= 0 {
                    return Ok(Self {
                        api,
                        handle,
                        name: config.name.clone(),
                        rate: config.rate,
                        channels: channels as usize,
                        format,
                        raw: Vec::new(),
                    });
                }
                last = Some(code);
                // SAFETY: `handle` is open and closed once.
                unsafe { (api.close)(handle) };
            }
        }
        Err(error(
            api,
            &format!("{} at {} Hz", what("setting up"), config.rate),
            last.unwrap_or(-22),
        ))
    }

    fn bytes_per_frame(&self) -> usize {
        self.channels
            * match self.format {
                Format::F32 => 4,
                Format::S16 => 2,
            }
    }

    /// Recover from an overrun, underrun or suspend, or fail.
    fn recover(&mut self, code: c_int, what: &str) -> io::Result<()> {
        if code == -EINTR || code == -EAGAIN {
            return Ok(());
        }
        if code != -EPIPE && code != -ESTRPIPE {
            return Err(error(self.api, &format!("{what} {}", self.name), code));
        }
        // SAFETY: `handle` is open.
        let fixed = unsafe { (self.api.recover)(self.handle, code, 1) };
        if fixed < 0 {
            return Err(error(self.api, &format!("{what} {}", self.name), fixed));
        }
        Ok(())
    }
}

impl Capture for Pcm {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut [f32]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let frame = self.bytes_per_frame();
        self.raw.resize(out.len() * frame, 0);
        let got = loop {
            // SAFETY: `raw` holds `out.len()` frames.
            let n = unsafe {
                (self.api.readi)(
                    self.handle,
                    self.raw.as_mut_ptr().cast(),
                    out.len() as c_ulong,
                )
            };
            if n > 0 {
                break n as usize;
            }
            if n < 0 {
                // An overrun inside ALSA: the device lost samples before
                // they could be read. Restart and say so.
                let code = n as c_int;
                self.recover(code, "reading")?;
                if code == -EPIPE {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        format!("{} overran; samples were lost", self.name),
                    ));
                }
            }
        };
        for (i, x) in out[..got].iter_mut().enumerate() {
            let at = i * frame;
            *x = match self.format {
                Format::F32 => f32::from_le_bytes([
                    self.raw[at],
                    self.raw[at + 1],
                    self.raw[at + 2],
                    self.raw[at + 3],
                ]),
                Format::S16 => {
                    f32::from(i16::from_le_bytes([self.raw[at], self.raw[at + 1]])) / 32768.0
                }
            };
        }
        Ok(got)
    }
}

impl Playback for Pcm {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let frame = self.bytes_per_frame();
        self.raw.clear();
        for &x in samples {
            let x = x.clamp(-1.0, 1.0);
            for _ in 0..self.channels {
                match self.format {
                    Format::F32 => self.raw.extend_from_slice(&x.to_le_bytes()),
                    Format::S16 => {
                        let v = (x * 32767.0).round() as i16;
                        self.raw.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        let mut done = 0;
        while done < samples.len() {
            // SAFETY: `raw` holds `samples.len()` frames from `done` on.
            let n = unsafe {
                (self.api.writei)(
                    self.handle,
                    self.raw[done * frame..].as_ptr().cast(),
                    (samples.len() - done) as c_ulong,
                )
            };
            if n >= 0 {
                done += n as usize;
            } else {
                // An underrun between overs is normal: the device ran
                // dry while there was nothing to send.
                self.recover(n as c_int, "playing to")?;
            }
        }
        Ok(())
    }

    fn drain(&mut self) -> io::Result<()> {
        // SAFETY: `handle` is open.
        let code = unsafe { (self.api.drain)(self.handle) };
        if code < 0 && code != -EPIPE {
            return Err(error(self.api, &format!("draining {}", self.name), code));
        }
        // Draining stops the device; make it ready for the next over.
        // SAFETY: `handle` is open.
        let code = unsafe { (self.api.prepare)(self.handle) };
        if code < 0 {
            return Err(error(self.api, &format!("restarting {}", self.name), code));
        }
        Ok(())
    }
}

impl Drop for Pcm {
    fn drop(&mut self) {
        // SAFETY: `handle` is open and closed once, here.
        unsafe { (self.api.close)(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// ALSA's `null` device needs no sound card. Skipped where ALSA is
    /// not installed.
    fn null_device() -> Option<DeviceConfig> {
        api().ok()?;
        let mut config = DeviceConfig::new("null");
        config.latency = Duration::from_millis(50);
        Some(config)
    }

    #[test]
    fn the_null_device_records_and_plays() {
        let Some(config) = null_device() else {
            return;
        };
        let mut rec = Pcm::open(&config, Direction::Capture).unwrap();
        let mut buf = vec![1.0f32; 480];
        let n = Capture::read(&mut rec, &mut buf).unwrap();
        assert!(n > 0);
        let mut play = Pcm::open(&config, Direction::Playback).unwrap();
        let start = Instant::now();
        Playback::write(&mut play, &vec![0.1; 4800]).unwrap();
        play.drain().unwrap();
        Playback::write(&mut play, &vec![0.1; 480]).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_missing_device_is_an_error_not_a_panic() {
        if api().is_err() {
            return;
        }
        let config = DeviceConfig::new("no-such-device-here");
        assert!(Pcm::open(&config, Direction::Capture).is_err());
    }

    #[test]
    fn listing_devices_works_without_a_card() {
        if api().is_err() {
            return;
        }
        let list = devices().unwrap();
        assert!(list.iter().all(|d| !d.name.is_empty()));
    }
}
