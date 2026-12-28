use super::{
    protocol, AcpConnection, AntigravityError, ProviderChoices, SessionOptionState, Worker,
};
use serde_json::{json, Value};

impl Worker {
    pub(super) fn configure(&mut self, result: &Value) {
        self.mode_config = if result["modes"]["availableModes"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            None
        } else {
            protocol::mode_option(result)
                .and_then(|o| o["id"].as_str())
                .map(str::to_owned)
        };
    }

    pub(super) fn restore_options(
        &self,
        connection: &AcpConnection,
        id: &str,
        current: &mut SessionOptionState,
        saved: &SessionOptionState,
        choices: &ProviderChoices,
    ) -> Result<(), AntigravityError> {
        // Account and policy changes can remove models, efforts or modes.
        let model = choices
            .models
            .iter()
            .find(|m| Some(&m.id) == saved.model.as_ref());
        let effort = saved
            .effort
            .as_deref()
            .filter(|e| model.is_some_and(|m| m.efforts.iter().any(|option| option.id == *e)));
        let mode = saved
            .agent
            .as_deref()
            .filter(|id| choices.agents.iter().any(|a| a.id == *id));
        self.apply_options(
            connection,
            id,
            current,
            (model.map(|m| m.id.as_str()), effort, mode),
        )
    }

    pub(super) fn apply_options(
        &self,
        connection: &AcpConnection,
        id: &str,
        current: &mut SessionOptionState,
        (model, effort, mode): (Option<&str>, Option<&str>, Option<&str>),
    ) -> Result<(), AntigravityError> {
        for (key, value) in [("model", model), ("thought_level", effort)] {
            let Some(value) = value.filter(|v| !v.is_empty()) else {
                continue;
            };
            let field = if key == "model" {
                &mut current.model
            } else {
                &mut current.effort
            };
            if field.as_deref() != Some(value) {
                let response = connection.request(
                    "session/set_config_option",
                    json!({"sessionId": id, "configId": key, "value": value}),
                )?;
                *field = Some(value.into());
                protocol::update_options(current, &response);
            }
        }
        if let Some(mode) = mode.filter(|v| !v.is_empty() && current.agent.as_deref() != Some(v)) {
            let response = if let Some(config) = &self.mode_config {
                connection.request(
                    "session/set_config_option",
                    json!({"sessionId":id, "configId":config, "value":mode}),
                )?
            } else {
                connection.request("session/set_mode", json!({"sessionId":id, "modeId":mode}))?
            };
            current.agent = Some(mode.into());
            protocol::update_options(current, &response);
        }
        Ok(())
    }
}
