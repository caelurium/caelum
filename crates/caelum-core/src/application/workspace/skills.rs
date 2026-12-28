use super::{Pending, Workspace};
use crate::application::{Command, Provider, Scope};

impl Workspace {
    pub fn load_skills(&mut self, scope: Scope) {
        if scope.provider.supports_skills()
            && scope.provider_available()
            && !self
                .pending
                .values()
                .any(|p| matches!(p, Pending::Skills(owner) if owner == &scope))
        {
            self.request(Command::Skills(scope.clone()), Pending::Skills(scope));
        }
    }

    pub(super) fn resolve_skills(
        &mut self,
        scope: &Scope,
        draft: &str,
    ) -> Result<Vec<String>, String> {
        if !scope.provider.supports_skills() {
            return Ok(Vec::new());
        }
        let mut mentions = crate::application::skill_mentions(draft)
            .filter(|(_, tail)| tail.starts_with(|c: char| !c.is_whitespace()))
            .peekable();
        if mentions.peek().is_none() {
            return Ok(Vec::new());
        }
        match self.skills.get(scope) {
            Some(Ok(skills)) => {
                let mut ids = Vec::new();
                let mut end = 0;
                for (start, tail) in mentions {
                    if start < end {
                        continue;
                    }
                    // IDs come from paths and may contain spaces. Prefer the longest full ID.
                    let matched = skills
                        .iter()
                        .filter(|skill| {
                            tail.strip_prefix(&skill.id).is_some_and(|rest| {
                                rest.is_empty() || rest.starts_with(char::is_whitespace)
                            })
                        })
                        .max_by_key(|skill| skill.id.len());
                    let Some(skill) = matched else { continue };
                    end = start + 1 + skill.id.len();
                    if !ids.contains(&skill.id) {
                        ids.push(skill.id.clone());
                    }
                }
                Ok(ids)
            }
            // Codex can also resolve plain $mentions. Don't block ordinary
            // dollar-prefixed text on discovery when no picker was used.
            _ if scope.provider == Provider::Codex => Ok(Vec::new()),
            other => {
                let error = other
                    .and_then(|r| r.as_ref().err())
                    .cloned()
                    .unwrap_or_else(|| {
                        format!(
                            "{} skills are loading. Try sending again in a moment.",
                            scope.provider.name()
                        )
                    });
                self.load_skills(scope.clone());
                Err(error)
            }
        }
    }
}

/// ACP expands leading slash skills, not literal `$` mentions. Do this before
/// recording the optimistic message so replay can match the actual prompt.
pub(super) fn acp_prompt(draft: String, skills: &[String]) -> String {
    if skills.is_empty() {
        return draft;
    }
    let mut body = String::new();
    let mut last = 0;
    for (start, tail) in crate::application::skill_mentions(&draft) {
        if let Some(id) = skills.iter().find(|id| {
            tail.strip_prefix(id.as_str())
                .is_some_and(|s| s.is_empty() || s.starts_with(char::is_whitespace))
        }) {
            body.push_str(&draft[last..start]);
            last = start + id.len() + 1;
        }
    }
    body.push_str(&draft[last..]);
    let prefix = format!("/{}", skills.join(" /"));
    if body.trim().is_empty() {
        prefix
    } else {
        format!("{prefix} {}", body.trim())
    }
}
