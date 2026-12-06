use rune::{Color, TextStyle, color::hex};
use rune_kit::{Kit, MarkdownStyle};

pub fn kit(dark: bool) -> Kit {
    appearance(dark, "caelum", "violet")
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
            "#0e0e0e", "#141414", "#171717", "#1e1e1e", "#262626", "#232323", "#303030", "#424242",
            "#e7e8ec", "#9698a3", "#6f727e", "#a39af6", "#6659b0", "#89bc9b", "#efa4ab",
        ],
        (_, false) => [
            "#fafafa", "#f2f2f2", "#f6f6f6", "#ffffff", "#e9e9e9", "#e8e8e8", "#dcdcdc", "#c6c6c6",
            "#252630", "#656776", "#8a8c9b", "#6c56b0", "#6659b0", "#337348", "#b53a51",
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
    k.c.submit_fg = if family == "vercel" && dark && custom_accent.is_none() {
        bg
    } else {
        Color::WHITE
    };
    k.c.submit_icon = k.c.submit_fg;
    if family == "vercel" {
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
    k.ty.body = TextStyle::new(15.0, 400.0).lh(26.0);
    k.ty.body_medium = TextStyle::new(15.0, 550.0).lh(26.0);
    k.ty.ui = TextStyle::new(12.0, 400.0).lh(20.0);
    k.ty.ui_medium = TextStyle::new(12.0, 500.0).lh(20.0);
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

pub fn markdown(k: &Kit) -> MarkdownStyle {
    MarkdownStyle::from_kit(k)
        .body_font(k.ty.body)
        .strong_weight(600.0)
        .heading_font(1, TextStyle::new(20.0, 620.0).lh(28.0))
        .heading_font(2, TextStyle::new(17.0, 600.0).lh(25.0))
        .heading_font(3, TextStyle::new(15.0, 600.0).lh(23.0))
        .heading_font(4, TextStyle::new(13.5, 600.0).lh(20.0))
        .inline_code_bg(k.alpha(k.c.text_base, if k.dark { 0.08 } else { 0.06 }))
        .inline_code_text(k.c.text_base)
        .inline_code_font(0.86, 450.0)
        .inline_code_pad(4.0)
        .code_block_font(TextStyle {
            size: 12.5,
            line_height: 20.0,
            ..k.ty.mono
        })
        .code_block_padding(14.0, 14.0)
        .code_block_radius(8.0)
        .code_block(k.c.bg_deep, k.c.border_weak)
        .quote(k.c.border_strong, 2.5, 14.0, k.c.text_muted)
        .rule(k.c.border_weak)
        .link(k.c.text_accent)
        .link_underline(k.alpha(k.c.text_accent, 0.35))
        .list(24.0, 5.0)
}

/// Inline patches sit on the conversation surface, with the theme's own selection colour.
pub fn inline_diff(k: &Kit) -> Kit {
    let mut k = k.clone();
    k.c.layer_01 = k.c.bg_base;
    k.c.info.icon = k.c.text_accent;
    k.c.info.fg = k.c.text_accent;
    k
}
