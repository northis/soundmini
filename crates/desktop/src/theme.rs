//! Palettes from `static/style.css` (light and dark), plus the resolved theme.

use crate::paint::Color;
use crate::widgets::icon;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color,
    pub panel: Color,
    pub panel2: Color,
    pub text: Color,
    pub muted: Color,
    pub border: Color,
    pub border_soft: Color,
    pub accent: Color,
    pub accent_soft: Color,
    /// Text and icons on the accent colour.
    pub on_accent: Color,
    pub track: Color,
    pub danger: Color,
}

pub fn light() -> Palette {
    Palette {
        bg: Color::hex(0xf4f4f5),
        panel: Color::hex(0xffffff),
        panel2: Color::hex(0xfafafa),
        text: Color::hex(0x18181b),
        muted: Color::hex(0x71717a),
        border: Color::hex(0xd4d4d8),
        border_soft: Color::hex(0xe4e4e7),
        accent: Color::hex(0x7c3aed),
        accent_soft: Color::hex(0x7c3aed).alpha(0.10),
        on_accent: Color::hex(0xffffff),
        track: Color::hex(0xe4e4e7),
        danger: Color::hex(0xb91c1c),
    }
}

pub fn dark() -> Palette {
    Palette {
        bg: Color::hex(0x18181b),
        panel: Color::hex(0x202024),
        panel2: Color::hex(0x1c1c20),
        text: Color::hex(0xe7e7ea),
        muted: Color::hex(0x9a9aa3),
        border: Color::hex(0x303036),
        border_soft: Color::hex(0x27272c),
        accent: Color::hex(0xa78bfa),
        accent_soft: Color::hex(0xa78bfa).alpha(0.12),
        on_accent: Color::hex(0x18181b),
        track: Color::hex(0x303036),
        danger: Color::hex(0xf87171),
    }
}

/// Whether Windows is in dark mode right now.
pub fn system_is_dark() -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let sub: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let name: Vec<u16> = "AppsUseLightTheme"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut value: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                PCWSTR(name.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut _),
                Some(&mut size),
            )
        };
        if status.0 == 0 {
            return value == 0;
        }
        false
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn is_dark(preference: &str) -> bool {
    match preference {
        "dark" => true,
        "light" => false,
        _ => system_is_dark(),
    }
}

/// A palette colour as a Win32 COLORREF (0x00BBGGRR).
pub fn colorref(color: Color) -> u32 {
    let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    to(color.0) | (to(color.1) << 8) | (to(color.2) << 16)
}

/// Title bar colours for the preference: app background + text colour.
pub fn titlebar_colors(preference: &str) -> (bool, u32, u32) {
    let is_dark = is_dark(preference);
    let palette = if is_dark { dark() } else { light() };
    (is_dark, colorref(palette.bg), colorref(palette.text))
}

/// Next value for the corner sun/moon button: light <-> dark.
pub fn cycle(preference: &str) -> &'static str {
    if is_dark(preference) {
        "light"
    } else {
        "dark"
    }
}

/// Icon of the sun/moon button: the theme that a click brings.
pub fn cycle_icon(preference: &str) -> &'static str {
    if is_dark(preference) {
        icon::SUN
    } else {
        icon::MOON
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio.
    fn contrast(a: Color, b: Color) -> f32 {
        let luminance = |c: Color| {
            let linear = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.0) + 0.7152 * linear(c.1) + 0.0722 * linear(c.2)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn the_accent_is_readable_in_both_themes() {
        for p in [light(), dark()] {
            for back in [p.bg, p.panel, p.panel2, p.on_accent] {
                assert!(contrast(p.accent, back) >= 4.5);
            }
        }
    }

    #[test]
    fn colorref_keeps_exact_channels_in_bgr_order() {
        assert_eq!(colorref(Color::hex(0x18181b)), 0x1b1818);
        assert_eq!(colorref(Color::hex(0xf4f4f5)), 0xf5f4f4);
    }
}
