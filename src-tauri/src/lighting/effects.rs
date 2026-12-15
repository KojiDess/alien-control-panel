//! Lighting effects rendered by the app: each frame turns an animated setting into plain
//! colors for one moment, which the engine sends like any static lighting.

use super::parse_hex;
use crate::settings::{EffectKind, LightingSetting};
use std::f64::consts::TAU;

type Rgb = (u8, u8, u8);

pub fn animated(s: &LightingSetting) -> bool {
    s.effect.kind != EffectKind::Static
}

fn hex((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn scale((r, g, b): Rgb, f: f64) -> Rgb {
    let c = |v: u8| (v as f64 * f).round().clamp(0.0, 255.0) as u8;
    (c(r), c(g), c(b))
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let c = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round().clamp(0.0, 255.0) as u8;
    (c(a.0, b.0), c(a.1, b.1), c(a.2, b.2))
}

/// Fully saturated color for hue 0..1.
fn hue(h: f64) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    ((r * 255.0_f64).round() as u8, (g * 255.0_f64).round() as u8, (b * 255.0_f64).round() as u8)
}

/// The setting as plain colors at time `t_ms`. `order` lists every light key, keyboard
/// zones first from left to right, so the wave travels across the keyboard. Lights not in
/// `order` (the power button) keep their own color.
pub fn frame(s: &LightingSetting, order: &[String], t_ms: u64) -> LightingSetting {
    if !animated(s) {
        return s.clone();
    }
    let period = s.effect.speed.period_ms();
    let p = (t_ms % period) as f64 / period as f64;
    let mut out = s.clone();
    let n = order.len().max(1) as f64;
    for (i, key) in order.iter().enumerate() {
        let own = s.colors.get(key).and_then(|h| parse_hex(h));
        let c = match s.effect.kind {
            EffectKind::Static => own,
            EffectKind::Breathing => own.map(|c| scale(c, 0.1 + 0.9 * (1.0 + (TAU * p).cos()) / 2.0)),
            EffectKind::Morph => {
                let to = s.effect.color2.as_deref().and_then(parse_hex).unwrap_or((255, 255, 255));
                own.map(|c| mix(c, to, (1.0 - (TAU * p).cos()) / 2.0))
            }
            EffectKind::Cycle => Some(hue(p)),
            EffectKind::Wave => Some(hue(p - i as f64 / n)),
        };
        match c {
            Some(c) => out.colors.insert(key.clone(), hex(c)),
            None => out.colors.remove(key),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Effect, EffectKind, LightingSetting, Speed};
    use std::collections::BTreeMap;

    fn setting(kind: EffectKind, colors: &[(&str, &str)], color2: Option<&str>) -> LightingSetting {
        LightingSetting {
            brightness: 100,
            colors: colors.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>(),
            effect: Effect { kind, speed: Speed::Medium, color2: color2.map(str::to_string) },
        }
    }
    fn order(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|k| k.to_string()).collect()
    }
    const HALF: u64 = 1500; // half a Medium period

    #[test]
    fn static_is_unchanged() {
        let s = setting(EffectKind::Static, &[("a", "#ff0000")], None);
        assert_eq!(frame(&s, &order(&["a", "b"]), 1234), s);
        assert!(!animated(&s));
    }

    #[test]
    fn breathing_dims_to_ten_percent_and_back() {
        let s = setting(EffectKind::Breathing, &[("a", "#ff0000")], None);
        assert!(animated(&s));
        assert_eq!(frame(&s, &order(&["a"]), 0).colors["a"], "#ff0000");
        assert_eq!(frame(&s, &order(&["a"]), HALF).colors["a"], "#1a0000");
        assert_eq!(frame(&s, &order(&["a"]), 2 * HALF).colors["a"], "#ff0000");
    }

    #[test]
    fn cycle_moves_hue_over_time() {
        let s = setting(EffectKind::Cycle, &[("a", "#123456")], None);
        assert_eq!(frame(&s, &order(&["a"]), 0).colors["a"], "#ff0000");
        assert_eq!(frame(&s, &order(&["a"]), HALF).colors["a"], "#00ffff");
    }

    #[test]
    fn morph_blends_to_second_color() {
        let s = setting(EffectKind::Morph, &[("a", "#ff0000")], Some("#0000ff"));
        assert_eq!(frame(&s, &order(&["a"]), 0).colors["a"], "#ff0000");
        assert_eq!(frame(&s, &order(&["a"]), HALF).colors["a"], "#0000ff");
    }

    #[test]
    fn morph_without_second_color_uses_white() {
        let s = setting(EffectKind::Morph, &[("a", "#ff0000")], None);
        assert_eq!(frame(&s, &order(&["a"]), HALF).colors["a"], "#ffffff");
    }

    #[test]
    fn wave_gives_lights_different_hues() {
        let s = setting(EffectKind::Wave, &[], None);
        let f = frame(&s, &order(&["a", "b"]), 0);
        assert_eq!(f.colors["a"], "#ff0000");
        assert_eq!(f.colors["b"], "#00ffff");
    }

    #[test]
    fn unset_lights_stay_off_except_hue_effects() {
        let o = order(&["a", "b"]);
        for k in [EffectKind::Breathing, EffectKind::Morph] {
            assert!(!frame(&setting(k, &[("a", "#ff0000")], None), &o, 100).colors.contains_key("b"), "{k:?}");
        }
        for k in [EffectKind::Cycle, EffectKind::Wave] {
            assert!(frame(&setting(k, &[("a", "#ff0000")], None), &o, 100).colors.contains_key("b"), "{k:?}");
        }
    }

    #[test]
    fn lights_outside_the_order_keep_their_color() {
        for k in [EffectKind::Breathing, EffectKind::Cycle, EffectKind::Morph, EffectKind::Wave] {
            let s = setting(k, &[("a", "#ff0000"), ("power", "#00ff00")], None);
            for t in [0, 400, HALF, 2000] {
                assert_eq!(frame(&s, &order(&["a"]), t).colors["power"], "#00ff00", "{k:?} at {t}");
            }
        }
    }

    #[test]
    fn frame_keeps_brightness() {
        let mut s = setting(EffectKind::Breathing, &[("a", "#ff0000")], None);
        s.brightness = 40;
        assert_eq!(frame(&s, &order(&["a"]), 700).brightness, 40);
    }

    #[test]
    fn old_lighting_loads_static() {
        let s: LightingSetting = serde_json::from_str(r##"{"brightness":50,"colors":{"a":"#ffffff"}}"##).unwrap();
        assert_eq!(s.effect.kind, EffectKind::Static);
        assert_eq!(s.effect.speed, Speed::Medium);
    }
}
