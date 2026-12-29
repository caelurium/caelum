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
    fn provider(id: &str) -> Option<Self> {
        let lower;
        let id = if id.bytes().any(|b| b.is_ascii_uppercase()) {
            lower = id.to_ascii_lowercase();
            lower.as_str()
        } else {
            id
        };
        Some(match id {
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
            let starts = |prefix: &str| {
                value
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
            };
            if starts("claude") {
                return Some(Self::Anthropic);
            } else if starts("gpt-")
                || starts("chatgpt-")
                || (["o1", "o3", "o4"].into_iter().any(starts)
                    && matches!(value.as_bytes().get(2), None | Some(b'-')))
            {
                return Some(Self::OpenAi);
            } else if starts("gemini") || starts("gemma") {
                return Some(Self::Google);
            } else if starts("deepseek") {
                return Some(Self::DeepSeek);
            } else if starts("kimi") || starts("moonshot") {
                return Some(Self::Moonshot);
            } else if starts("minimax") {
                return Some(Self::MiniMax);
            } else if starts("glm") {
                return Some(Self::Zai);
            } else if starts("qwen") || starts("qwq") {
                return Some(Self::Alibaba);
            } else if starts("llama") {
                return Some(Self::Meta);
            } else if ["mistral", "mixtral", "devstral", "codestral", "magistral"]
                .into_iter()
                .any(starts)
            {
                return Some(Self::Mistral);
            } else if starts("grok") {
                return Some(Self::Xai);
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
