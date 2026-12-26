//! USD per million tokens, in `StatsTokens::by_type` order. Reasoning is
//! billed as output; absent cache rates fall back to ordinary input.
use caelum_protocol::{StatsModelRef, StatsModelUsage};
use serde_json::Value;
use std::collections::HashMap;

type Rates = [f64; 5];

#[derive(Default)]
pub(crate) struct Prices {
    qualified: HashMap<String, Rates>,
    // Old local OpenCode records only kept the model, without its provider.
    unique: HashMap<String, Option<Rates>>,
}

impl Prices {
    pub(crate) fn from_models(models: &[Value]) -> Self {
        let mut prices = Self::default();
        for model in models {
            let (Some(provider), Some(id), Some(rates)) = (
                model["providerID"].as_str(),
                model["id"].as_str(),
                model_rates(&model["cost"]),
            ) else {
                continue;
            };
            prices.qualified.insert(format!("{provider}/{id}"), rates);
            prices
                .unique
                .entry(id.into())
                .and_modify(|old| {
                    if *old != Some(rates) {
                        *old = None;
                    }
                })
                .or_insert(Some(rates));
        }
        prices
    }

    pub(super) fn resolve(&self, model: &StatsModelRef) -> Option<Rates> {
        let id = model.id.split('#').next()?;
        let provider = match model.provider_id.as_str() {
            "Codex" => "openai",
            other => other,
        };
        self.qualified
            .get(&format!("{provider}/{id}"))
            .or_else(|| self.qualified.get(id))
            .copied()
            .or_else(|| match provider {
                "OpenCode" | "Boat" | "Antigravity" => self.unique.get(id).copied().flatten(),
                _ => None,
            })
            .or_else(|| rates(id))
    }
}

fn model_rates(cost: &Value) -> Option<Rates> {
    // OpenCode v2 lists the base price alongside optional long-context tiers.
    // A turn or a whole report is not a single request's context length.
    let cost = match cost.as_array() {
        Some(tiers) => tiers.iter().find(|tier| tier["tier"].is_null())?,
        None => cost,
    };
    let input = cost["input"].as_f64()?;
    let output = cost["output"].as_f64()?;
    let cache = |key: &str, flat: &str| {
        cost["cache"]
            .get(key)
            .or_else(|| cost.get(flat))
            .map_or(Some(input), Value::as_f64)
    };
    let read = cache("read", "cache_read")?;
    let write = cache("write", "cache_write")?;
    let rates = [input, read, write, output, output];
    rates
        .iter()
        .all(|r| r.is_finite() && *r >= 0.)
        .then_some(rates)
}

/// Standard text API rates from https://models.dev/api.json (December 2026),
/// including historical model IDs. DeepSeek's base (off-peak) rates and
/// aliases: https://api-docs.deepseek.com/quick_start/pricing.
pub(super) fn rates(model: &str) -> Option<Rates> {
    let slug = model.rsplit('/').next()?.trim().to_ascii_lowercase();
    let id = slug.split(['#', '@']).next()?;
    // Bedrock uses e.g. us.anthropic.claude-…; routers also use 4.6 for 4-6.
    let id = id
        .strip_prefix("anthropic.")
        .or_else(|| id.split_once(".anthropic.").map(|(_, name)| name))
        .unwrap_or(id);
    let claude = (id.starts_with("claude-") && id.contains('.')).then(|| id.replace('.', "-"));
    let mut id = claude.as_deref().unwrap_or(id);
    // Strip only recognised snapshots and effort variants. In particular,
    // never turn an unknown mini/pro/flash tier into the flagship model.
    while let Some((base, suffix)) = id.rsplit_once('-') {
        if matches!(
            suffix,
            "latest"
                | "preview"
                | "thinking"
                | "high"
                | "xhigh"
                | "low"
                | "medium"
                | "healthcare"
                | "v1:0"
        ) || (suffix == "fast" && id.starts_with("gpt-"))
            || (suffix == "max" && id.starts_with("claude-"))
            || (matches!(suffix.len(), 4 | 8) && suffix.bytes().all(|b| b.is_ascii_digit()))
        {
            id = base;
        } else if suffix.len() == 2 && suffix.bytes().all(|b| b.is_ascii_digit()) {
            let (prefix, month) = base.rsplit_once('-')?;
            if month.len() != 2 || !month.bytes().all(|b| b.is_ascii_digit()) {
                break;
            }
            id = prefix;
        } else {
            break;
        }
    }
    let (input, read, write, output) = match id {
        "gpt-4o" => (2.5, 1.25, 2.5, 10.),
        "gpt-4o-mini" => (0.15, 0.075, 0.15, 0.6),
        "gpt-4.1" | "o3" => (2., 0.5, 2., 8.),
        "gpt-4.1-mini" => (0.4, 0.1, 0.4, 1.6),
        "gpt-4.1-nano" => (0.1, 0.025, 0.1, 0.4),
        "o3-mini" => (1.1, 0.55, 1.1, 4.4),
        "o4-mini" => (1.1, 0.275, 1.1, 4.4),
        "gpt-5" | "gpt-5-codex" | "gpt-5.1" | "gpt-5.1-codex" | "gpt-5.1-codex-max" => {
            (1.25, 0.125, 1.25, 10.)
        }
        "gpt-5-mini" | "gpt-5.1-codex-mini" => (0.25, 0.025, 0.25, 2.),
        "gpt-5-nano" => (0.05, 0.005, 0.05, 0.4),
        "gpt-5-pro" => (15., 15., 15., 120.),
        "gpt-5.2" | "gpt-5.2-codex" | "gpt-5.3-codex" | "gpt-5.3-codex-spark" => {
            (1.75, 0.175, 1.75, 14.)
        }
        "gpt-5.2-pro" => (21., 21., 21., 168.),
        "gpt-5.4" | "gpt-5.4-codex" => (2.5, 0.25, 2.5, 15.),
        "gpt-5.4-mini" => (0.75, 0.075, 0.75, 4.5),
        "gpt-5.4-nano" => (0.2, 0.02, 0.2, 1.25),
        "gpt-5.4-pro" | "gpt-5.5-pro" => (30., 30., 30., 180.),
        "gpt-5.5" => (5., 0.5, 5., 30.),
        "gpt-5.6" | "gpt-5.6-sol" | "gpt-daybreak-blue" => (5., 0.5, 6.25, 30.),
        "gpt-daybreak-red" => (12.5, 1.25, 15.625, 75.),
        "gpt-5.6-terra" => (2., 0.2, 2.5, 12.),
        "gpt-5.6-luna" => (0.2, 0.02, 0.25, 1.2),
        "gpt-6" | "gpt-6-sol" => (2., 0.2, 2.5, 10.),
        "gpt-6-luna" => (0.1, 0.01, 0.125, 0.5),
        "gpt-6-astra" => (10., 1., 12.5, 50.),
        "gpt-6.1-terra" => (1., 0.05, 1.25, 5.),
        "gpt-6.1-sol" | "gpt-6.2-sol" => (2., 0.1, 2.5, 10.),
        "gpt-6.2-astra" | "gpt-6.3-astra" => (8., 0.4, 10., 40.),
        "claude-opus-4" | "claude-opus-4-1" => (15., 1.5, 18.75, 75.),
        "claude-opus-4-5" | "claude-opus-4-6" | "claude-opus-4-7" | "claude-opus-4-8"
        | "claude-opus-5" => (5., 0.5, 6.25, 25.),
        "claude-opus-5-5" | "claude-opus-5-6" => (4., 0.2, 5., 20.),
        "claude-fable-5" => (10., 1., 12.5, 50.),
        "claude-fable-5-1" => (10., 0.25, 12.5, 50.),
        "claude-fable-5-2" => (8., 0.2, 10., 40.),
        "claude-sonnet-4" | "claude-sonnet-4-5" | "claude-sonnet-4-6" | "claude-3-5-sonnet"
        | "claude-3-7-sonnet" => (3., 0.3, 3.75, 15.),
        "claude-sonnet-5" => (2., 0.2, 2.5, 10.),
        "claude-sonnet-5-5" | "claude-sonnet-5-6" => (2., 0.1, 2.5, 10.),
        "claude-haiku-5-5" => (0.1, 0.01, 0.125, 0.5),
        "claude-haiku-4-5" => (1., 0.1, 1.25, 5.),
        "claude-3-5-haiku" => (0.8, 0.08, 1., 4.),
        "gemini-2.5-pro" => (1.25, 0.125, 1.25, 10.),
        "gemini-2.5-flash" | "gemini-3.5-flash-lite" => (0.3, 0.03, 0.3, 2.5),
        "gemini-2.5-flash-lite" => (0.1, 0.01, 0.1, 0.4),
        "gemini-3-pro" | "gemini-3.1-pro" | "gemini-3.1-pro-preview-customtools" => {
            (2., 0.2, 2., 12.)
        }
        "gemini-3-flash" => (0.5, 0.05, 0.5, 3.),
        "gemini-3.1-flash-lite" => (0.25, 0.025, 0.25, 1.5),
        "gemini-3.5-flash" | "gemini-3.6-flash" | "gemini-3.7-flash" | "gemini-3.8-flash" => {
            (1.5, 0.15, 1.5, 7.5)
        }
        "gemini-helium" | "gemini-4-hydrogen" => (1.5, 0.075, 1.5, 7.5),
        "gemini-4-neon" => (3., 0.15, 3., 15.),
        "gemini-4-carbon" | "gemini-4-argon" | "gemini-4-argon-contributor" => (4., 0.2, 4., 20.),
        "deepseek-r1" => (0.55, 0.14, 0.55, 2.19),
        "deepseek-v3" | "deepseek-v3.1" => (0.27, 0.07, 0.27, 1.1),
        "deepseek-chat" | "deepseek-reasoner" | "deepseek-v3.2" => (0.28, 0.028, 0.28, 0.42),
        "deepseek-flash"
        | "deepseek-v4-flash"
        | "deepseek-v4-flash-vision-exp"
        | "deepseek-v4.1-flash" => (0.15, 0.003, 0.15, 0.6),
        "deepseek-v4-flash-free" | "deepseek-v4.1-flash-free" => (0., 0., 0., 0.),
        "deepseek-v4.1-flash-fast" => (0.6, 0.012, 0.6, 2.4),
        "deepseek-v4.1-flash-ultra-fast" => (1.2, 0.024, 1.2, 4.8),
        "deepseek-v4-pro" => (0.66, 0.022, 0.66, 1.98),
        _ => return None,
    };
    Some([input, read, write, output, output])
}

pub(super) fn estimate(tokens: [f64; 5], rates: Rates) -> f64 {
    tokens
        .iter()
        .zip(rates)
        .map(|(n, rate)| n * rate)
        .sum::<f64>()
        / 1_000_000.
}

/// Allocate a model's actual total by relative API rates. Unknown models
/// remain unattributed rather than assuming equal rates for all tokens.
pub fn estimated_cost_by_type(model: &StatsModelUsage) -> Option<[f64; 5]> {
    let rates = model.rates.or_else(|| rates(&model.model.id))?;
    let tokens = model.tokens.by_type();
    let weights: [f64; 5] = std::array::from_fn(|i| tokens[i] * rates[i]);
    let total = weights.iter().sum::<f64>();
    (total > 0.).then(|| weights.map(|weight| model.cost * weight / total))
}
