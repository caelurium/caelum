use super::*;
use crate::application::swarm::MailRead;

impl OpenCodeProvider {
    pub(crate) fn inspect_worker_mail(
        &self,
        child: &SessionKey,
        parent: &str,
        role: Role,
        id: &str,
    ) -> Result<MailRead, OpenCodeError> {
        let server = self.verify_swarm_worker(child, parent, role)?;
        let session = format!("/api/session/{}", child.id);
        let mut cursor = None;
        let mut end = None;
        let mut reply = String::new();
        let mut answers = Vec::new();
        for _ in 0..4 {
            let position = cursor
                .take()
                .map_or_else(|| ("order", "desc".to_owned()), |s| ("cursor", s));
            let page = server.request_json(
                Method::GET,
                &format!("{session}/message"),
                &[("limit", "50".into()), position],
                None,
            )?;
            let rows = page["data"]
                .as_array()
                .ok_or_else(|| OpenCodeError::Protocol("Invalid worker mail history".into()))?;
            for m in rows {
                match m["type"].as_str() {
                    Some("user") if m["id"] == id => {
                        return Ok(match end {
                            Some(succeeded) => MailRead::Finished {
                                succeeded,
                                reply,
                                answers,
                            },
                            None => MailRead::Accepted,
                        });
                    }
                    Some("user") => {
                        end = None;
                        reply.clear();
                        answers.clear();
                    }
                    Some("idle") if end.is_none() => {
                        end = match m["outcome"].as_str() {
                            Some("succeeded") => Some(true),
                            Some("failed" | "interrupted") => Some(false),
                            _ => None,
                        };
                    }
                    Some("assistant") => {
                        if end.is_none()
                            && matches!(m["finish"].as_str(), Some("stop" | "end_turn"))
                        {
                            end = Some(true);
                        }
                        let final_text = reply.is_empty();
                        for text in m["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|p| p["type"] == "text")
                            .filter_map(|p| p["text"].as_str())
                        {
                            if final_text {
                                reply.extend(
                                    text.chars()
                                        .take(1600usize.saturating_sub(reply.chars().count())),
                                );
                            }
                            answers.extend(
                                text.lines()
                                    .map(str::trim)
                                    .filter(|l| l.starts_with("NOTE #") && l.len() <= 640)
                                    .take(24usize.saturating_sub(answers.len()))
                                    .map(str::to_owned),
                            );
                        }
                    }
                    _ => {}
                }
            }
            cursor = page["cursor"]["next"].as_str().map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        let inbox = server.request_json(Method::GET, &format!("{session}/inbox"), &[], None)?;
        Ok(
            if inbox["data"]
                .as_array()
                .is_some_and(|items| items.iter().any(|m| m["id"] == id))
            {
                MailRead::Accepted
            } else {
                MailRead::Unknown
            },
        )
    }
}
