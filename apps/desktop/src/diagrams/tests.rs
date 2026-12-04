use super::fences::{FRAME_LANGUAGE, candidate, plan};

#[test]
fn only_explicitly_closed_mermaid_fences_are_adapted() {
    for source in [
        "```mermaid\nflowchart LR\nA --> B",
        "````mermaid\nflowchart LR\nA --> B\n```",
        "~~~mermaid\nflowchart LR\nA --> B\n```",
        "```mermaid\nflowchart LR\nA --> B\n    ```",
        "> ```mermaid\n> flowchart LR\n\noutside",
        "` ```mermaid `",
        "    ```mermaid\n    flowchart LR\n    ```",
        "```text\n~~~mermaid\nflowchart LR\n~~~\n```",
        "```mermaidish\nflowchart LR\n```",
    ] {
        assert!(plan(source).is_none(), "{source}");
    }
}

#[test]
fn adapting_preserves_nested_markdown_source_offsets_and_non_diagram_fences() {
    let source = "```diff\n-a\n+b\n```\n\n```cae-mmd\ntext\n```\n\n\
                  > ~~~ MeRmAiD title\r\n> flowchart LR\r\n> A --> B\r\n> ~~~~\r\n\n\
                  - ```mermaid\n  sequenceDiagram\n  A->>B: Hi\n  ```\n\n\
                  **Next**: ```mermaid is an info word```.";
    let parsed = plan(source).unwrap();
    assert!(!parsed.contains(0));
    assert!(parsed.contains(1));
    assert!(parsed.contains(2));
    assert!(!parsed.contains(3));
    let changed = parsed.prepare(source.to_owned());
    assert_eq!(
        changed,
        source
            .replace("MeRmAiD title", &format!("{FRAME_LANGUAGE} title"))
            .replace("- ```mermaid", &format!("- ```{FRAME_LANGUAGE}"))
    );
    assert_eq!(changed.len(), source.len());
}

#[test]
fn streaming_prose_does_not_change_the_completed_fence_cache_key() {
    let closed = "café\n\n``` MERMAID\nflowchart LR\nA --> B\n```\n";
    assert_eq!(candidate(closed), Some(closed));
    assert_eq!(candidate(&format!("{closed}Next paragraph…")), Some(closed));
    let open = "```mermaid\n";
    assert_eq!(candidate(&format!("{open}flowchart LR\n")), Some(open));
    assert!(plan(open).is_none());
    assert!(candidate("ordinary paragraph with Mermaid in it").is_none());
    assert!(candidate("```rust\n// mermaid\n```").is_none());
    assert!(candidate("~~~mermaidish\nexample\n~~~").is_none());
}

#[test]
fn a_later_open_diagram_stays_code_without_demoting_the_first() {
    let text = "```mermaid\nflowchart LR\nA --> B\n```\n\n```mermaid\nsequenceDiagram\n";
    let plan = plan(candidate(text).unwrap()).unwrap();
    assert_eq!(
        plan.prepare(text.to_owned()),
        text.replacen("mermaid", FRAME_LANGUAGE, 1)
    );
}
