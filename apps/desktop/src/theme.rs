use caelum_core::application::{Preferences, TranscriptDensity};
use rune::{Color, TextStyle, color::hex};
use rune_kit::{Kit, MarkdownStyle};

mod density;
mod fonts;

pub use density::{Density, density};
pub use fonts::{families, font_families};

pub fn kit(dark: bool) -> Kit {
    appearance(dark, "caelum", "theme")
}

pub(crate) fn merged_pull_request(k: &Kit) -> Color {
    hex(if k.dark { "#c9a4ff" } else { "#7b4bc4" }).unwrap()
}

/// The live appearance for the current mode: independent mode family, accent,
/// density type scale and contrast.
pub fn active(preferences: &Preferences, dark: bool) -> Kit {
    with_contrast(
        with_density(
            appearance(
                dark,
                preferences.theme_family_for(dark),
                &preferences.accent_color,
            ),
            preferences.density,
        ),
        preferences.contrast,
    )
}

pub const FAMILIES: [(&str, &str); 6] = [
    ("caelum", "Caelum"),
    ("vercel", "Vercel"),
    ("linear", "Linear"),
    ("catppuccin", "Catppuccin"),
    ("nord", "Nord"),
    ("tokyo-night", "Tokyo Night"),
];
pub const ACCENTS: [&str; 7] = ["theme", "violet", "blue", "teal", "green", "amber", "rose"];

pub fn appearance(dark: bool, family: &str, accent_name: &str) -> Kit {
    let mut k = Kit::neutral(dark);
    let color = |light, dark_value| hex(if dark { dark_value } else { light }).unwrap();

    let values = match (family, dark) {
        ("vercel", true) => [
            "#000000", "#000000", "#0a0a0a", "#141414", "#1f1f1f", "#1f1f1f", "#2e2e2e", "#404040",
            "#ededed", "#a1a1a1", "#787878", "#ededed", "#ededed", "#46c983", "#ff6369",
        ],
        ("vercel", false) => [
            "#ffffff", "#fafafa", "#f5f5f5", "#efefef", "#e6e6e6", "#ebebeb", "#dcdcdc", "#c4c4c4",
            "#171717", "#666666", "#8c8c8c", "#171717", "#171717", "#007a43", "#c92035",
        ],
        ("linear", true) => [
            "#0f1011", "#08090a", "#141517", "#1b1c1f", "#23252a", "#222326", "#2c2e33", "#3e4047",
            "#f7f8f8", "#8a8f98", "#62666d", "#7170ff", "#5e6ad2", "#4cb782", "#eb5757",
        ],
        ("linear", false) => [
            "#ffffff", "#f7f8f9", "#f4f5f8", "#ffffff", "#ebeef2", "#ebedf0", "#dfe1e6", "#c5c8d0",
            "#1d1f24", "#5f6672", "#8a909b", "#5e6ad2", "#5e6ad2", "#268757", "#c93737",
        ],
        ("catppuccin", true) => [
            "#1e1e2e", "#181825", "#262738", "#313244", "#45475a", "#313244", "#45475a", "#585b70",
            "#cdd6f4", "#a6adc8", "#7f849c", "#cba6f7", "#6c468f", "#a6e3a1", "#f38ba8",
        ],
        ("catppuccin", false) => [
            "#eff1f5", "#e6e9ef", "#f8f9fc", "#ffffff", "#dce0e8", "#dce0e8", "#bcc0cc", "#acb0be",
            "#4c4f69", "#6c6f85", "#8c8fa1", "#8839ef", "#8839ef", "#287e1b", "#b3214d",
        ],
        ("nord", true) => [
            "#2e3440", "#272c36", "#353c4a", "#3b4252", "#434c5e", "#3b4252", "#4c566a", "#5e6a82",
            "#eceff4", "#a7b0c0", "#818b9e", "#88c0d0", "#376778", "#a3be8c", "#e0949c",
        ],
        ("nord", false) => [
            "#eceff4", "#e5e9f0", "#f5f7fa", "#ffffff", "#d8dee9", "#d8dee9", "#bac4d4", "#a4b1c5",
            "#2e3440", "#5b667a", "#7b869a", "#3b7189", "#3b7189", "#466834", "#9e3b4e",
        ],
        ("tokyo-night", true) => [
            "#1a1b26", "#16161e", "#202334", "#24283b", "#292e42", "#292e42", "#3b4261", "#545c7e",
            "#c0caf5", "#9aa5ce", "#737aa2", "#7aa2f7", "#3d59a1", "#9ece6a", "#f7768e",
        ],
        ("tokyo-night", false) => [
            "#e1e2e7", "#d5d6db", "#e9eaef", "#f0f0f4", "#cbd0df", "#cfd3de", "#b4bdd2", "#9aa5c0",
            "#343b58", "#526078", "#748096", "#2e5f9d", "#34548a", "#385f0d", "#9f2240",
        ],
        (_, true) => [
            "#0c0c0d", "#111113", "#161618", "#1c1c1f", "#242428", "#1f1f23", "#2a2a30", "#3c3c44",
            "#f2f2f4", "#a1a3ad", "#8b8e99", "#f2f2f4", "#f2f2f4", "#46c983", "#ff6369",
        ],
        (_, false) => [
            "#ffffff", "#f5f5f6", "#f7f7f8", "#ffffff", "#ececef", "#ebebee", "#dcdce0", "#c4c4ca",
            "#16161a", "#555761", "#5f616c", "#16161a", "#16161a", "#007a43", "#c92035",
        ],
    };
    let [
        bg,
        sidebar,
        layer_01,
        layer_02,
        hover,
        border_weak,
        border,
        border_strong,
        text,
        muted,
        faint,
        mut accent,
        mut solid,
        success,
        danger,
    ] = values.map(|value| hex(value).unwrap());
    let custom_accent = match accent_name {
        "violet" => Some(("#6c56b0", "#a39af6", "#6659b0")),
        "blue" => Some(("#3568b0", "#82b4f4", "#3568b0")),
        "teal" => Some(("#216f68", "#72c7bf", "#23776f")),
        "green" => Some(("#406f36", "#91c788", "#487b3d")),
        "amber" => Some(("#875819", "#e4b56e", "#94621c")),
        "rose" => Some(("#a54163", "#e79ab0", "#ad476a")),
        _ => None,
    };
    if let Some((light, dark, fill)) = custom_accent {
        accent = color(light, dark);
        solid = hex(fill).unwrap();
    }
    let tint_alpha = if dark { 0.13 } else { 0.10 };
    k.c.page = bg;
    k.c.bg_base = bg;
    k.c.bg_deep = sidebar;
    k.c.layer_01 = layer_01;
    k.c.layer_02 = layer_02;
    k.c.layer_03 = hover;
    k.c.layer_04 = border;
    k.c.hover = k.alpha(text, 0.05);
    k.c.pressed = k.alpha(text, 0.10);
    k.c.bg_button_neutral = layer_02;
    k.c.bg_accent = solid;
    k.c.bg_icon_button_contrast = k.c.bg_accent;
    k.c.submit_highlight = Color::TRANSPARENT;
    let monochrome = matches!(family, "caelum" | "vercel") && custom_accent.is_none();
    k.c.submit_fg = if monochrome && dark { bg } else { Color::WHITE };
    k.c.submit_icon = k.c.submit_fg;
    if monochrome {
        k.c.bg_contrast = solid;
        k.c.text_contrast = k.c.submit_fg;
        k.c.knob_on = k.c.submit_fg;
    }
    k.c.text_base = text;
    k.c.text_strong = text;
    k.c.text_muted = muted;
    k.c.text_faint = faint;
    k.c.text_accent = accent;
    k.c.icon_base = text;
    k.c.icon_muted = muted;
    k.c.icon_faint = faint;
    k.c.icon_accent = accent;
    k.c.border_base = border;
    k.c.border_muted = border_weak;
    k.c.border_weak = border_weak;
    k.c.border_strong = border_strong;
    k.c.border_focus = accent;
    k.c.border_active = accent;
    k.c.surface_base = bg;
    k.c.surface_weak = sidebar;
    k.c.surface_raised = layer_01;
    k.c.surface_raised_base = layer_01;
    k.c.surface_hover = hover;
    k.c.surface_raised_hover = hover;
    k.c.surface_float = layer_02;
    k.c.border_hover = accent;
    k.c.surface_disabled = sidebar;
    k.c.border_disabled = border_weak;
    k.c.std_border = border;
    k.c.std_text = text;
    k.c.std_icon = muted;
    k.c.std_icon_strong = accent;
    k.c.text_weak = muted;
    k.c.success.icon = success;
    k.c.success.fg = success;
    k.c.success.bg = k.alpha(success, tint_alpha);
    k.c.danger.icon = danger;
    k.c.danger.fg = danger;
    k.c.danger.bg = k.alpha(danger, tint_alpha);
    k.c.warning.fg = color("#946200", "#d9ad57");
    k.c.warning.icon = k.c.warning.fg;
    k.c.warning.bg = k.alpha(k.c.warning.fg, tint_alpha);
    k.radius.md = 6.0;
    k.radius.lg = 14.0;
    k.ty.body = TextStyle::new(14.0, 400.0).lh(22.0);
    k.ty.body_medium = TextStyle::new(14.0, 550.0).lh(22.0);
    k.ty.ui = TextStyle::new(12.0, 400.0).lh(19.0);
    k.ty.ui_medium = TextStyle::new(12.0, 500.0).lh(19.0);
    k.ty.ui_compact = TextStyle::new(12.0, 400.0).lh(16.0);
    k.ty.small = TextStyle::new(11.0, 400.0).lh(16.0);
    k.ty.small_medium = TextStyle::new(11.0, 550.0).lh(16.0);
    k.ty.text_xsmall_medium = k.ty.small_medium;
    k.ty.text_small = k.ty.ui;
    k.ty.text_small_medium = k.ty.ui_medium;
    k.ty.text_xsmall = k.ty.small;
    k.elevation.button_neutral.clear();
    k
}

pub fn with_density(mut k: Kit, density: TranscriptDensity) -> Kit {
    let (body, body_medium, ui, ui_medium, ui_compact, small, small_medium, mono) = match density {
        TranscriptDensity::Compact => (
            TextStyle::new(13.0, 400.0).lh(19.0),
            TextStyle::new(13.0, 550.0).lh(19.0),
            TextStyle::new(11.5, 400.0).lh(17.0),
            TextStyle::new(11.5, 500.0).lh(17.0),
            TextStyle::new(11.5, 400.0).lh(15.0),
            TextStyle::new(10.75, 400.0).lh(15.0),
            TextStyle::new(10.75, 550.0).lh(15.0),
            TextStyle::new(11.5, 400.0).lh(17.0),
        ),
        TranscriptDensity::Comfortable => (
            TextStyle::new(14.0, 400.0).lh(21.0),
            TextStyle::new(14.0, 550.0).lh(21.0),
            TextStyle::new(12.0, 400.0).lh(19.0),
            TextStyle::new(12.0, 500.0).lh(19.0),
            TextStyle::new(12.0, 400.0).lh(16.0),
            TextStyle::new(11.0, 400.0).lh(16.0),
            TextStyle::new(11.0, 550.0).lh(16.0),
            TextStyle::new(12.0, 400.0).lh(18.0),
        ),
        TranscriptDensity::Relaxed => (
            TextStyle::new(15.0, 400.0).lh(23.0),
            TextStyle::new(15.0, 550.0).lh(23.0),
            TextStyle::new(12.5, 400.0).lh(20.0),
            TextStyle::new(12.5, 500.0).lh(20.0),
            TextStyle::new(12.5, 400.0).lh(17.0),
            TextStyle::new(11.5, 400.0).lh(17.0),
            TextStyle::new(11.5, 550.0).lh(17.0),
            TextStyle::new(12.5, 400.0).lh(19.0),
        ),
    };
    k.ty.body = body;
    k.ty.body_medium = body_medium;
    k.ty.ui = ui;
    k.ty.ui_medium = ui_medium;
    k.ty.ui_compact = ui_compact;
    k.ty.small = small;
    k.ty.small_medium = small_medium;
    k.ty.mono = mono;
    k.ty.text_small = k.ty.ui;
    k.ty.text_small_medium = k.ty.ui_medium;
    k.ty.text_xsmall = k.ty.small;
    k.ty.text_xsmall_medium = k.ty.small_medium;
    k
}

pub fn with_contrast(mut k: Kit, contrast: i8) -> Kit {
    if contrast > 0 {
        let boost = (contrast.min(2) as f32) * 0.10;
        k.c.border_weak = k.c.border_weak.mix(k.c.text_base, boost * 0.7);
        k.c.border_muted = k.c.border_weak;
        k.c.border_base = k.c.border_base.mix(k.c.text_base, boost);
        k.c.std_border = k.c.border_base;
        k.c.border_strong = k.c.border_strong.mix(k.c.text_base, boost);
        k.c.text_muted = k.c.text_muted.mix(k.c.text_base, boost * 1.2);
        k.c.text_weak = k.c.text_muted;
    } else if contrast < 0 {
        let soften = f32::from(contrast.unsigned_abs().min(2)) * 0.25;
        k.c.border_weak = k.c.border_weak.mix(k.c.bg_base, soften);
        k.c.border_muted = k.c.border_weak;
        k.c.border_base = k.c.border_base.mix(k.c.bg_base, soften * 0.8);
        k.c.std_border = k.c.border_base;
    }
    k
}

pub fn markdown(k: &Kit) -> MarkdownStyle {
    let density = if k.ty.body.size <= 13.2 {
        TranscriptDensity::Compact
    } else if k.ty.body.size >= 14.8 {
        TranscriptDensity::Relaxed
    } else {
        TranscriptDensity::Comfortable
    };
    let (h1, h2, h3, h4) = match density {
        TranscriptDensity::Compact => (
            TextStyle::new(16.5, 620.0).lh(22.0),
            TextStyle::new(14.5, 600.0).lh(20.0),
            TextStyle::new(13.0, 600.0).lh(18.0),
            TextStyle::new(12.5, 600.0).lh(17.0),
        ),
        TranscriptDensity::Comfortable => (
            TextStyle::new(18.0, 620.0).lh(24.0),
            TextStyle::new(16.0, 600.0).lh(22.0),
            TextStyle::new(14.5, 600.0).lh(20.0),
            TextStyle::new(13.5, 600.0).lh(18.0),
        ),
        TranscriptDensity::Relaxed => (
            TextStyle::new(19.0, 620.0).lh(26.0),
            TextStyle::new(17.0, 600.0).lh(24.0),
            TextStyle::new(15.5, 600.0).lh(22.0),
            TextStyle::new(14.5, 600.0).lh(20.0),
        ),
    };
    let (code_size, code_lh, code_pad, list_indent, list_gap, inline_pad) = match density {
        TranscriptDensity::Compact => (11.0, 17.0, 9.0, 18.0, 2.0, 4.0),
        TranscriptDensity::Comfortable => (11.5, 18.0, 11.0, 20.0, 3.0, 4.5),
        TranscriptDensity::Relaxed => (12.5, 20.0, 14.0, 24.0, 5.0, 5.0),
    };
    let (para, code_gap, list_gap) = match density {
        TranscriptDensity::Compact => (8.0, (8.0, 16.0), list_gap),
        TranscriptDensity::Comfortable => (10.0, (10.0, 20.0), list_gap),
        TranscriptDensity::Relaxed => (14.0, (14.0, 26.0), list_gap),
    };
    MarkdownStyle::from_kit(k)
        .body_font(k.ty.body)
        .strong_weight(600.0)
        .heading_font(1, h1)
        .heading_font(2, h2)
        .heading_font(3, h3)
        .heading_font(4, h4)
        .heading_margin(1, para + 8.0, para)
        .heading_margin(2, para + 6.0, para)
        .heading_margin(3, para + 4.0, para * 0.8)
        .paragraph_margin(0.0, para)
        .code_margin(code_gap.0, code_gap.1)
        .inline_code_bg(k.c.layer_01)
        .inline_code_text(k.c.text_base)
        .inline_code_font(0.88, 450.0)
        .inline_code_pad(inline_pad)
        .code_block_font(TextStyle {
            size: code_size,
            line_height: code_lh,
            ..k.ty.mono
        })
        .code_block_padding(code_pad, code_pad)
        .code_block_radius(7.0)
        .code_block(k.c.layer_01, k.c.border_weak)
        .quote(k.c.border_strong, 2.0, 10.0, k.c.text_muted)
        .rule(k.c.border_weak)
        .link(k.c.text_accent)
        .link_underline(k.alpha(k.c.text_accent, 0.35))
        .list(list_indent, list_gap)
}

/// Inline patches sit on the conversation surface, with the theme's own selection colour.
pub fn inline_diff(k: &Kit) -> Kit {
    let mut k = k.clone();
    k.c.layer_01 = k.c.bg_base;
    k.c.info.icon = k.c.text_accent;
    k.c.info.fg = k.c.text_accent;
    k
}
