use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderChoice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelServiceTier {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

impl ModelServiceTier {
    pub fn is_fast(&self) -> bool {
        matches!(self.id.as_str(), "fast" | "priority") || self.name.eq_ignore_ascii_case("Fast")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelChoice {
    pub id: String,
    pub name: String,
    /// The service supplying this model, which may differ from its original vendor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    pub efforts: Vec<ProviderChoice>,
    pub default_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub service_tiers: Vec<ModelServiceTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_service_tier: Option<String>,
}

impl ProviderModelChoice {
    /// Resolve a saved or configured tier against this model's current catalogue.
    /// Codex accepts "fast" in config but may advertise it as "priority".
    pub fn service_tier_id(&self, id: &str) -> Option<&str> {
        if id == "default" && !self.service_tiers.is_empty() {
            return Some("default");
        }
        self.service_tiers
            .iter()
            .find(|t| t.id == id || (matches!(id, "fast" | "priority") && t.is_fast()))
            .map(|t| t.id.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentChoice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// Choices reported by the installed provider, rather than hard-coded UI options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderChoices {
    pub models: Vec<ProviderModelChoice>,
    pub agents: Vec<ProviderChoice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<SubagentChoice>,
    pub default_model: Option<String>,
}
