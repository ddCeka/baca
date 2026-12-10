use ratatui::style::Color;
use serde::{Deserialize, Serialize};

/// A 16-color Base16 palette using hex strings (e.g., "0B0F14" or "#0B0F14").
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Base16Palette {
    pub base00: String, // Main background
    pub base01: String, // Lighter background (status bars)
    pub base02: String, // Selection background
    pub base03: String, // Comments, muted text
    pub base04: String, // Dark foreground
    pub base05: String, // Default text
    pub base06: String, // Light foreground
    pub base07: String, // Brightest text
    pub base08: String, // Errors
    pub base09: String, // Constants / numbers
    pub base0a: String, // Search highlights
    pub base0b: String, // Strings / accents
    pub base0c: String, // Support / cyan
    pub base0d: String, // Links / titles
    pub base0e: String, // Keywords / italics
    pub base0f: String, // Deprecated / extra
}

/// Resolved Ratatui colors ready for fast rendering without per-frame hex parsing.
#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub bg: Color,           // base00
    pub status_bg: Color,    // base01
    pub selection_bg: Color, // base02
    pub muted: Color,        // base03
    pub fg_dark: Color,      // base04
    pub fg: Color,           // base05
    pub fg_light: Color,     // base06
    pub fg_bright: Color,    // base07
    pub error: Color,        // base08
    pub accent_warm: Color,  // base09
    pub search_bg: Color,    // base0a
    pub accent_green: Color, // base0b
    pub accent_cyan: Color,  // base0c
    pub title: Color,        // base0d
    pub italic_fg: Color,    // base0e
    pub extra: Color,        // base0f
}

impl Base16Palette {
    /// Custom deep oceanic dark Base16 scheme (default).
    pub fn default_dark() -> Self {
        Self {
            base00: "0B0F14".into(),
            base01: "111822".into(),
            base02: "193042".into(),
            base03: "59788E".into(),
            base04: "7FA6B7".into(),
            base05: "C7E1E0".into(),
            base06: "DDF2F1".into(),
            base07: "EDFDFB".into(),
            base08: "D24D44".into(),
            base09: "E47D43".into(),
            base0a: "EDB443".into(),
            base0b: "47A382".into(),
            base0c: "3EADB3".into(),
            base0d: "2B7FB3".into(),
            base0e: "998BA6".into(),
            base0f: "D27E99".into(),
        }
    }

    /// Warm daylight paper Base16 scheme for outdoor / bright-room reading.
    pub fn daylight_paper() -> Self {
        Self {
            base00: "F6F2EA".into(),
            base01: "EAE3D5".into(),
            base02: "D5CCB8".into(),
            base03: "7D7668".into(),
            base04: "5C564B".into(),
            base05: "2B2823".into(),
            base06: "1E1C18".into(),
            base07: "12110E".into(),
            base08: "B83A32".into(),
            base09: "C25E24".into(),
            base0a: "D4941C".into(),
            base0b: "2E7D5B".into(),
            base0c: "237A80".into(),
            base0d: "1D5F8A".into(),
            base0e: "6E5682".into(),
            base0f: "A34866".into(),
        }
    }

    /// True AMOLED black Base16 scheme for battery saving on OLED Android phones.
    pub fn amoled_night() -> Self {
        Self {
            base00: "000000".into(),
            base01: "0C1015".into(),
            base02: "162635".into(),
            base03: "526D82".into(),
            base04: "7899AB".into(),
            base05: "B8D0CF".into(),
            base06: "D4E8E7".into(),
            base07: "E8F7F6".into(),
            base08: "D24D44".into(),
            base09: "E47D43".into(),
            base0a: "EDB443".into(),
            base0b: "47A382".into(),
            base0c: "3EADB3".into(),
            base0d: "2B7FB3".into(),
            base0e: "998BA6".into(),
            base0f: "D27E99".into(),
        }
    }

    pub fn resolve(&self) -> ThemeColors {
        ThemeColors {
            bg: parse_hex(&self.base00, Color::Rgb(11, 15, 20)),
            status_bg: parse_hex(&self.base01, Color::Rgb(17, 24, 34)),
            selection_bg: parse_hex(&self.base02, Color::Rgb(25, 48, 66)),
            muted: parse_hex(&self.base03, Color::Rgb(89, 120, 142)),
            fg_dark: parse_hex(&self.base04, Color::Rgb(127, 166, 183)),
            fg: parse_hex(&self.base05, Color::Rgb(199, 225, 224)),
            fg_light: parse_hex(&self.base06, Color::Rgb(221, 242, 241)),
            fg_bright: parse_hex(&self.base07, Color::Rgb(237, 253, 251)),
            error: parse_hex(&self.base08, Color::Rgb(210, 77, 68)),
            accent_warm: parse_hex(&self.base09, Color::Rgb(228, 125, 67)),
            search_bg: parse_hex(&self.base0a, Color::Rgb(237, 180, 67)),
            accent_green: parse_hex(&self.base0b, Color::Rgb(71, 163, 130)),
            accent_cyan: parse_hex(&self.base0c, Color::Rgb(62, 173, 179)),
            title: parse_hex(&self.base0d, Color::Rgb(43, 127, 179)),
            italic_fg: parse_hex(&self.base0e, Color::Rgb(153, 139, 166)),
            extra: parse_hex(&self.base0f, Color::Rgb(210, 126, 153)),
        }
    }
}

fn parse_hex(hex: &str, fallback: Color) -> Color {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 {
        return fallback;
    }
    let Ok(r) = u8::from_str_radix(&clean[0..2], 16) else {
        return fallback;
    };
    let Ok(g) = u8::from_str_radix(&clean[2..4], 16) else {
        return fallback;
    };
    let Ok(b) = u8::from_str_radix(&clean[4..6], 16) else {
        return fallback;
    };
    Color::Rgb(r, g, b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreset {
    Dark,
    Light,
    Amoled,
    Custom,
}

impl Default for ThemePreset {
    fn default() -> Self {
        Self::Dark
    }
}

impl ThemePreset {
    pub fn next(self, has_custom: bool) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Amoled,
            Self::Amoled => {
                if has_custom {
                    Self::Custom
                } else {
                    Self::Dark
                }
            }
            Self::Custom => Self::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Amoled => "AMOLED",
            Self::Custom => "Custom",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hex_colors() {
        assert_eq!(parse_hex("0B0F14", Color::Reset), Color::Rgb(11, 15, 20));
        assert_eq!(
            parse_hex("#C7E1E0", Color::Reset),
            Color::Rgb(199, 225, 224)
        );
        assert_eq!(parse_hex("invalid", Color::Reset), Color::Reset);
    }

    #[test]
    fn test_theme_cycling() {
        assert_eq!(ThemePreset::Dark.next(false), ThemePreset::Light);
        assert_eq!(ThemePreset::Light.next(false), ThemePreset::Amoled);
        assert_eq!(ThemePreset::Amoled.next(false), ThemePreset::Dark);
        assert_eq!(ThemePreset::Amoled.next(true), ThemePreset::Custom);
        assert_eq!(ThemePreset::Custom.next(true), ThemePreset::Dark);
    }
}
