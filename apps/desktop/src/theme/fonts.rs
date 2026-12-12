//! Font slots shared by the app spec and the live preference.

use caelum_core::application::Preferences;

#[cfg(target_os = "macos")]
pub const DEFAULT_SANS: &str = "Inter, System Font, '.SF NS', system-ui";
#[cfg(not(target_os = "macos"))]
pub const DEFAULT_SANS: &str = "Inter, system-ui";
// The single-cell OpenMono build uses this internal family name.
pub const DEFAULT_MONO: &str = "'OpenMono Nerd', ui-monospace";

pub fn families() -> (&'static str, &'static str) {
    (DEFAULT_SANS, DEFAULT_MONO)
}

/// A user family list with the built-in slot kept as its fallback. Missing or
/// malformed names still resolve through Rune's normal font fallback.
pub fn font_families(preferences: &Preferences) -> (String, String) {
    (
        family_list(&preferences.ui_font, DEFAULT_SANS),
        family_list(&preferences.code_font, DEFAULT_MONO),
    )
}

fn family_list(custom: &str, fallback: &str) -> String {
    let custom: String = custom
        .chars()
        .filter(|character| !character.is_control())
        .take(120)
        .collect();
    let custom = custom.trim();
    if custom.is_empty() {
        return fallback.into();
    }
    if custom
        .to_ascii_lowercase()
        .contains(&fallback.to_ascii_lowercase())
    {
        return custom.into();
    }
    format!("{custom}, {fallback}")
}
