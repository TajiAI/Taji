use core::fmt;

/// A colour, red-green-blue-alpha. Build one with [`Color::rgb`],
/// [`Color::hex`] or a constant such as [`Color::GREEN`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(u32);

impl Color {
    pub const GREEN: Color = Color::hex(0x089981);
    pub const RED: Color = Color::hex(0xf23645);
    pub const BLUE: Color = Color::hex(0x2962ff);
    pub const ORANGE: Color = Color::hex(0xff9800);
    pub const YELLOW: Color = Color::hex(0xffeb3b);
    pub const PURPLE: Color = Color::hex(0x9c27b0);
    pub const TEAL: Color = Color::hex(0x00897b);
    pub const GRAY: Color = Color::hex(0x787b86);
    pub const WHITE: Color = Color::hex(0xffffff);
    pub const BLACK: Color = Color::hex(0x000000);

    /// Opaque, from 0–255 channels.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::rgba(r, g, b, 255)
    }

    /// From 0–255 channels; `a` 255 is opaque, 0 clear.
    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color(((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | a as u32)
    }

    /// Opaque, from `0xRRGGBB`, e.g. `Color::hex(0x26a69a)`.
    #[must_use]
    pub const fn hex(rgb: u32) -> Color {
        Color(((rgb & 0x00ff_ffff) << 8) | 0xff)
    }

    /// The same colour at transparency `transp`, 0 opaque to 100 clear
    /// (Pine's `color.new`). Panics outside 0 to 100.
    #[must_use]
    #[track_caller]
    pub fn with_transp(self, transp: f64) -> Color {
        if !(0.0..=100.0).contains(&transp) {
            panic!("color: transp {transp} outside 0..100");
        }
        let a = if transp == 0.0 {
            255
        } else {
            libm::round(((100.0 - transp) * 255.0) / 100.0) as u8
        };
        Color((self.0 & 0xffff_ff00) | u32::from(a))
    }

    /// Pine's `color.from_gradient`: where `value` sits from `bottom` to `top`,
    /// clamped, interpolates the alpha and the alpha-premultiplied channels,
    /// each floored; at or beyond an end, that end's colour. `None` as a colour
    /// is clear black. An na `value` or bound, or a clear result, is `None`.
    /// A flat range is clear black for every `value`.
    #[must_use]
    pub fn gradient(
        value: f64,
        bottom: f64,
        top: f64,
        bottom_color: Option<Color>,
        top_color: Option<Color>,
    ) -> Option<Color> {
        if bottom == top && !value.is_nan() {
            return Some(Color(0));
        }
        let lo = bottom_color.unwrap_or(Color(0));
        let hi = top_color.unwrap_or(Color(0));
        let f = (value - bottom) / (top - bottom);
        if f.is_nan() {
            return None;
        }
        if f <= 0.0 {
            return bottom_color;
        }
        if f >= 1.0 {
            return top_color;
        }
        let la = f64::from(lo.chan(3));
        let a = la + (f64::from(hi.chan(3)) - la) * f;
        if a == 0.0 {
            return None;
        }
        let ch = |k: u32| {
            let pl = (f64::from(lo.chan(k)) * la) / 255.0;
            let ph = (f64::from(hi.chan(k)) * f64::from(hi.chan(3))) / 255.0;
            libm::floor((pl + (ph - pl) * f) / (a / 255.0)) as u8
        };
        let alpha = libm::floor(a) as u8;
        Some(Color::rgba(ch(0), ch(1), ch(2), alpha))
    }

    /// Red, 0–255.
    #[must_use]
    pub const fn r(self) -> u8 {
        self.chan(0)
    }

    /// Green, 0–255.
    #[must_use]
    pub const fn g(self) -> u8 {
        self.chan(1)
    }

    /// Blue, 0–255.
    #[must_use]
    pub const fn b(self) -> u8 {
        self.chan(2)
    }

    /// The transparency, 0 opaque to 100 clear, to the nearest whole number,
    /// so [`with_transp`](Color::with_transp)`(50.0)` reads back 50.
    #[must_use]
    pub fn t(self) -> f64 {
        libm::round(((255.0 - f64::from(self.chan(3))) * 100.0) / 255.0)
    }

    /// Channel `k`: 0 red, 1 green, 2 blue, 3 alpha.
    const fn chan(self, k: u32) -> u8 {
        (self.0 >> (24 - k * 8)) as u8
    }

    /// As served in a colour column: `0xRRGGBBAA`.
    pub(crate) fn served(self) -> f64 {
        f64::from(self.0)
    }

    /// `#rrggbb` or `#rrggbbaa`, hex in any case.
    pub(crate) fn parse(s: &str) -> Option<Color> {
        let h = s.strip_prefix('#')?;
        if !matches!(h.len(), 6 | 8) || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(h, 16).ok()?;
        Some(if h.len() == 6 {
            Color::hex(v)
        } else {
            Color(v)
        })
    }
}

/// `#rrggbb` when opaque, else `#rrggbbaa`, as the manifest writes it.
impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.chan(3) == 255 {
            write!(f, "#{:06x}", self.0 >> 8)
        } else {
            write!(f, "#{:08x}", self.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn s(c: Option<Color>) -> alloc::string::String {
        c.map_or_else(|| "na".into(), |c| c.to_string())
    }

    // A fractional channel and an out-of-range `rgb` are type errors.
    #[test]
    fn the_colour_functions_follow_their_rules() {
        assert_eq!(Color::rgb(255, 128, 0).to_string(), "#ff8000");
        assert_eq!(
            Color::rgb(0, 0, 0).with_transp(100.0).to_string(),
            "#00000000"
        );
        assert_eq!(
            Color::rgba(0xaa, 0xbb, 0xcc, 0xdd)
                .with_transp(0.0)
                .to_string(),
            "#aabbcc"
        );
        assert_eq!(s(Color::gradient(1.0, 1.0, 1.0, None, None)), "#00000000");
        let (red, blue) = (Color::parse("#FF0000"), Color::parse("#0000ff"));
        assert_eq!(s(Color::gradient(5.0, 0.0, 1.0, red, blue)), "#0000ff");
        assert_eq!(s(Color::gradient(-5.0, 0.0, 1.0, red, blue)), "#ff0000");
        assert_eq!(
            s(Color::gradient(
                0.5,
                0.0,
                1.0,
                None,
                Color::parse("#00ff00")
            )),
            "#00ff007f"
        );
        let t =
            Color::BLACK.with_transp(50.0).t() * 1000.0 + Color(0).t() + Color::hex(0x123456).t();
        assert_eq!(t, 50100.0);
        assert_eq!(Color::gradient(f64::NAN, 0.0, 1.0, red, blue), None);
        assert_eq!(Color::gradient(0.5, 0.0, 1.0, None, None), None);
        let c = Color::parse("#1A2b3C").map(|c| c.with_transp(50.0));
        assert_eq!(c.map(|c| (c.r(), c.g(), c.b())), Some((26, 43, 60)));
    }

    #[test]
    fn a_transparency_outside_0_to_100_panics() {
        for t in [-1.0, 100.5, f64::NAN] {
            let caught = std::panic::catch_unwind(|| Color::RED.with_transp(t));
            assert!(caught.is_err(), "{t}");
        }
    }

    #[test]
    fn parses_six_or_eight_hex_digits() {
        assert_eq!(Color::parse("#26a69a"), Some(Color::hex(0x26a69a)));
        assert_eq!(
            Color::parse("#26A69A1a"),
            Some(Color::rgba(0x26, 0xa6, 0x9a, 0x1a))
        );
        for bad in [
            "26a69a",
            "#26a69",
            "#26a69g",
            "#\u{10}\u{10}\u{10}\u{10}\u{10}\u{10}",
        ] {
            assert_eq!(Color::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn serves_rgba_as_its_number() {
        assert_eq!(Color::hex(0x2962ff).served(), f64::from(0x2962_ffffu32));
    }
}
