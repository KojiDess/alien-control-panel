//! Minimal Windows HID access (setupapi + hid.dll) — enumerate devices, read their report
//! sizes, and send output/feature reports.

use anyhow::{bail, Result};
use std::ffi::c_void;

type Handle = *mut c_void;
const INVALID: Handle = -1isize as Handle;

#[repr(C)]
struct Guid([u8; 16]);

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    class: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
#[derive(Default)]
struct HiddAttributes {
    size: u32,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
#[derive(Default)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_len: u16,
    output_len: u16,
    feature_len: u16,
    reserved: [u16; 17],
    rest: [u16; 10],
}

#[link(name = "hid")]
extern "system" {
    fn HidD_GetHidGuid(g: *mut Guid);
    fn HidD_GetAttributes(h: Handle, a: *mut HiddAttributes) -> u8;
    fn HidD_GetPreparsedData(h: Handle, p: *mut *mut c_void) -> u8;
    fn HidD_FreePreparsedData(p: *mut c_void) -> u8;
    fn HidP_GetCaps(p: *mut c_void, c: *mut HidpCaps) -> i32;
    fn HidD_SetOutputReport(h: Handle, buf: *const u8, len: u32) -> u8;
    fn HidD_SetFeature(h: Handle, buf: *const u8, len: u32) -> u8;
    fn HidD_GetInputReport(h: Handle, buf: *mut u8, len: u32) -> u8;
}
#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(g: *const Guid, e: *const u16, w: *mut c_void, flags: u32) -> Handle;
    fn SetupDiEnumDeviceInterfaces(s: Handle, d: *mut c_void, g: *const Guid, i: u32, out: *mut SpDeviceInterfaceData) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(s: Handle, d: *mut SpDeviceInterfaceData, out: *mut u8, size: u32, need: *mut u32, info: *mut c_void) -> i32;
    fn SetupDiDestroyDeviceInfoList(s: Handle) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *mut c_void, disp: u32, flags: u32, tmpl: Handle) -> Handle;
    fn WriteFile(h: Handle, buf: *const u8, len: u32, written: *mut u32, ov: *mut c_void) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const SHARE_RW: u32 = 3;
const OPEN_EXISTING: u32 = 3;

#[derive(Debug, Clone)]
#[allow(dead_code)] // usage_page/input_len kept for diagnostics
pub struct HidInfo {
    pub path: Vec<u16>,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub input_len: u16,
    pub output_len: u16,
    pub feature_len: u16,
}

/// HID interfaces whose vendor id is in `vids`.
pub fn enumerate(vids: &[u16]) -> Vec<HidInfo> {
    let mut out = Vec::new();
    unsafe {
        let mut g = Guid([0; 16]);
        HidD_GetHidGuid(&mut g);
        let set = SetupDiGetClassDevsW(&g, std::ptr::null(), std::ptr::null_mut(), 0x12); // PRESENT|INTERFACE
        if set == INVALID {
            return out;
        }
        for i in 0.. {
            let mut d = SpDeviceInterfaceData { cb_size: std::mem::size_of::<SpDeviceInterfaceData>() as u32, class: Guid([0; 16]), flags: 0, reserved: 0 };
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null_mut(), &g, i, &mut d) == 0 {
                break;
            }
            let mut need = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &mut d, std::ptr::null_mut(), 0, &mut need, std::ptr::null_mut());
            if need < 8 {
                continue;
            }
            let mut buf = vec![0u8; need as usize];
            buf[..4].copy_from_slice(&8u32.to_le_bytes()); // cbSize of SP_DEVICE_INTERFACE_DETAIL_DATA_W on x64
            if SetupDiGetDeviceInterfaceDetailW(set, &mut d, buf.as_mut_ptr(), need, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                continue;
            }
            let wide: Vec<u16> = buf[4..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
            let mut path = wide[..end].to_vec();
            path.push(0);
            if let Some(info) = query(&path) {
                if vids.contains(&info.vid) {
                    out.push(info);
                }
            }
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

fn query(path: &[u16]) -> Option<HidInfo> {
    unsafe {
        // access 0 = query only; works even for interfaces we may not open for writing
        let h = CreateFileW(path.as_ptr(), 0, SHARE_RW, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if h == INVALID {
            return None;
        }
        let mut a = HiddAttributes { size: std::mem::size_of::<HiddAttributes>() as u32, ..Default::default() };
        let mut caps = HidpCaps::default();
        let mut ok = HidD_GetAttributes(h, &mut a) != 0;
        let mut pp: *mut c_void = std::ptr::null_mut();
        if ok && HidD_GetPreparsedData(h, &mut pp) != 0 {
            ok = HidP_GetCaps(pp, &mut caps) == 0x0011_0000; // HIDP_STATUS_SUCCESS
            HidD_FreePreparsedData(pp);
        } else {
            ok = false;
        }
        CloseHandle(h);
        ok.then(|| HidInfo {
            path: path.to_vec(),
            vid: a.vendor,
            pid: a.product,
            usage_page: caps.usage_page,
            usage: caps.usage,
            input_len: caps.input_len,
            output_len: caps.output_len,
            feature_len: caps.feature_len,
        })
    }
}

pub struct HidDevice {
    h: Handle,
}

unsafe impl Send for HidDevice {}

impl HidDevice {
    pub fn open(info: &HidInfo) -> Result<Self> {
        let h = unsafe {
            CreateFileW(info.path.as_ptr(), GENERIC_READ | GENERIC_WRITE, SHARE_RW, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut())
        };
        if h == INVALID {
            bail!("cannot open lighting device {:04x}:{:04x}", info.vid, info.pid);
        }
        Ok(Self { h })
    }

    /// A device on which every call fails.
    #[cfg(test)]
    pub fn broken() -> Self {
        Self { h: std::ptr::null_mut() }
    }

    pub fn set_output_report(&self, buf: &[u8]) -> Result<()> {
        if unsafe { HidD_SetOutputReport(self.h, buf.as_ptr(), buf.len() as u32) } == 0 {
            bail!("output report rejected");
        }
        Ok(())
    }

    pub fn set_feature(&self, buf: &[u8]) -> Result<()> {
        if unsafe { HidD_SetFeature(self.h, buf.as_ptr(), buf.len() as u32) } == 0 {
            bail!("feature report rejected");
        }
        Ok(())
    }

    pub fn write(&self, buf: &[u8]) -> Result<()> {
        let mut n = 0u32;
        if unsafe { WriteFile(self.h, buf.as_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) } == 0 {
            bail!("write rejected");
        }
        Ok(())
    }

    pub fn get_input_report(&self, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        (unsafe { HidD_GetInputReport(self.h, buf.as_mut_ptr(), len as u32) } != 0).then_some(buf)
    }
}

impl Drop for HidDevice {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.h);
        }
    }
}
