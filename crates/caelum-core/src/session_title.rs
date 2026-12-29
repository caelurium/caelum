const MAX_EXCERPT_CHARS: usize = 3_600;
const MAX_TITLE_CHARS: usize = 80;

pub(crate) fn excerpt(newest_first: impl Iterator<Item = String>) -> Option<String> {
    let mut lines = Vec::new();
    let mut total = 0;
    for line in newest_first {
        let len = line.chars().count() + 1;
        if total > 0 && total + len > MAX_EXCERPT_CHARS {
            break;
        }
        total += len;
        lines.push(line);
    }
    lines.reverse();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(crate) fn prompt(excerpt: &str) -> String {
    format!(
        "Generate a concise, descriptive session title (3 to 7 words, no quotes, no trailing punctuation, no markdown, single line) that captures the current topic of this conversation. Reply with ONLY the title.\n\nConversation:\n{excerpt}"
    )
}

pub(crate) fn sanitize(raw: &str, suffixes: &[char]) -> Option<String> {
    let line = raw.lines().map(str::trim).find(|line| !line.is_empty())?;
    let stripped = line
        .trim_start_matches(['#', '-', '*', ' '])
        .trim_start_matches("Title:")
        .trim_start_matches("title:")
        .trim()
        .trim_matches(['"', '\'', '`'])
        .trim();
    let collapsed = stripped
        .split(|ch: char| ch.is_control() || ch.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned = collapsed.trim_end_matches(suffixes).trim();
    let truncated: String = cleaned.chars().take(MAX_TITLE_CHARS).collect();
    let title = truncated.trim();
    (!title.is_empty()).then(|| title.to_owned())
}
