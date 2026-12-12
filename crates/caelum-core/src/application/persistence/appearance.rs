//! Appearance preferences: density, independent mode themes, fonts and JSON sharing.

use super::Preferences;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

pub const FAMILIES: [&str; 6] = [
    "caelum",
    "vercel",
    "linear",
    "catppuccin",
    "nord",
    "tokyo-night",
];
pub const ACCENTS: [&str; 7] = ["theme", "violet", "blue", "teal", "green", "amber", "rose"];
const APPEARANCE_VERSION: u64 = 1;
const MAX_FONT_LENGTH: usize = 120;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TranscriptDensity {
    Compact,
    #[default]
    Comfortable,
    Relaxed,
}

impl TranscriptDensity {
    pub const ALL: [Self; 3] = [Self::Compact, Self::Comfortable, Self::Relaxed];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
            Self::Relaxed => "relaxed",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Comfortable => "Comfortable",
            Self::Relaxed => "Relaxed",
        }
    }

    /// Saved data from before the rename spells the default `default`.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "compact" => Some(Self::Compact),
            "comfortable" | "default" => Some(Self::Comfortable),
            "relaxed" => Some(Self::Relaxed),
            _ => None,
        }
    }
}

impl Serialize for TranscriptDensity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TranscriptDensity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Ok(Self::parse(&value).unwrap_or_default())
    }
}

impl Preferences {
    pub fn theme_family_for(&self, dark: bool) -> &str {
        let override_family = if dark {
            self.mode_themes.dark_theme_family.as_deref()
        } else {
            self.mode_themes.light_theme_family.as_deref()
        };
        override_family.unwrap_or(&self.theme_family)
    }

    /// Only the selected mode gets an override; the other mode keeps its own choice
    /// (or the legacy `themeFamily` fallback).
    pub fn set_theme_family_for(&mut self, dark: bool, family: &str) {
        if dark {
            self.mode_themes.dark_theme_family = Some(family.into());
        } else {
            self.mode_themes.light_theme_family = Some(family.into());
        }
    }

    pub fn reset_appearance(&mut self) {
        self.theme = "system".into();
        self.theme_family = Self::DEFAULT_THEME_FAMILY.into();
        *self.mode_themes = Default::default();
        self.accent_color = "theme".into();
        self.density = TranscriptDensity::Comfortable;
        self.contrast = 0;
        self.translucent_sidebar = false;
        self.ui_font.clear();
        self.code_font.clear();
        self.home_background = "default".into();
        self.peaceful_mode = false;
        self.dim_inactive_split = true;
    }

    /// Only appearance keys, so providers, worktrees, notifications and saved
    /// sessions in the current workspace stay untouched.
    pub fn export_appearance_json(&self) -> String {
        serde_json::to_string_pretty(&serde_json::json!({
            "version": APPEARANCE_VERSION,
            "appearance": {
                "theme": self.theme,
                "themeFamily": self.theme_family,
                "lightThemeFamily": self.mode_themes.light_theme_family,
                "darkThemeFamily": self.mode_themes.dark_theme_family,
                "accentColor": self.accent_color,
                "density": self.density,
                "contrast": self.contrast,
                "translucentSidebar": self.translucent_sidebar,
                "uiFont": self.ui_font,
                "codeFont": self.code_font,
            }
        }))
        .unwrap_or_default()
    }

    pub fn apply_appearance_json(&mut self, text: &str) -> Result<(), String> {
        let value: Value = serde_json::from_str(text)
            .map_err(|error| format!("Invalid appearance JSON: {error}"))?;
        let root = value
            .as_object()
            .ok_or("Expected an appearance JSON object")?;
        if let Some(version) = root.get("version") {
            let version = version
                .as_u64()
                .ok_or("Appearance version must be a number")?;
            if version != APPEARANCE_VERSION {
                return Err("Unsupported appearance JSON version".into());
            }
        }
        let data = match root.get("appearance") {
            Some(appearance) => appearance
                .as_object()
                .ok_or("Appearance must be a JSON object")?,
            None => root,
        };
        let has_appearance = [
            "theme",
            "themeFamily",
            "lightThemeFamily",
            "darkThemeFamily",
            "accentColor",
            "density",
            "contrast",
            "translucentSidebar",
            "uiFont",
            "codeFont",
        ]
        .iter()
        .any(|key| data.contains_key(*key));
        if !has_appearance {
            return Err("Appearance JSON has no appearance settings".into());
        }
        let mut next = self.clone();
        if let Some(value) = data.get("theme") {
            next.theme = match string(value, "theme")? {
                "system" => "system",
                "light" => "light",
                "dark" => "dark",
                other => return Err(format!("Unknown theme mode: {other}")),
            }
            .into();
        }
        if let Some(value) = data.get("themeFamily") {
            next.theme_family = family(value, "themeFamily")?;
        }
        if let Some(value) = data.get("lightThemeFamily") {
            next.mode_themes.light_theme_family = optional_family(value, "lightThemeFamily")?;
        }
        if let Some(value) = data.get("darkThemeFamily") {
            next.mode_themes.dark_theme_family = optional_family(value, "darkThemeFamily")?;
        }
        if let Some(value) = data.get("accentColor") {
            let accent = string(value, "accentColor")?;
            if !ACCENTS.contains(&accent) {
                return Err(format!("Unknown accent colour: {accent}"));
            }
            next.accent_color = accent.into();
        }
        if let Some(value) = data.get("density") {
            let density = string(value, "density")?;
            next.density = TranscriptDensity::parse(density)
                .ok_or_else(|| format!("Unknown density: {density}"))?;
        }
        if let Some(value) = data.get("contrast") {
            let contrast = value.as_i64().ok_or("Contrast must be a whole number")?;
            if !(-2..=2).contains(&contrast) {
                return Err("Contrast must be between -2 and 2".into());
            }
            next.contrast = contrast as i8;
        }
        if let Some(value) = data.get("translucentSidebar") {
            next.translucent_sidebar = value
                .as_bool()
                .ok_or("translucentSidebar must be true or false")?;
        }
        if let Some(value) = data.get("uiFont") {
            next.ui_font = font_name(value, "uiFont")?;
        }
        if let Some(value) = data.get("codeFont") {
            next.code_font = font_name(value, "codeFont")?;
        }
        *self = next;
        Ok(())
    }
}

fn string<'a>(value: &'a Value, field: &str) -> Result<&'a str, String> {
    value
        .as_str()
        .ok_or_else(|| format!("{field} must be a string"))
}

fn family(value: &Value, field: &str) -> Result<String, String> {
    let family = string(value, field)?;
    if !FAMILIES.contains(&family) {
        return Err(format!("Unknown theme family: {family}"));
    }
    Ok(family.into())
}

fn optional_family(value: &Value, field: &str) -> Result<Option<String>, String> {
    if value.is_null() {
        Ok(None)
    } else {
        family(value, field).map(Some)
    }
}

fn font_name(value: &Value, field: &str) -> Result<String, String> {
    let value = string(value, field)?;
    if value.chars().any(char::is_control) {
        return Err(format!("{field} may not contain control characters"));
    }
    if value.chars().count() > MAX_FONT_LENGTH {
        return Err(format!("{field} is too long"));
    }
    Ok(value.trim().into())
}

#[cfg(test)]
mod tests;
