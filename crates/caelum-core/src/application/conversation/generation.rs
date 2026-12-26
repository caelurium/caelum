use super::Conversation;

impl Conversation {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn rows_generation(&self) -> u64 {
        self.rows_generation
    }

    pub(super) fn touch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    pub(super) fn touch_rows(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.rows_generation = self.rows_generation.wrapping_add(1);
    }

    pub(super) fn is_pure_delta(method: &str) -> bool {
        matches!(
            method,
            "item/agentMessage/delta"
                | "item/plan/delta"
                | "item/commandExecution/outputDelta"
                | "item/fileChange/outputDelta"
                | "item/reasoning/textDelta"
                | "item/reasoning/summaryTextDelta"
                | "agent_message_chunk"
                | "agent_thought_chunk"
        )
    }

    pub(super) fn clears_retry(method: &str, data: &serde_json::Value) -> bool {
        method.ends_with("delta")
            || method.ends_with("Delta")
            || method.ends_with(".started")
            || matches!(
                method,
                "item/started"
                    | "turn/started"
                    | "antigravity/turnStarted"
                    | "agent_message_chunk"
                    | "agent_thought_chunk"
            )
            || (method == "session.status" && data["status"]["type"] == "busy")
    }
}
