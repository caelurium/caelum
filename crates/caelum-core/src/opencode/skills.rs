use super::{OpenCodeError, OpenCodeProvider};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

impl OpenCodeProvider {
    pub(crate) fn skills(&self, path: impl AsRef<Path>) -> Result<Vec<Skill>, OpenCodeError> {
        let project = self.project(path)?;
        let server = self.server(&project)?;
        let query = [(
            "location[directory]",
            project.path().to_string_lossy().into_owned(),
        )];
        let mut response = match server.request_json(Method::GET, "/api/skill", &query, None) {
            // Older servers without a catalog can still receive ordinary dollar-prefixed text.
            Err(OpenCodeError::HttpStatus { status: 404, .. }) => return Ok(Vec::new()),
            result => result?,
        };
        let data = response.get_mut("data").ok_or_else(|| {
            OpenCodeError::Protocol("OpenCode skill catalog has no data array".into())
        })?;
        serde_json::from_value(data.take())
            .map_err(|e| OpenCodeError::Protocol(format!("Invalid OpenCode skill catalog: {e}")))
    }
}
