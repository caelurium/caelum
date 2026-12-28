use std::sync::{atomic::Ordering, Arc};

use caelum_protocol::QuestionPrompt;
use serde_json::{json, Value};

use super::{AcpConnection, PROVIDER_NAME};
use crate::questions::{Answer, QuestionBroker};

struct AnswerField {
    key: String,
    title: String,
}

pub(super) fn is_ask_question(update: &Value) -> bool {
    update["name"].as_str() == Some("ask_question")
}

pub(super) fn register_from_update(
    questions: &QuestionBroker,
    connection: &Arc<AcpConnection>,
    project: &str,
    session_id: &str,
    update: &Value,
) {
    let Some((prompt, fields)) = parse_question_prompt(project, session_id, update) else {
        return;
    };
    let connection = Arc::downgrade(connection);
    let project = project.to_owned();
    let session_id = session_id.to_owned();
    let reply = Arc::new(move |answer: Option<Answer>| {
        let Some(answer) = answer else {
            return Ok(());
        };
        let Some(connection) = connection
            .upgrade()
            .filter(|c| c.alive.load(Ordering::Acquire))
        else {
            return Err("Antigravity disconnected before the answer could be sent".into());
        };
        let text = format_answer(&fields, &answer);
        if text.trim().is_empty() {
            return Err("Answer before submitting".into());
        }
        connection
            .send_prompt(
                &project,
                &session_id,
                vec![json!({"type": "text", "text": text})],
            )
            .map_err(|error| error.to_string())
    });
    let _ = questions.insert(prompt, reply);
}

fn parse_question_prompt(
    project_path: &str,
    session_id: &str,
    update: &Value,
) -> Option<(QuestionPrompt, Vec<AnswerField>)> {
    if !is_ask_question(update) {
        return None;
    }
    let request_id = update["toolCallId"].as_str().filter(|id| !id.is_empty())?;
    let input = if !update["rawInput"].is_null() {
        &update["rawInput"]
    } else {
        &update["args"]
    };
    let raw_questions = input["questions"].as_array()?;
    let mut fields = Vec::with_capacity(raw_questions.len());
    let mut answers = Vec::with_capacity(raw_questions.len());

    for (index, item) in raw_questions.iter().enumerate() {
        let question = item["question"].as_str()?.trim();
        if question.is_empty() {
            continue;
        }
        let multi = item["is_multi_select"].as_bool().unwrap_or(false);
        let options: Vec<Value> = item["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                let label = option.as_str()?.trim();
                (!label.is_empty()).then(|| json!({ "value": label, "label": label }))
            })
            .collect();
        let key = format!("q{index}");
        fields.push(json!({
            "key": key,
            "type": if multi { "multiselect" } else { "string" },
            "title": question,
            "required": true,
            "custom": true,
            "options": options,
        }));
        answers.push(AnswerField {
            key,
            title: question.to_owned(),
        });
    }

    if fields.is_empty() {
        return None;
    }

    Some((
        QuestionPrompt {
            provider: PROVIDER_NAME.into(),
            project_path: project_path.to_owned(),
            session_id: session_id.to_owned(),
            request_id: request_id.to_owned(),
            title: if fields.len() == 1 {
                "Question".into()
            } else {
                "Questions".into()
            },
            fields,
        },
        answers,
    ))
}

fn format_answer(fields: &[AnswerField], answer: &Answer) -> String {
    let mut lines = Vec::new();
    for AnswerField { key, title } in fields {
        let Some(value) = answer.get(key) else {
            continue;
        };
        let formatted = match value {
            Value::String(text) => text.trim().to_owned(),
            Value::Array(items) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
            other => other.to_string(),
        };
        if formatted.is_empty() {
            continue;
        }
        if fields.len() == 1 {
            lines.push(formatted);
        } else {
            lines.push(format!("{title}: {formatted}"));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{format_answer, parse_question_prompt};

    #[test]
    fn parses_single_and_multi_select_questions_with_custom_input_enabled() {
        let update = json!({
            "toolCallId": "call_1",
            "name": "ask_question",
            "status": "pending",
            "rawInput": {
                "questions": [
                    {
                        "question": "Which color do you prefer?",
                        "options": ["Red", "Blue"],
                        "is_multi_select": false
                    },
                    {
                        "question": "Which checks should run?",
                        "options": ["Lint", "Tests"],
                        "is_multi_select": true
                    }
                ]
            }
        });
        let (prompt, fields) = parse_question_prompt("/project", "s1", &update).unwrap();
        assert_eq!(prompt.provider, "antigravity");
        assert_eq!(prompt.request_id, "call_1");
        assert_eq!(prompt.title, "Questions");
        assert_eq!(prompt.fields.len(), 2);
        assert_eq!(prompt.fields[0]["type"], "string");
        assert_eq!(prompt.fields[0]["custom"], true);
        assert_eq!(prompt.fields[1]["type"], "multiselect");
        assert_eq!(prompt.fields[1]["custom"], true);

        let answer = json!({
            "q0": "Blue",
            "q1": ["Lint", "Tests"]
        })
        .as_object()
        .unwrap()
        .clone();
        assert_eq!(
            format_answer(&fields, &answer),
            "Which color do you prefer?: Blue\nWhich checks should run?: Lint, Tests"
        );
    }

    #[test]
    fn formats_single_question_answer_without_prefix() {
        let update = json!({
            "toolCallId": "call_2",
            "name": "ask_question",
            "status": "pending",
            "args": {
                "questions": [
                    {
                        "question": "Continue?",
                        "options": ["Yes", "No"],
                        "is_multi_select": false
                    }
                ]
            }
        });
        let (prompt, fields) = parse_question_prompt("/project", "s1", &update).unwrap();
        assert_eq!(prompt.title, "Question");
        let answer = json!({ "q0": "Yes" }).as_object().unwrap().clone();
        assert_eq!(format_answer(&fields, &answer), "Yes");
    }
}
