use super::{CodexConnection, CodexError, CodexProvider};
use crate::{opencode::Skill, projects::Project};
use serde_json::{json, Value};
use std::collections::HashSet;

impl CodexProvider {
    pub(crate) fn skills(&self, path: &str) -> Result<Vec<Skill>, CodexError> {
        let project = self.project(path)?;
        Ok(self
            .connection(&project)?
            .skill_catalog(&project)?
            .into_iter()
            .map(|(skill, _)| skill)
            .collect())
    }
}

impl CodexConnection {
    fn skill_catalog(&self, project: &Project) -> Result<Vec<(Skill, String)>, CodexError> {
        let response = self.request("skills/list", json!({"cwds": [project.path()]}))?;
        let entries = response["data"]
            .as_array()
            .ok_or_else(|| CodexError::Protocol("skills/list has no data array".into()))?;
        let mut seen = HashSet::new();
        let mut skills = Vec::new();
        for entry in entries
            .iter()
            .filter(|e| e["cwd"].as_str().is_some_and(|p| project.matches(p)))
        {
            let items = entry["skills"]
                .as_array()
                .ok_or_else(|| CodexError::Protocol("skills/list has no skills array".into()))?;
            for item in items.iter().filter(|s| s["enabled"] == true) {
                let (Some(id), Some(path)) = (item["name"].as_str(), item["path"].as_str()) else {
                    continue;
                };
                if id.trim().is_empty() || path.is_empty() || !seen.insert(id) {
                    continue;
                }
                let interface = &item["interface"];
                let description = [
                    &interface["shortDescription"],
                    &item["shortDescription"],
                    &item["description"],
                ]
                .into_iter()
                .filter_map(Value::as_str)
                .find(|s| !s.is_empty())
                .unwrap_or_default();
                skills.push((
                    Skill {
                        id: id.into(),
                        name: interface["displayName"].as_str().unwrap_or(id).into(),
                        description: description.into(),
                    },
                    path.into(),
                ));
            }
        }
        Ok(skills)
    }

    // Resolve names on the owning server. Paths can change while a prompt is queued
    // and must never be taken from another checkout or the desktop's filesystem.
    pub(super) fn skill_inputs(
        &self,
        project: &Project,
        ids: &[String],
    ) -> Result<Vec<Value>, CodexError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let catalog = self.skill_catalog(project)?;
        ids.iter()
            .map(|id| {
                let (_, path) = catalog
                    .iter()
                    .find(|(skill, _)| &skill.id == id)
                    .ok_or_else(|| {
                        CodexError::Protocol(format!("Codex skill ${id} is no longer available."))
                    })?;
                Ok(json!({"type": "skill", "name": id, "path": path}))
            })
            .collect()
    }
}
