use super::pricing;
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Meter {
    pub input: u64,
    pub output: u64,
    pub read: u64,
    pub write: u64,
    pub reasoning: u64,
    // Local accounting defaults missing buckets to zero. Only export a
    // breakdown when all contributions explicitly reported its components.
    pub input_split: bool,
    pub output_split: bool,
    pub cost: Option<f64>,
    pub estimated_cost: bool,
    pub unpriced_steps: u64,
}

impl Meter {
    pub(super) fn visible(input: usize, output: usize) -> Self {
        Self {
            input: input.div_ceil(4) as u64,
            output: output.div_ceil(4) as u64,
            ..Default::default()
        }
    }
    /// Provider totals include cached input and reasoning output; the chart uses disjoint buckets.
    pub(super) fn inclusive(v: &Value) -> Option<Self> {
        let input = v["inputTokens"].as_u64()?;
        let output = v["outputTokens"].as_u64()?;
        let read = v["cachedInputTokens"]
            .as_u64()
            .or(v["cachedReadTokens"].as_u64());
        let write = v["cachedWriteTokens"].as_u64();
        let reasoning = v["reasoningOutputTokens"]
            .as_u64()
            .or(v["thoughtTokens"].as_u64());
        let input_split = read
            .zip(write)
            .and_then(|(r, w)| r.checked_add(w))
            .is_some_and(|cached| cached <= input);
        let output_split = reasoning.is_some_and(|n| n <= output);
        let (read, write, reasoning) = (
            read.unwrap_or(0),
            write.unwrap_or(0),
            reasoning.unwrap_or(0),
        );
        Some(Self {
            input_split,
            output_split,
            input: input.saturating_sub(read).saturating_sub(write),
            output: output.saturating_sub(reasoning),
            read,
            write,
            reasoning,
            cost: usd(&v["cost"]),
            ..Default::default()
        })
    }
    pub(super) fn step(v: &Value) -> Option<Self> {
        let t = &v["tokens"];
        let read = t["cache"]["read"].as_u64();
        let write = t["cache"]["write"].as_u64();
        let reasoning = t["reasoning"].as_u64();
        Some(Self {
            input: t["input"].as_u64()?,
            output: t["output"].as_u64()?,
            input_split: read.is_some() && write.is_some(),
            output_split: reasoning.is_some(),
            read: read.unwrap_or(0),
            write: write.unwrap_or(0),
            reasoning: reasoning.unwrap_or(0),
            cost: usd(&v["cost"]),
            ..Default::default()
        })
    }
    pub(super) fn add(&mut self, m: &Self) {
        self.input_split &= m.input_split;
        self.output_split &= m.output_split;
        self.input = self.input.saturating_add(m.input);
        self.output = self.output.saturating_add(m.output);
        self.read = self.read.saturating_add(m.read);
        self.write = self.write.saturating_add(m.write);
        self.reasoning = self.reasoning.saturating_add(m.reasoning);
        self.estimated_cost |= m.estimated_cost;
        self.unpriced_steps = self.unpriced_steps.saturating_add(m.unpriced_steps);
        self.cost = match (self.cost, m.cost) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
    }
    pub(super) fn price(&self, model: &str) -> Option<f64> {
        let tokens = [
            self.input,
            self.read,
            self.write,
            self.reasoning,
            self.output,
        ];
        Some(pricing::estimate(
            tokens.map(|n| n as f64),
            pricing::rates(model)?,
        ))
    }
}

fn usd(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| {
            (v["currency"] == "USD")
                .then(|| v["amount"].as_f64())
                .flatten()
        })
        .filter(|n| n.is_finite() && *n >= 0.)
}
