use caelum_core::application::{Preferences, TranscriptDensity};
use rune::{Color, TextStyle, color::hex};
use rune_kit::{Kit, MarkdownStyle};

mod code;
mod density;
mod fonts;

pub(crate) use code::{CODE_HEADER, diff_look, syntax};
pub use density::{Density, density};
pub use fonts::{families, font_families};

const BODY_SIZE: f32 = 14.0;
/// Includes the 32pt gutters on each side of a full-size reading column.
pub(crate) const READING_WIDTH: f32 = 720.0;

pub(crate) const PALETTE: [(&str, &str); 12] = [
    ("#6c56b0", "#a39af6"),
    ("#216f68", "#72c7bf"),
    ("#875819", "#e4b56e"),
    ("#3568b0", "#82b4f4"),
    ("#a54163", "#e79ab0"),
    ("#406f36", "#91c788"),
    ("#a14e24", "#eda477"),
    ("#236b83", "#78c5df"),
    ("#93408c", "#da99d4"),
    ("#657127", "#c0ca7c"),
    ("#4a58a9", "#9ca8f2"),
    ("#a84444", "#ee9292"),
];

pub(crate) fn palette_ink(index: usize, k: &Kit) -> Color {
    let (light, dark) = PALETTE[index];
    hex(if k.dark { dark } else { light }).unwrap()
}

pub fn kit(dark: bool) -> Kit {
    appearance(dark, Preferences::DEFAULT_THEME_FAMILY, "theme")
}

/// Rune's Kit uses 30% of the link ink in both modes. Neutral themes use
/// body ink for links, so give selection its own hue without recoloring links.
pub(crate) fn selection(k: &Kit) -> Color {
    let tint = if k.c.text_accent == k.c.text_base {
        Color::srgb(0x4d8ef7)
    } else {
        k.c.text_accent
    };
    k.alpha(tint, if k.dark { 0.30 } else { 0.18 })
}

pub fn flat(p: &Preferences, dark: bool) -> bool {
    matches!(
        p.theme_family_for(dark),
        "caelum" | "vercel" | "translucent"
    )
}

pub(crate) struct MessageColors {
    pub composer: Color,
    pub composer_border: Color,
    pub bubble: Color,
}

pub(crate) fn message_colors(s: &crate::Workspace, k: &Kit) -> MessageColors {
    let family = s
        .live
        .as_ref()
        .map_or(Preferences::DEFAULT_THEME_FAMILY, |l| {
            l.app.preferences.theme_family_for(k.dark)
        });
    if family == "vercel" {
        MessageColors {
            composer: k.c.layer_01,
            composer_border: k.c.border_weak,
            bubble: k.c.layer_02,
        }
    } else {
        MessageColors {
            composer: k.c.layer_02,
            composer_border: if k.dark {
                k.c.border_base
            } else {
                k.c.border_weak
            },
            bubble: k.c.layer_01.mix(k.c.layer_03, 0.6),
        }
    }
}

pub fn window(
    preferences: Option<&Preferences>,
    dark: bool,
    content: impl FnOnce(Kit, bool) -> rune::El,
) -> rune::El {
    let mut k = preferences.map_or_else(|| kit(dark), |p| active(p, dark));
    if !cfg!(target_os = "macos")
        || !preferences.is_some_and(|p| p.theme_family_for(dark) == "translucent")
    {
        return content(k, false);
    }
    // Tint one material behind all panes. Keep raised surfaces opaque for overlays.
    let fallback = k.c.bg_deep;
    k.c.bg_base = Color::TRANSPARENT;
    k.c.page = Color::TRANSPARENT;
    k.c.bg_deep = k.alpha(fallback, 0.16);
    content(k, true)
        .system_material(rune::SystemMaterial::Sidebar)
        .fill(fallback)
}

// Keep the slot stable so changing themes preserves focus in unkeyed descendants.
pub fn window_tint(k: &Kit, glass: bool, translucent_sidebar: bool) -> rune::El {
    let shell = rune::el()
        .key("window-tint")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .a11y_hidden();
    if glass {
        shell.fill(k.alpha(k.c.surface_weak, if k.dark { 0.78 } else { 0.84 }))
    } else if cfg!(target_os = "macos") && translucent_sidebar {
        // One material spans the sidebar, drag band and gutters. The canvases
        // above it stay opaque, so no tint seam appears at the traffic lights.
        shell
            .system_material(rune::SystemMaterial::Sidebar)
            .fill(k.c.bg_deep)
            .child(
                rune::el()
                    .w_full()
                    .h_full()
                    .fill(k.alpha(k.c.bg_deep, if k.dark { 0.82 } else { 0.87 })),
            )
    } else {
        shell.fill(k.c.bg_deep)
    }
}

pub(crate) fn help_look(k: &Kit) -> rune::HelpLook {
    rune::HelpLook::system(k.dark)
        .fill(k.c.surface_float)
        .ink(k.c.text_base)
        .ring(1., k.c.border_base)
        .radius(k.radius.md)
        .font(k.ty.small)
        .padding(9., 6.)
        .gap(8.)
        .margin(8.)
        .max_width(Some(340.))
        .shadows(k.shadow_layers(&k.elevation.md))
        .skip_delay(0.2)
        .fade(0.1, 0.06, 1.)
}

pub(crate) fn row_title(k: &Kit) -> TextStyle {
    k.ty.ui_medium
}

pub(crate) fn page_title() -> TextStyle {
    TextStyle::new(24.0, 600.0).lh(30.0).tracking(-0.50)
}

pub(crate) fn section_title() -> TextStyle {
    heading(16.0, 600.0, 22.0)
}

fn heading(size: f32, weight: f32, line_height: f32) -> TextStyle {
    // Rune takes points; keep headings at -0.015 em across levels and densities.
    TextStyle::new(size, weight)
        .lh(line_height)
        .tracking(-0.015 * size)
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

pub const FAMILIES: [(&str, &str); 7] = [
    ("caelum", "Caelum"),
    ("vercel", "Vercel"),
    ("linear", "Linear"),
    ("catppuccin", "Catppuccin"),
    ("nord", "Nord"),
    ("tokyo-night", "Tokyo Night"),
    ("translucent", "Translucent"),
];
pub const ACCENTS: [&str; 7] = ["theme", "violet", "blue", "teal", "green", "amber", "rose"];

pub fn appearance(dark: bool, family: &str, accent_name: &str) -> Kit {
    let mut k = Kit::neutral(dark);
    let color = |light, dark_value| hex(if dark { dark_value } else { light }).unwrap();

    let values = match (family, dark) {
        ("vercel", true) => [
            "#000000", "#0a0a0a", "#0e0e0e", "#161616", "#1f1f1f", "#1f1f1f", "#2e2e2e", "#454545",
            "#ededed", "#a1a1a1", "#737373", "#ededed", "#dcdcdc", "#46c983", "#ff6369", "#d9ad57",
        ],
        // The hairline needs two more gray steps than hover to clear 1.09:1 on layer_02.
        ("vercel", false) => [
            "#ffffff", "#fafafa", "#fafafa", "#f2f2f2", "#eaeaea", "#e8e8e8", "#d4d4d4", "#a8a8a8",
            "#171717", "#666666", "#737373", "#171717", "#171717", "#007a43", "#c92035", "#946200",
        ],
        ("linear", true) => [
            "#0f1011", "#08090a", "#141517", "#1b1c1f", "#23252a", "#2a2c31", "#353840", "#494c56",
            "#f7f8f8", "#8a8f98", "#7e838c", "#7170ff", "#5e6ad2", "#4cb782", "#eb5757", "#d9ad57",
        ],
        ("linear", false) => [
            "#ffffff", "#f7f8f9", "#f4f5f8", "#eff1f5", "#e6e9ef", "#dcdfe6", "#cfd3dc", "#b8bdc8",
            "#1d1f24", "#59606c", "#6e7480", "#5e6ad2", "#5e6ad2", "#1f7a4d", "#c93737", "#946200",
        ],
        ("catppuccin", true) => [
            "#1e1e2e", "#181825", "#262738", "#313244", "#45475a", "#45475a", "#585b70", "#6c7086",
            "#cdd6f4", "#a6adc8", "#8990a8", "#cba6f7", "#6c468f", "#a6e3a1", "#f38ba8", "#f9e2af",
        ],
        ("catppuccin", false) => [
            "#eff1f5", "#e6e9ef", "#f8f9fc", "#ffffff", "#dce0e8", "#d2d6e0", "#bcc0cc", "#acb0be",
            "#4c4f69", "#5d6076", "#6c6f85", "#8839ef", "#8839ef", "#287e1b", "#b3214d", "#8c5a00",
        ],
        ("nord", true) => [
            "#2e3440", "#272c36", "#353c4a", "#3b4252", "#434c5e", "#4c566a", "#5e6a82", "#707e98",
            "#eceff4", "#a7b0c0", "#8e99ad", "#88c0d0", "#376778", "#a3be8c", "#e0949c", "#ebcb8b",
        ],
        ("nord", false) => [
            "#eceff4", "#e5e9f0", "#f5f7fa", "#ffffff", "#d8dee9", "#cfd6e2", "#bac4d4", "#a4b1c5",
            "#2e3440", "#525d70", "#616d82", "#3b7189", "#3b7189", "#466834", "#9e3b4e", "#855700",
        ],
        ("tokyo-night", true) => [
            "#1a1b26", "#16161e", "#202334", "#24283b", "#292e42", "#353b54", "#464e70", "#5b648a",
            "#c0caf5", "#9aa5ce", "#818cb8", "#7aa2f7", "#3d59a1", "#9ece6a", "#f7768e", "#e0af68",
        ],
        ("tokyo-night", false) => [
            "#e1e2e7", "#d5d6db", "#e9eaef", "#f0f0f4", "#cbd0df", "#c2c7d6", "#adb6cb", "#95a0ba",
            "#343b58", "#4d5a72", "#5b6780", "#2e5f9d", "#34548a", "#385f0d", "#9f2240", "#7a4f00",
        ],
        // Translucent uses the default Caelum palette with a system material in window().
        (_, true) => [
            "#0a0a0b", "#111113", "#161618", "#1b1b1e", "#232327", "#242427", "#343437", "#494949",
            "#ededed", "#a8a8a8", "#898989", "#ededed", "#dcdcdc", "#46c983", "#ff6369", "#d9ad57",
        ],
        (_, false) => [
            "#ffffff", "#f5f5f7", "#fafafb", "#f6f6f8", "#ededf0", "#ebebee", "#d9d9dc", "#bdbdbd",
            "#171717", "#606060", "#747474", "#171717", "#171717", "#007a43", "#c92035", "#946200",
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
        warning,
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
    k.c.hover = k.alpha(text, if dark { 0.08 } else { 0.055 });
    k.c.pressed = k.alpha(text, if dark { 0.12 } else { 0.095 });
    k.c.bg_button_neutral = layer_02;
    k.c.bg_accent = solid;
    k.c.bg_icon_button_contrast = k.c.bg_accent;
    k.c.submit_highlight = Color::TRANSPARENT;
    let monochrome =
        matches!(family, "caelum" | "vercel" | "translucent") && custom_accent.is_none();
    k.c.submit_fg = if monochrome && dark { bg } else { Color::WHITE };
    if monochrome && dark {
        k.c.contrast_hover = bg.alpha(0.06);
        k.c.submit_hover = k.c.contrast_hover;
        k.c.contrast_pressed = bg.alpha(0.12);
    }
    k.c.submit_icon = k.c.submit_fg;
    k.c.bg_contrast = solid;
    k.c.text_contrast = k.c.submit_fg;
    k.c.knob_on = k.c.submit_fg;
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
    k.c.border_hover = border_strong;
    // Keep focus at least 3:1 against the control surfaces after blending.
    let focus_alpha = match (monochrome, dark) {
        (true, true) => 0.45,
        (true, false) => 0.48,
        (false, _) => 0.88,
    };
    k.c.border_focus = k.alpha(accent, focus_alpha);
    k.c.border_active = k.c.border_focus;
    k.c.surface_base = bg;
    k.c.surface_weak = sidebar;
    k.c.surface_raised = layer_01;
    k.c.surface_raised_base = layer_01;
    k.c.surface_hover = hover;
    k.c.surface_raised_hover = hover;
    k.c.surface_float = layer_02;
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
    k.c.success.border = k.alpha(success, 0.24);
    k.c.danger.icon = danger;
    k.c.danger.fg = danger;
    k.c.danger.bg = k.alpha(danger, tint_alpha);
    k.c.danger.border = k.alpha(danger, 0.24);
    k.c.warning.fg = warning;
    k.c.warning.icon = warning;
    k.c.warning.bg = k.alpha(warning, tint_alpha);
    k.c.warning.border = k.alpha(warning, 0.24);
    k.radius.md = 6.0;
    k.radius.lg = 10.0;
    k.motion.control = rune::Spring::new(0.10, 0.0);
    k.motion.overlay = rune::Spring::new(0.12, 0.0);
    k.motion.disclosure = rune::Spring::new(0.18, 0.0);
    k.ty.body = TextStyle::new(BODY_SIZE, 400.0).lh(22.0).tracking(-0.14);
    k.ty.body_medium = TextStyle::new(BODY_SIZE, 550.0).lh(22.0).tracking(-0.14);
    k.ty.ui = TextStyle::new(13.0, 400.0).lh(20.0).tracking(-0.10);
    k.ty.ui_medium = TextStyle::new(13.0, 500.0).lh(20.0).tracking(-0.10);
    k.ty.ui_compact = TextStyle::new(12.0, 400.0).lh(16.0);
    k.ty.mono = TextStyle::new(13.0, 400.0).lh(20.0).mono();
    k.ty.small = TextStyle::new(12.0, 400.0).lh(16.0);
    k.ty.small_medium = TextStyle::new(12.0, 500.0).lh(16.0);
    k.ty.text_xsmall_medium = k.ty.small_medium;
    k.ty.text_small = k.ty.ui;
    k.ty.text_small_medium = k.ty.ui_medium;
    k.ty.text_xsmall = k.ty.small;
    k.elevation.button_neutral.clear();
    k
}

pub fn with_density(mut k: Kit, density: TranscriptDensity) -> Kit {
    let (body, ui, ui_compact, small, mono) = match density {
        TranscriptDensity::Comfortable => return k,
        TranscriptDensity::Compact => (
            (13.0, 19.0),
            (11.5, 17.0),
            (11.5, 15.0),
            (10.75, 15.0),
            (11.5, 17.0),
        ),
        TranscriptDensity::Relaxed => (
            (16.0, 25.0),
            (13.5, 21.0),
            (12.5, 17.0),
            (12.5, 17.0),
            (13.5, 21.0),
        ),
    };
    let resize = |style: TextStyle, (size, line_height)| TextStyle {
        size,
        line_height,
        ..style
    };
    k.ty.body = resize(k.ty.body, body);
    k.ty.body_medium = resize(k.ty.body_medium, body);
    k.ty.ui = resize(k.ty.ui, ui);
    k.ty.ui_medium = resize(k.ty.ui_medium, ui);
    k.ty.ui_compact = resize(k.ty.ui_compact, ui_compact);
    k.ty.small = resize(k.ty.small, small);
    k.ty.small_medium = resize(k.ty.small_medium, small);
    k.ty.mono = resize(k.ty.mono, mono);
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
        k.c.layer_04 = k.c.border_base;
        k.c.border_strong = k.c.border_strong.mix(k.c.text_base, boost);
        k.c.border_focus.a = (k.c.border_focus.a + boost).min(1.0);
        k.c.border_active = k.c.border_focus;
        k.c.text_muted = k.c.text_muted.mix(k.c.text_base, boost * 1.2);
        k.c.text_weak = k.c.text_muted;
        k.c.text_faint = k.c.text_faint.mix(k.c.text_base, boost * 0.8);
        k.c.icon_faint = k.c.text_faint;
    } else if contrast < 0 {
        let soften = f32::from(contrast.unsigned_abs().min(2)) * 0.25;
        k.c.border_weak = k.c.border_weak.mix(k.c.bg_base, soften);
        k.c.border_muted = k.c.border_weak;
        k.c.border_base = k.c.border_base.mix(k.c.bg_base, soften * 0.8);
        k.c.std_border = k.c.border_base;
        k.c.layer_04 = k.c.border_base;
        k.c.border_strong = k.c.border_strong.mix(k.c.bg_base, soften * 0.6);
    }
    k.c.border_hover = k.c.border_strong;
    k
}

pub(crate) fn thought(k: &Kit) -> MarkdownStyle {
    markdown(k)
        .body_font(k.ty.ui)
        .text(k.c.text_muted)
        .paragraph_margin(0., 6.)
}

pub fn markdown(k: &Kit) -> MarkdownStyle {
    let density = if k.ty.body.size < BODY_SIZE {
        TranscriptDensity::Compact
    } else if k.ty.body.size > BODY_SIZE {
        TranscriptDensity::Relaxed
    } else {
        TranscriptDensity::Comfortable
    };
    let (h1, h2, h3, h4) = match density {
        TranscriptDensity::Compact => (
            heading(16.5, 620.0, 22.0),
            heading(14.5, 600.0, 20.0),
            heading(13.0, 600.0, 18.0),
            heading(12.5, 600.0, 17.0),
        ),
        TranscriptDensity::Comfortable => (
            heading(20.0, 620.0, 28.0),
            heading(18.0, 600.0, 24.0),
            heading(15.0, 600.0, 22.0),
            heading(13.0, 600.0, 19.0),
        ),
        TranscriptDensity::Relaxed => (
            heading(24.0, 620.0, 32.0),
            heading(20.0, 600.0, 28.0),
            heading(16.0, 600.0, 25.0),
            heading(14.5, 600.0, 22.0),
        ),
    };
    let (code_size, code_lh, code_pad, list_indent, list_gap, inline_pad) = match density {
        TranscriptDensity::Compact => (11.0, 17.0, 9.0, 18.0, 2.0, 4.0),
        TranscriptDensity::Comfortable => (13.0, 20.0, 11.0, 20.0, 3.0, 4.5),
        TranscriptDensity::Relaxed => (13.5, 22.0, 14.0, 24.0, 5.0, 5.0),
    };
    let para = match density {
        TranscriptDensity::Compact => 8.0,
        TranscriptDensity::Comfortable => 12.0,
        TranscriptDensity::Relaxed => 14.0,
    };
    MarkdownStyle::from_kit(k)
        .selection(selection(k))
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
        .code_margin(para, para)
        .inline_code_bg(k.c.layer_01)
        .inline_code_text(k.c.text_base)
        .inline_code_font(0.86, 450.0)
        .inline_code_pad(inline_pad)
        .code_block_font(TextStyle {
            size: code_size,
            line_height: code_lh,
            ..k.ty.mono
        })
        .code_block_padding(code_pad, code_pad)
        .code_block_radius(0.)
        .code_block(k.c.layer_01, Color::TRANSPARENT)
        .syntax_theme(syntax(k))
        .diff(
            code::line_wash(k, k.c.success.fg),
            code::line_wash(k, k.c.danger.fg),
        )
        .diff_hunk(k.c.text_muted)
        .quote(k.c.border_strong, 2.0, 10.0, k.c.text_muted)
        .rule(k.c.border_weak)
        .link(k.c.text_accent)
        .link_underline(k.alpha(k.c.text_accent, 0.35))
        .list(list_indent, list_gap)
}
