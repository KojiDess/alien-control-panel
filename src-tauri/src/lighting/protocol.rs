//! AlienFX HID report formats. Byte layouts follow T-Troll/alienfx-tools (MIT): offsets are
//! absolute positions in the report buffer, whose byte 0 is the report ID.
//!
//! * v4 — 34-byte output reports on 0x187C (m15/m17 R1–R6, x-series, Aurora R-series).
//! * v5 — 0xCC feature reports on 0x0D62 Darfon RGB keyboards (m15/m17 R3–R5, Area-51m R2…).
//! * v6 — 65-byte output reports on 0x187C, written with WriteFile (padding 0xFF).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Api {
    V4,
    V5,
    V6,
}

impl Api {
    pub fn detect(vid: u16, usage: u16, output_len: u16, feature_len: u16) -> Option<Self> {
        match vid {
            0x187C => match output_len {
                34 => Some(Api::V4),
                65 => Some(Api::V6),
                _ => None, // 9/12-byte v2/v3 devices (older models) are not supported yet
            },
            0x0D62 if usage == 0xCC && output_len == 0 && feature_len >= 64 => Some(Api::V5),
            _ => None,
        }
    }
}

pub type Rgb = (u8, u8, u8);

fn buf(len: usize, fill: u8, report_id: u8, cmd: &[u8]) -> Vec<u8> {
    let mut b = vec![fill; len];
    b[0] = report_id;
    b[1..1 + cmd.len()].copy_from_slice(cmd);
    b
}

pub mod v4 {
    use super::*;
    pub const LEN: usize = 34;
    pub const BUSY: u8 = 34;

    fn control(kind: u8) -> Vec<u8> {
        buf(LEN, 0, 0, &[0x03, 0x21, 0x00, kind, 0xFF, 0xFF])
    }
    /// Clear the pending program, then start a new one.
    pub fn reset() -> [Vec<u8>; 2] {
        [control(4), control(1)]
    }
    /// Finish and play.
    pub fn apply() -> Vec<u8> {
        control(3)
    }
    /// One color for up to 26 lights per report.
    pub fn set_color(ids: &[u8], (r, g, b): Rgb) -> Vec<Vec<u8>> {
        ids.chunks(26)
            .map(|chunk| {
                let mut p = buf(LEN, 0, 0, &[0x03, 0x27, r, g, b, 0x00, chunk.len() as u8]);
                p[8..8 + chunk.len()].copy_from_slice(chunk);
                p
            })
            .collect()
    }
    /// 0-100 %, up to 28 lights per report.
    pub fn brightness(ids: &[u8], pct: u8) -> Vec<Vec<u8>> {
        let dim = 100 - pct.min(100);
        ids.chunks(28)
            .map(|chunk| {
                let mut p = buf(LEN, 0, 0, &[0x03, 0x26, dim, 0x00, chunk.len() as u8]);
                p[6..6 + chunk.len()].copy_from_slice(chunk);
                p
            })
            .collect()
    }
}

pub mod v5 {
    use super::*;
    pub const ID: u8 = 0xCC;

    pub fn reset(len: usize) -> Vec<u8> {
        buf(len, 0, ID, &[0x94])
    }
    /// Color blocks of 4 bytes at offsets 4, 8, … : [light+1, r, g, b].
    pub fn set_colors(len: usize, lights: &[(u8, Rgb)]) -> Vec<Vec<u8>> {
        let per = (len - 4) / 4;
        let mut out: Vec<Vec<u8>> = lights
            .chunks(per.max(1))
            .map(|chunk| {
                let mut p = buf(len, 0, ID, &[0x8C, 0x02]);
                for (k, (id, (r, g, b))) in chunk.iter().enumerate() {
                    let at = 4 + k * 4;
                    p[at..at + 4].copy_from_slice(&[id + 1, *r, *g, *b]);
                }
                p
            })
            .collect();
        out.push(buf(len, 0, ID, &[0x8C, 0x13])); // loop
        out
    }
    pub fn apply(len: usize) -> Vec<u8> {
        buf(len, 0, ID, &[0x8B, 0x01, 0xFF])
    }
    pub fn brightness(len: usize, pct: u8) -> Vec<u8> {
        let mut p = buf(len, 0, ID, &[0x83, 0x38, 0x9C]);
        p[4] = (pct.min(100) as u32 * 255 / 100) as u8;
        p
    }
}

pub mod v6 {
    use super::*;
    pub const LEN: usize = 65;

    pub fn init() -> Vec<u8> {
        buf(LEN, 0xFF, 0, &[0x95, 0, 0, 0])
    }
    /// One color for every light in the 8-bit mask; brightness 0-100 rides along.
    pub fn set_color(mask: u8, (r, g, b): Rgb, pct: u8) -> Vec<u8> {
        let bright = pct.min(100);
        let mut p = buf(LEN, 0xFF, 0, &[0x92, 0x37]);
        p[3..15].copy_from_slice(&[0x0A, 0xFF, 0xFF, 0x87, 0xFF, 0x04, mask, r, g, b, bright, r ^ g ^ b ^ mask ^ 8]);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_api_versions() {
        assert_eq!(Api::detect(0x187C, 1, 34, 0), Some(Api::V4)); // measured on an m15 R6
        assert_eq!(Api::detect(0x187C, 1, 65, 0), Some(Api::V6));
        assert_eq!(Api::detect(0x0D62, 0xCC, 0, 65), Some(Api::V5));
        assert_eq!(Api::detect(0x0D62, 0xCC, 0, 8), None); // m15 R6 keyboard: no RGB here
        assert_eq!(Api::detect(0x187C, 1, 12, 0), None);
    }

    #[test]
    fn v4_layouts() {
        let [a, b] = v4::reset();
        assert_eq!(&a[..7], &[0, 0x03, 0x21, 0x00, 0x04, 0xFF, 0xFF]);
        assert_eq!(&b[..7], &[0, 0x03, 0x21, 0x00, 0x01, 0xFF, 0xFF]);
        let c = &v4::set_color(&[4, 5, 6, 7], (255, 16, 0))[0];
        assert_eq!(c.len(), 34);
        assert_eq!(&c[..12], &[0, 0x03, 0x27, 255, 16, 0, 0, 4, 4, 5, 6, 7]);
        assert_eq!(v4::set_color(&(0..30).collect::<Vec<_>>(), (1, 2, 3)).len(), 2);
        let br = &v4::brightness(&[0, 1], 70)[0];
        assert_eq!(&br[..8], &[0, 0x03, 0x26, 30, 0, 2, 0, 1]);
    }

    #[test]
    fn v5_layouts() {
        let pk = v5::set_colors(65, &[(0, (1, 2, 3)), (9, (4, 5, 6))]);
        assert_eq!(&pk[0][..12], &[0xCC, 0x8C, 0x02, 0, 1, 1, 2, 3, 10, 4, 5, 6]);
        assert_eq!(&pk.last().unwrap()[..3], &[0xCC, 0x8C, 0x13]);
        assert_eq!(&v5::apply(65)[..4], &[0xCC, 0x8B, 0x01, 0xFF]);
    }

    #[test]
    fn v6_checksum() {
        let p = v6::set_color(0b0001_0000, (0x10, 0x20, 0x30), 100);
        assert_eq!(p[0], 0);
        assert_eq!(&p[1..3], &[0x92, 0x37]);
        assert_eq!(p[9], 0x10);
        assert_eq!(p[14], 0x10 ^ 0x20 ^ 0x30 ^ 0x10 ^ 8);
        assert_eq!(p[15], 0xFF);
    }
}
