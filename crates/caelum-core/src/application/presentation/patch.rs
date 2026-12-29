//! Write provider changes into one buffer, in provider order.
use serde_json::Value;
use std::fmt::Write;

pub(super) fn patch_text(input: &Value) -> String {
    let mut patch = String::new();
    append_change(&mut patch, input);
    patch
}

fn append_change(out: &mut String, input: &Value) {
    let text = input
        .as_str()
        .or_else(|| input["patch"].as_str())
        .or_else(|| input["patchText"].as_str());
    if let Some(text) = text {
        if !text.is_empty() {
            separate(out);
            out.push_str(text);
        }
    } else if let Some(diff) = input["diff"].as_str().filter(|s| !s.trim().is_empty()) {
        separate(out);
        append_scoped(out, input["path"].as_str(), diff);
    } else if let Some(old) = input["oldString"]
        .as_str()
        .or_else(|| input["old_string"].as_str())
    {
        let new = input["newString"]
            .as_str()
            .or_else(|| input["new_string"].as_str())
            .unwrap_or_default();
        if !old.is_empty() || !new.is_empty() {
            separate(out);
            append_fragment(out, old, new);
        }
    } else if let Some(values) = input.as_array().or_else(|| input["changes"].as_array()) {
        for value in values {
            append_change(out, value);
        }
    }
}

fn separate(out: &mut String) {
    if !out.is_empty() {
        out.push('\n');
    }
}

fn append_fragment(out: &mut String, old: &str, new: &str) {
    out.reserve(old.len() + new.len());
    for (sign, text) in [('-', old), ('+', new)] {
        for line in text.lines() {
            out.push(sign);
            out.push_str(line);
            out.push('\n');
        }
    }
}

pub(super) fn fragment_patch(old: &str, new: &str) -> String {
    let mut out = String::new();
    append_fragment(&mut out, old, new);
    out
}

pub(super) fn scoped_patch(path: Option<&str>, patch: &str) -> String {
    let mut out = String::new();
    append_scoped(&mut out, path, patch);
    out
}

fn append_scoped(out: &mut String, path: Option<&str>, patch: &str) {
    if let Some(path) = path.filter(|p| !p.trim().is_empty() && !has_header(patch)) {
        out.reserve(14 + path.len() * 2 + patch.len());
        write!(out, "--- a/{path}\n+++ b/{path}\n").unwrap();
    }
    out.push_str(patch);
}

// Inspect the preamble, not the changed text: either can contain `*** `.
fn has_header(patch: &str) -> bool {
    let mut lines = patch
        .lines()
        .take_while(|line| !line.starts_with("@@"))
        .peekable();
    while let Some(line) = lines.next() {
        if line.starts_with("*** ")
            || (line.starts_with("--- ") && lines.peek().is_some_and(|l| l.starts_with("+++ ")))
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::patch_text;
    use serde_json::json;

    #[test]
    fn fragments_keep_line_endings_and_separate_only_nonempty_changes() {
        let changes = json!([
            {"oldString":"first\r\nsecond\n","newString":"é"},
            {"old_string":""},
            {"changes":[{}, {"diff":"  "}, {"patchText":"raw\n"}, "", {"patch":"last"}]},
            []
        ]);
        assert_eq!(patch_text(&changes), "-first\n-second\n+é\n\nraw\n\nlast");
    }
}
