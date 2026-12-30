//! A small safe wrapper around libhamlib. The library is LGPL-2.1-or-later
//! and is linked dynamically; Fathom itself is GPL-2.0-or-later.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_long, c_void};

const RIG_VFO_A: u32 = 1;
const RIG_MODE_CW: u64 = 2;
/// `RIG_LEVEL_CWPITCH`, an int in hertz.
const RIG_LEVEL_CWPITCH: u64 = 1 << 11;

#[repr(C)]
struct OpaqueRig {
    _private: [u8; 0],
}

#[repr(C)]
struct RigCaps {
    rig_model: u32,
    model_name: *const c_char,
    mfg_name: *const c_char,
    version: *const c_char,
    copyright: *const c_char,
    status: c_int,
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
    /// `value` is Hamlib's `value_t` union; 32 bytes covers every member.
    fn rig_get_level(rig: *mut OpaqueRig, vfo: u32, level: u64, value: *mut [u64; 4]) -> c_int;
    fn rig_set_conf(rig: *mut OpaqueRig, token: c_long, val: *const c_char) -> c_int;
    fn rig_token_lookup(rig: *mut OpaqueRig, name: *const c_char) -> c_long;
    fn rig_get_caps(model: u32) -> *const RigCaps;
    fn rig_strrmode(mode: u64) -> *const c_char;
    fn rig_load_all_backends() -> c_int;
    fn rig_list_foreach(
        cfunc: extern "C" fn(*const RigCaps, *mut c_void) -> c_int,
        data: *mut c_void,
    ) -> c_int;
    fn rig_strstatus(status: c_int) -> *const c_char;
    static hamlib_version2: *const c_char;
}

/// Every radio model the linked Hamlib library knows, for when no rigctld
/// program is at hand to list them.
pub fn library_models() -> Vec<crate::rigctld::RigModel> {
    extern "C" fn collect(caps: *const RigCaps, data: *mut c_void) -> c_int {
        if caps.is_null() || data.is_null() {
            return 1;
        }
        let out = unsafe { &mut *data.cast::<Vec<crate::rigctld::RigModel>>() };
        let caps = unsafe { &*caps };
        out.push(crate::rigctld::RigModel {
            id: caps.rig_model,
            maker: cstr(caps.mfg_name),
            model: cstr(caps.model_name),
            version: cstr(caps.version),
            status: cstr(unsafe { rig_strstatus(caps.status) }),
        });
        // Non-zero: keep going.
        1
    }
    let mut out: Vec<crate::rigctld::RigModel> = Vec::new();
    unsafe {
        rig_set_debug(0);
        rig_load_all_backends();
        rig_list_foreach(collect, std::ptr::addr_of_mut!(out).cast::<c_void>());
    }
    out.sort_by_key(|row| row.id);
    out.dedup_by_key(|row| row.id);
    out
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
            // Hamlib's defaults can be several seconds, too long for a dead TCP port. But a
            // CI-V bus shared with another controller, or a paced reply, needs a retry and a
            // slow round trip, or every glitch becomes a disconnect.
            let _ = set_conf_if_present(raw, "timeout", "1000");
            let _ = set_conf_if_present(raw, "retry", "2");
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

    /// The radio's CW pitch in hertz, when its backend reads one.
    pub fn cw_pitch_hz(&mut self) -> Result<f64, String> {
        unsafe {
            let mut value = [0_u64; 4];
            let rc = rig_get_level(self.raw, RIG_VFO_A, RIG_LEVEL_CWPITCH, &mut value);
            check(rc, "get CW pitch")?;
            // `value_t.i` is the union's first member, at offset 0.
            let pitch = std::ptr::read(value.as_ptr().cast::<c_int>());
            Ok(f64::from(pitch))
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

/// Hamlib's own wording for its error codes. `rigerror()` is not used: from
/// 4.5 on it returns the whole debug buffer (frame.c traces, hex dumps) with
/// the message somewhere in it, first or last depending on the version.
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
    MESSAGES
        .get(code)
        .map_or_else(|| format!("error {rc}"), |text| (*text).to_string())
}

fn cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
    }
}

#[cfg(test)]
mod tests {
    use super::err_string;

    #[test]
    fn errors_are_short_hamlib_messages_not_the_debug_dump() {
        assert_eq!(err_string(-6), "IO error");
        assert_eq!(err_string(-8), "Protocol error");
        assert_eq!(err_string(-5), "Communication timed out");
        assert_eq!(err_string(-99), "error -99");
    }
}
