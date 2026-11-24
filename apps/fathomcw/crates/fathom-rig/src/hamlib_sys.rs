//! A small safe wrapper around libhamlib. The library is LGPL-2.1-or-later
//! and is linked dynamically; Fathom itself stays MIT.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_long};

const RIG_VFO_A: u32 = 1;
const RIG_MODE_CW: u64 = 2;

#[repr(C)]
struct OpaqueRig {
    _private: [u8; 0],
}

#[repr(C)]
struct RigCaps {
    rig_model: u32,
    model_name: *const c_char,
    mfg_name: *const c_char,
}

#[link(name = "hamlib")]
unsafe extern "C" {
    fn rig_set_debug(debug_level: c_int);
    fn rig_init(model: u32) -> *mut OpaqueRig;
    fn rig_open(rig: *mut OpaqueRig) -> c_int;
    fn rig_close(rig: *mut OpaqueRig) -> c_int;
    fn rig_cleanup(rig: *mut OpaqueRig) -> c_int;
    fn rig_set_freq(rig: *mut OpaqueRig, vfo: u32, freq: f64) -> c_int;
    fn rig_get_freq(rig: *mut OpaqueRig, vfo: u32, freq: *mut f64) -> c_int;
    fn rig_set_mode(rig: *mut OpaqueRig, vfo: u32, mode: u64, width: i64) -> c_int;
    fn rig_get_mode(rig: *mut OpaqueRig, vfo: u32, mode: *mut u64, width: *mut i64) -> c_int;
    fn rig_set_conf(rig: *mut OpaqueRig, token: c_long, val: *const c_char) -> c_int;
    fn rig_token_lookup(rig: *mut OpaqueRig, name: *const c_char) -> c_long;
    fn rig_get_caps(model: u32) -> *const RigCaps;
    fn rigerror(errnum: c_int) -> *const c_char;
    fn rig_strrmode(mode: u64) -> *const c_char;
    static hamlib_version2: *const c_char;
}

pub struct Rig {
    raw: *mut OpaqueRig,
    model: u32,
}

unsafe impl Send for Rig {}

impl Rig {
    pub fn open(model: u32, port: &str, baud: u32) -> Result<Self, String> {
        unsafe {
            rig_set_debug(0);
            let raw = rig_init(model);
            if raw.is_null() {
                return Err(format!("hamlib rig_init({model}) failed"));
            }
            if !port.is_empty() {
                set_conf(raw, "rig_pathname", port)?;
            }
            if baud > 0 {
                set_conf(raw, "serial_speed", &baud.to_string())?;
            }
            // Default Hamlib timeouts are several seconds. A dead TCP port must not sit there.
            let _ = set_conf_if_present(raw, "timeout", "300");
            let _ = set_conf_if_present(raw, "retry", "0");
            let rc = rig_open(raw);
            if rc != 0 {
                let msg = err_string(rc);
                rig_cleanup(raw);
                return Err(format!("hamlib rig_open: {msg}"));
            }
            Ok(Self { raw, model })
        }
    }

    pub fn describe(&self) -> String {
        unsafe {
            let caps = rig_get_caps(self.model);
            let version = if hamlib_version2.is_null() {
                "hamlib".to_string()
            } else {
                CStr::from_ptr(hamlib_version2)
                    .to_string_lossy()
                    .into_owned()
            };
            if caps.is_null() {
                return format!("model {} ({version})", self.model);
            }
            let mfg = cstr((*caps).mfg_name);
            let name = cstr((*caps).model_name);
            format!("{mfg} {name} ({version})")
        }
    }

    pub fn frequency_hz(&mut self) -> Result<f64, String> {
        unsafe {
            let mut freq = 0.0;
            let rc = rig_get_freq(self.raw, RIG_VFO_A, &mut freq);
            check(rc, "get frequency")?;
            Ok(freq)
        }
    }

    pub fn set_frequency_hz(&mut self, hz: f64) -> Result<(), String> {
        unsafe {
            let rc = rig_set_freq(self.raw, RIG_VFO_A, hz);
            check(rc, "set frequency")
        }
    }

    pub fn mode_name(&mut self) -> Result<String, String> {
        unsafe {
            let mut mode = 0_u64;
            let mut width = 0_i64;
            let rc = rig_get_mode(self.raw, RIG_VFO_A, &mut mode, &mut width);
            check(rc, "get mode")?;
            let name = rig_strrmode(mode);
            Ok(if name.is_null() {
                "UNKNOWN".into()
            } else {
                CStr::from_ptr(name).to_string_lossy().into_owned()
            })
        }
    }

    pub fn set_cw(&mut self, passband_hz: i32) -> Result<(), String> {
        unsafe {
            let rc = rig_set_mode(self.raw, RIG_VFO_A, RIG_MODE_CW, i64::from(passband_hz));
            check(rc, "set CW")
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        unsafe {
            if !self.raw.is_null() {
                rig_close(self.raw);
                rig_cleanup(self.raw);
                self.raw = std::ptr::null_mut();
            }
        }
    }
}

unsafe fn set_conf_if_present(rig: *mut OpaqueRig, name: &str, value: &str) -> Result<(), String> {
    let c_name = CString::new(name).map_err(|_| "bad conf name")?;
    let token = rig_token_lookup(rig, c_name.as_ptr());
    if token == 0 {
        return Ok(());
    }
    let c_value = CString::new(value).map_err(|_| "bad conf value")?;
    let rc = rig_set_conf(rig, token, c_value.as_ptr());
    check(rc, name)
}

unsafe fn set_conf(rig: *mut OpaqueRig, name: &str, value: &str) -> Result<(), String> {
    let c_name = CString::new(name).map_err(|_| "bad conf name")?;
    let c_value = CString::new(value).map_err(|_| "bad conf value")?;
    let token = rig_token_lookup(rig, c_name.as_ptr());
    if token == 0 {
        return Err(format!("hamlib has no '{name}' setting"));
    }
    let rc = rig_set_conf(rig, token, c_value.as_ptr());
    check(rc, name)
}

fn check(rc: c_int, what: &str) -> Result<(), String> {
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("hamlib {what}: {}", err_string(rc)))
    }
}

fn err_string(rc: c_int) -> String {
    unsafe {
        let ptr = rigerror(rc);
        if ptr.is_null() {
            format!("error {rc}")
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

fn cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
    }
}
