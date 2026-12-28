//! Making the user's accent colour readable wherever it is used.

pub type Rgb = [u8; 3];

fn luminance(c: Rgb) -> f64 {
    let part = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2])
}

pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn toward(c: Rgb, goal: Rgb, share: f64) -> Rgb {
    std::array::from_fn(|i| (f64::from(c[i]) + (f64::from(goal[i]) - f64::from(c[i])) * share).round() as u8)
}

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

/// The accent for this mode and the text colour that goes on it. Windows'
/// shade 1 on dark and shade 4 on light, moved until text reaches 4.5:1.
pub fn accent(shades: Option<[Rgb; 8]>, dark: bool) -> (Rgb, Rgb) {
    let start = shades.map_or(if dark { [96, 205, 255] } else { [0, 95, 184] }, |s| s[if dark { 1 } else { 4 }]);
    let (base, goal) = if dark { ([0x20; 3], [255; 3]) } else { ([0xf3; 3], [0; 3]) };
    let accent = (0..=20).map(|step| toward(start, goal, f64::from(step) / 20.0)).find(|c| contrast(*c, base) >= 4.5).unwrap_or(goal);
    let on = if contrast(accent, [0; 3]) >= contrast(accent, [255; 3]) { [0; 3] } else { [255; 3] };
    (accent, on)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_accent_is_readable() {
        assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 0.01);
        for r in (0..=255).step_by(51) {
            for g in (0..=255).step_by(51) {
                for b in (0..=255).step_by(51) {
                    for dark in [true, false] {
                        let (accent, on) = accent(Some([[r as u8, g as u8, b as u8]; 8]), dark);
                        assert!(contrast(accent, if dark { [0x20; 3] } else { [0xf3; 3] }) >= 4.5);
                        assert!(contrast(accent, on) >= 4.5);
                    }
                }
            }
        }
        assert_eq!(hex(accent(None, true).0), "#60cdff");
    }
}
