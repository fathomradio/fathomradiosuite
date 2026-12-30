// SPDX-License-Identifier: GPL-2.0-or-later

#![allow(unsafe_code)]

//! A small loader for libhamlib.
//!
//! The library is LGPL-2.1-or-later and is opened at runtime. This crate
//! is GPL-2.0-or-later and does not link Hamlib at build time. When the shared
//! library is absent, [`DynamicHamlib::open`] fails and names `rigctld`
//! as the path that does not need the library.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};

use libloading::{Library, Symbol};

/// Which radio to open, and where it is attached.
#[derive(Clone, Debug)]
pub struct HamlibOptions {
    /// Hamlib model number. Model 1 is the dummy radio.
    pub model: u32,
    /// Serial device or `host:port`. Empty keeps the library default.
    pub port: String,
    /// Serial speed. Zero keeps the default.
    pub baud: u32,
}

impl Default for HamlibOptions {
    fn default() -> Self {
        Self {
            model: 1,
            port: String::new(),
            baud: 0,
        }
    }
}

#[repr(C)]
struct OpaqueRig {
    _private: [u8; 0],
}

/// A radio opened through a dynamically loaded libhamlib.
pub struct DynamicHamlib {
    lib: Library,
    raw: *mut OpaqueRig,
    passive_rx: bool,
}

unsafe impl Send for DynamicHamlib {}

impl DynamicHamlib {
    /// Load libhamlib and open `options`. The session starts passive.
    ///
    /// # Errors
    ///
    /// The shared library is missing, or Hamlib rejected the open. A missing
    /// library tells the caller to use a separate rigctld.
    pub fn open(options: &HamlibOptions) -> Result<Self, String> {
        let lib = load_hamlib()?;
        let raw = unsafe { rig_init(&lib, options.model)? };
        let radio = Self {
            lib,
            raw,
            passive_rx: true,
        };
        if !options.port.is_empty() {
            radio.set_conf("rig_pathname", &options.port)?;
        }
        if options.baud > 0 {
            radio.set_conf("serial_speed", &options.baud.to_string())?;
        }
        let rc = unsafe { radio.call1("rig_open", radio.raw) };
        if rc != 0 {
            return Err(format!("hamlib rig_open: {}", err_string(rc)));
        }
        Ok(radio)
    }

    /// Passive receive refuses PTT calls before they reach the library.
    pub fn set_passive_rx(&mut self, passive: bool) {
        self.passive_rx = passive;
    }

    /// Whether PTT is refused.
    #[must_use]
    pub fn is_passive_rx(&self) -> bool {
        self.passive_rx
    }

    /// Arm transmit.
    pub fn arm_transmit(&mut self) {
        self.passive_rx = false;
    }

    /// Dial frequency in hertz.
    ///
    /// # Errors
    ///
    /// Hamlib could not read the frequency.
    pub fn frequency_hz(&self) -> Result<f64, String> {
        unsafe {
            let get: Symbol<unsafe extern "C" fn(*mut OpaqueRig, u32, *mut f64) -> c_int> =
                self.symbol(b"rig_get_freq\0")?;
            let mut freq = 0.0;
            let rc = get(self.raw, 1, &mut freq);
            check(rc, "get frequency")?;
            Ok(freq)
        }
    }

    /// Set the dial.
    ///
    /// # Errors
    ///
    /// Hamlib rejected the frequency.
    pub fn set_frequency_hz(&self, hz: f64) -> Result<(), String> {
        unsafe {
            let set: Symbol<unsafe extern "C" fn(*mut OpaqueRig, u32, f64) -> c_int> =
                self.symbol(b"rig_set_freq\0")?;
            check(set(self.raw, 1, hz), "set frequency")
        }
    }

    /// Mode name from `rig_strrmode`.
    ///
    /// # Errors
    ///
    /// Hamlib could not read the mode.
    pub fn mode_name(&self) -> Result<String, String> {
        unsafe {
            let get: Symbol<
                unsafe extern "C" fn(*mut OpaqueRig, u32, *mut u64, *mut i64) -> c_int,
            > = self.symbol(b"rig_get_mode\0")?;
            let mut mode = 0u64;
            let mut width = 0i64;
            let rc = get(self.raw, 1, &mut mode, &mut width);
            check(rc, "get mode")?;
            let name: Symbol<unsafe extern "C" fn(u64) -> *const c_char> =
                self.symbol(b"rig_strrmode\0")?;
            let ptr = name(mode);
            if ptr.is_null() {
                Ok("UNKNOWN".into())
            } else {
                Ok(CStr::from_ptr(ptr).to_string_lossy().into_owned())
            }
        }
    }

    /// Read PTT. Refused while passive, before the library is called.
    ///
    /// # Errors
    ///
    /// The session is passive, or Hamlib could not read PTT.
    pub fn ptt(&self) -> Result<bool, String> {
        if self.passive_rx {
            return Err(passive_error());
        }
        unsafe {
            let get: Symbol<unsafe extern "C" fn(*mut OpaqueRig, u32, *mut c_int) -> c_int> =
                self.symbol(b"rig_get_ptt\0")?;
            let mut ptt = 0;
            check(get(self.raw, 1, &mut ptt), "get ptt")?;
            Ok(ptt != 0)
        }
    }

    /// Set PTT. Refused while passive, before the library is called.
    ///
    /// # Errors
    ///
    /// The session is passive, or Hamlib rejected the command.
    pub fn set_ptt(&self, on: bool) -> Result<(), String> {
        if self.passive_rx {
            return Err(passive_error());
        }
        unsafe {
            let set: Symbol<unsafe extern "C" fn(*mut OpaqueRig, u32, c_int) -> c_int> =
                self.symbol(b"rig_set_ptt\0")?;
            check(set(self.raw, 1, c_int::from(on)), "set ptt")
        }
    }

    fn symbol<T>(&self, name: &[u8]) -> Result<Symbol<'_, T>, String> {
        // SAFETY: `name` is a NUL-terminated C string chosen by this module.
        // The symbol is used before `self.lib` is dropped.
        unsafe { self.lib.get(name) }.map_err(|err| format!("{err}; use a separate rigctld"))
    }

    fn set_conf(&self, name: &str, value: &str) -> Result<(), String> {
        let c_name = CString::new(name).map_err(|_| "bad conf name".to_string())?;
        let c_value = CString::new(value).map_err(|_| "bad conf value".to_string())?;
        unsafe {
            let lookup: Symbol<unsafe extern "C" fn(*mut OpaqueRig, *const c_char) -> i64> =
                self.symbol(b"rig_token_lookup\0")?;
            let token = lookup(self.raw, c_name.as_ptr());
            if token == 0 {
                return Err(format!(
                    "hamlib has no '{name}' setting; use a separate rigctld"
                ));
            }
            let set: Symbol<unsafe extern "C" fn(*mut OpaqueRig, i64, *const c_char) -> c_int> =
                self.symbol(b"rig_set_conf\0")?;
            check(set(self.raw, token, c_value.as_ptr()), name)
        }
    }

    unsafe fn call1(&self, name: &str, raw: *mut OpaqueRig) -> c_int {
        let symbol_name = format!("{name}\0");
        let Ok(func) = self
            .lib
            .get::<unsafe extern "C" fn(*mut OpaqueRig) -> c_int>(symbol_name.as_bytes())
        else {
            return -1;
        };
        func(raw)
    }
}

impl Drop for DynamicHamlib {
    fn drop(&mut self) {
        if self.raw.is_null() {
            return;
        }
        unsafe {
            if let Ok(close) = self
                .lib
                .get::<unsafe extern "C" fn(*mut OpaqueRig) -> c_int>(b"rig_close\0")
            {
                close(self.raw);
            }
            if let Ok(cleanup) = self
                .lib
                .get::<unsafe extern "C" fn(*mut OpaqueRig) -> c_int>(b"rig_cleanup\0")
            {
                cleanup(self.raw);
            }
        }
        self.raw = std::ptr::null_mut();
    }
}

fn load_hamlib() -> Result<Library, String> {
    let names: &[&str] = if cfg!(windows) {
        &["libhamlib-4.dll", "hamlib.dll"]
    } else if cfg!(target_os = "macos") {
        &["libhamlib.dylib", "libhamlib.4.dylib"]
    } else {
        &["libhamlib.so.4", "libhamlib.so"]
    };
    let mut errors = Vec::new();
    for name in names {
        // SAFETY: the name is a library filename, not a path from the radio.
        // Failure leaves the process unchanged.
        match unsafe { Library::new(*name) } {
            Ok(lib) => return Ok(lib),
            Err(err) => errors.push(format!("{name}: {err}")),
        }
    }
    Err(format!(
        "Hamlib is not loaded ({}); use a separate rigctld",
        errors.join("; ")
    ))
}

unsafe fn rig_init(lib: &Library, model: u32) -> Result<*mut OpaqueRig, String> {
    let init: Symbol<unsafe extern "C" fn(u32) -> *mut OpaqueRig> = lib
        .get(b"rig_init\0")
        .map_err(|err| format!("{err}; use a separate rigctld"))?;
    let raw = init(model);
    if raw.is_null() {
        Err(format!(
            "hamlib rig_init({model}) failed; use a separate rigctld"
        ))
    } else {
        Ok(raw)
    }
}

fn check(rc: c_int, what: &str) -> Result<(), String> {
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("hamlib {what}: {}", err_string(rc)))
    }
}

fn passive_error() -> String {
    "passive receive does not send PTT or the rigctl t command".into()
}

fn err_string(rc: c_int) -> String {
    const MESSAGES: [&str; 23] = [
        "Command completed successfully",
        "Invalid parameter",
        "Invalid configuration",
        "Memory shortage",
        "Feature not implemented",
        "Communication timed out",
        "IO error",
        "Internal Hamlib error",
        "Protocol error",
        "Command rejected by the rig",
        "Command performed, but arg truncated",
        "Feature not available",
        "Target VFO unaccessible",
        "Communication bus error",
        "Communication bus collision",
        "NULL RIG handle or invalid pointer parameter",
        "Invalid VFO",
        "Argument out of domain of func",
        "Function deprecated",
        "Security error",
        "Rig is not powered on",
        "Limit exceeded",
        "Access denied",
    ];
    let code = rc.unsigned_abs() as usize;
    MESSAGES.get(code).copied().unwrap_or("error").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_library_names_rigctld_and_passive_ptt_is_refused() {
        match DynamicHamlib::open(&HamlibOptions::default()) {
            Ok(radio) => {
                assert!(radio.is_passive_rx());
                let err = radio.set_ptt(true).unwrap_err();
                assert!(err.contains("passive"), "{err}");
            }
            Err(err) => assert!(err.contains("rigctld"), "{err}"),
        }
    }

    #[test]
    fn hamlib_errors_stay_short() {
        assert_eq!(err_string(-6), "IO error");
        assert_eq!(err_string(-99), "error");
    }
}
