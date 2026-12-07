use super::{Pending, Workspace};
use crate::application::{Command, Provider, Scope};

impl Workspace {
    pub fn load_skills(&mut self, scope: Scope) {
        if scope.provider == Provider::OpenCode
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
        let mut ids = Vec::new();
        let mut mentions = draft
            .match_indices('$')
            .filter_map(|(start, _)| {
                let tail = &draft[start + 1..];
                (tail.starts_with(|c: char| !c.is_whitespace())
                    && (start == 0 || draft[..start].ends_with(char::is_whitespace)))
                .then_some((start, tail))
            })
            .peekable();
        if scope.provider != Provider::OpenCode
            || mentions.peek().is_none()
            || draft.trim_start().starts_with('/')
        {
            return Ok(ids);
        }
        match self.skills.get(scope) {
            Some(Ok(skills)) => {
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
            other => {
                let error = other
                    .and_then(|r| r.as_ref().err())
                    .cloned()
                    .unwrap_or_else(|| {
                        "OpenCode skills are loading. Try sending again in a moment.".into()
                    });
                self.load_skills(scope.clone());
                Err(error)
            }
        }
    }
}
