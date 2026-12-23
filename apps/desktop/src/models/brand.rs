//! Bundled company marks; model families and connection providers are distinct.
use rune::{El, Icon, TextStyle, col, icon, text};
use rune_kit::Kit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Brand {
    Alibaba,
    Anthropic,
    DeepSeek,
    Google,
    Meta,
    MiniMax,
    Mistral,
    Moonshot,
    OpenAi,
    OpenCode,
    Xai,
    Zai,
}

impl Brand {
    pub(super) fn provider(id: &str) -> Option<Self> {
        Some(match id.to_ascii_lowercase().as_str() {
            "alibaba" | "alibaba-cn" | "qwen" => Self::Alibaba,
            "anthropic" => Self::Anthropic,
            "deepseek" => Self::DeepSeek,
            "google" | "google-vertex" => Self::Google,
            "meta" => Self::Meta,
            "minimax" | "minimax-cn" | "minimax-coding-plan" => Self::MiniMax,
            "mistral" => Self::Mistral,
            "moonshotai" | "moonshotai-cn" | "kimi-for-coding" => Self::Moonshot,
            "openai" | "codex" => Self::OpenAi,
            "opencode" | "opencode-go" => Self::OpenCode,
            "xai" => Self::Xai,
            "zai" | "zhipuai" | "zai-coding-plan" => Self::Zai,
            _ => return None,
        })
    }

    pub(super) fn model(id: &str, name: &str, connection: &str) -> Option<Self> {
        for value in [id.rsplit('/').next().unwrap_or(id), name] {
            let value = value.to_ascii_lowercase();
            let brand = if value.starts_with("claude") {
                Some(Self::Anthropic)
            } else if value.starts_with("gpt-")
                || value.starts_with("chatgpt-")
                || ["o1", "o3", "o4"]
                    .iter()
                    .any(|prefix| value == *prefix || value.starts_with(&format!("{prefix}-")))
            {
                Some(Self::OpenAi)
            } else if value.starts_with("gemini") || value.starts_with("gemma") {
                Some(Self::Google)
            } else if value.starts_with("deepseek") {
                Some(Self::DeepSeek)
            } else if value.starts_with("kimi") || value.starts_with("moonshot") {
                Some(Self::Moonshot)
            } else if value.starts_with("minimax") {
                Some(Self::MiniMax)
            } else if value.starts_with("glm") {
                Some(Self::Zai)
            } else if value.starts_with("qwen") || value.starts_with("qwq") {
                Some(Self::Alibaba)
            } else if value.starts_with("llama") {
                Some(Self::Meta)
            } else if ["mistral", "mixtral", "devstral", "codestral", "magistral"]
                .iter()
                .any(|p| value.starts_with(p))
            {
                Some(Self::Mistral)
            } else if value.starts_with("grok") {
                Some(Self::Xai)
            } else {
                None
            };
            if brand.is_some() {
                return brand;
            }
        }
        Self::provider(connection)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Alibaba => "Alibaba",
            Self::Anthropic => "Anthropic",
            Self::DeepSeek => "DeepSeek",
            Self::Google => "Google",
            Self::Meta => "Meta",
            Self::MiniMax => "MiniMax",
            Self::Mistral => "Mistral",
            Self::Moonshot => "Moonshot AI",
            Self::OpenAi => "OpenAI",
            Self::OpenCode => "OpenCode",
            Self::Xai => "xAI",
            Self::Zai => "Z.ai",
        }
    }

    pub(super) fn mark(self, size: f32, k: &Kit) -> El {
        // Rune rasterizes intrinsic SVG paints at device scale. Only currentColor follows the theme.
        icon(self.glyph(), size).color(k.c.icon_base).a11y_hidden()
    }

    pub(super) fn glyph(self) -> &'static Icon {
        macro_rules! mark {
            ($name:literal) => {{
                static MARK: Icon = Icon::svg(
                    concat!("model-brand-", $name),
                    include_str!(concat!("../../assets/models/", $name, ".svg")),
                );
                &MARK
            }};
        }
        match self {
            Self::Alibaba => mark!("alibaba"),
            Self::Anthropic => mark!("anthropic"),
            Self::DeepSeek => mark!("deepseek"),
            Self::Google => mark!("google"),
            Self::Meta => mark!("meta"),
            Self::MiniMax => mark!("minimax"),
            Self::Mistral => mark!("mistral"),
            Self::Moonshot => mark!("moonshotai"),
            Self::OpenAi => mark!("openai"),
            Self::OpenCode => mark!("opencode"),
            Self::Xai => mark!("xai"),
            Self::Zai => mark!("zai"),
        }
    }
}

pub(crate) fn glyph_for(name: &str) -> Option<&'static Icon> {
    Brand::model("", name, name).map(Brand::glyph)
}

pub(super) fn logo(brand: Option<Brand>, name: &str, size: f32, k: &Kit) -> El {
    if let Some(brand) = brand {
        brand.mark(size, k)
    } else {
        col()
            .size(size, size)
            .center()
            .child(
                text(
                    name.chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                )
                .font(TextStyle::new(size * 0.55, 600.0))
                .color(k.c.text_muted),
            )
            .a11y_hidden()
    }
}
