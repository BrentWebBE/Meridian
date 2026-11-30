//! What Terra's mood means for apps: dark or light, and the accent colour.

use std::collections::HashMap;

use meridian_common::{
    config::Config,
    theme::{Color, Mood, Themes},
};
use zbus::OwnedVariant as OwnedValue;

/// `color-scheme` values from the portal specification.
pub const NO_PREFERENCE: u32 = 0;
pub const DARK: u32 = 1;
pub const LIGHT: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Appearance {
    pub color_scheme: u32,
    pub accent: (f64, f64, f64),
}

impl Appearance {
    /// For the mood the compositor named, with the user's config and themes.
    pub fn from_state(theme_name: &str) -> Self {
        let config = Config::load().unwrap_or_default();
        let theme = Themes::load().get(Mood::from_name(theme_name));
        Self {
            color_scheme: scheme_for(&config.appearance.app_color_scheme, theme.surface),
            accent: (
                theme.accent.r as f64,
                theme.accent.g as f64,
                theme.accent.b as f64,
            ),
        }
    }

    pub fn values(&self) -> HashMap<String, OwnedValue> {
        let mut values = HashMap::new();
        values.insert(
            "color-scheme".to_string(),
            OwnedValue::from(self.color_scheme),
        );
        if let Ok(accent) = OwnedValue::try_from(zbus::Variant::from(self.accent)) {
            values.insert("accent-color".to_string(), accent);
        }
        values.insert("contrast".to_string(), OwnedValue::from(0u32));
        values
    }
}

/// Relative luminance (WCAG 2), 0 = black, 1 = white.
pub fn luminance(color: Color) -> f64 {
    let channel = |c: f32| {
        let c = c as f64;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

/// The config choice, or for "follow-mood": dark when the mood's surface
/// colour is dark. Deciding from the colour (not the mood's name) keeps a
/// custom themes.toml right too.
pub fn scheme_for(choice: &str, surface: Color) -> u32 {
    match choice {
        "light" => LIGHT,
        "dark" => DARK,
        "none" => NO_PREFERENCE,
        _ if luminance(surface) < 0.5 => DARK,
        _ => LIGHT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_moods_map_to_light_and_dark() {
        let themes = Themes::builtin();
        assert_eq!(
            scheme_for("follow-mood", themes.get(Mood::Morning).surface),
            LIGHT
        );
        assert_eq!(
            scheme_for("follow-mood", themes.get(Mood::Night).surface),
            DARK
        );
    }

    #[test]
    fn the_config_choice_wins() {
        let white = Color::from_hex(0xffffff);
        let black = Color::from_hex(0x000000);
        assert_eq!(scheme_for("dark", white), DARK);
        assert_eq!(scheme_for("light", black), LIGHT);
        assert_eq!(scheme_for("none", black), NO_PREFERENCE);
        assert_eq!(scheme_for("follow-mood", black), DARK);
    }

    #[test]
    fn luminance_ends() {
        assert!(luminance(Color::from_hex(0x000000)) < 0.001);
        assert!(luminance(Color::from_hex(0xffffff)) > 0.999);
    }
}
