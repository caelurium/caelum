use super::fences::{FRAME_LANGUAGE, candidate, plan};

#[test]
fn complete_bare_fences_with_mermaid_declarations_render_source_unchanged() {
    let padded = format!(
        "```\r\n{}\r\n  graph LR;   \r\nA --> B\r\n```\r\n",
        " ".repeat(100)
    );
    for source in [
        padded.as_str(),
        "```\nflowchart LR\nA --> B\n```\n",
        "~~~\n\ngraph TD\nA --> B\n~~~\n",
        "````\n  sequenceDiagram\n  A->>B: Hi\n````\n",
        "```\nstateDiagram-v2\n[*] --> Idle\n```\n",
        "```\nstateDiagram\n[*] --> Idle\n```\n",
        "```\nclassDiagram\nclass A\n```\n",
        "```\nflowchart-elk LR\nA --> B\n```\n",
        "```\nerDiagram\nA ||--o{ B : has\n```\n",
        "> ```\r\n>\r\n> flowchart LR\r\n> A --> B\r\n> ```\r\n",
        "- ```\n  flowchart LR\n  A --> B\n  ```\n",
    ] {
        let parsed = plan(source).unwrap_or_else(|| panic!("{source}"));
        assert!(parsed.contains(0), "{source}");
        assert_eq!(parsed.prepare(source.to_owned()), source, "{source}");
    }
}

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
fn bare_declarations_must_open_a_closed_unlabelled_fence() {
    for source in [
        "```\n// flowchart LR\nA --> B\n```\n",
        "```\nA --> B\nflowchart LR\n```\n",
        "```\nflowchartish LR\nA --> B\n```\n",
        "```\nFlowchart LR\nA --> B\n```\n",
        "```\ngraph\nA --> B\n```\n",
        "```\ngraph sideways\nA --> B\n```\n",
        "```\ngraph TDish\nA --> B\n```\n",
        "```\ngraph LR is not a chart\n```\n",
        "```\nclassDiagram is a diagram\n```\n",
        "```\nclassDiagram-v2\nclass A\n```\n",
        "```\nsequenceDiagram; autonumber\n```\n",
        "```,foo\nflowchart LR\nA --> B\n```\n",
        "```merm&#97;id\nflowchart LR\nA --> B\n```\n",
        "```text\nflowchart LR\nA --> B\n```\n",
        "```rust\n// graph TD\nA --> B\n```\n",
        "    ```\n    flowchart LR\n    ```\n",
        "```\nflowchart LR\nA --> B\n",
        "```\nflowchart LR\nA --> B\n    ```\n",
        "````text\n```\nflowchart LR\n```\n````\n",
        "~~~rust\n```\nflowchart LR\n```\n~~~\n",
        "` ```\nflowchart LR\n``` `",
    ] {
        assert!(plan(source).is_none(), "{source}");
    }
}

#[test]
fn decoded_info_never_mislabels_raw_source_or_extends_bare_to_comma_info() {
    for source in [
        "```merm&#97;id\nflowchart LR\nA --> B\n```\n",
        "```,foo\nflowchart LR\nA --> B\n```\n",
    ] {
        assert!(plan(source).is_none(), "{source}");
    }
}

#[test]
fn bare_fence_detection_recovers_after_an_implicit_quote_boundary() {
    let source = "> ```text\n> flowchart LR\n>\noutside\n\n\
                  ```\nsequenceDiagram\nA->>B: Hi\n```\n";
    assert!(candidate(source).is_some());
    let parsed = plan(source).unwrap();
    assert!(!parsed.contains(0));
    assert!(parsed.contains(1));
    assert_eq!(parsed.prepare(source.to_owned()), source);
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
fn display_equations_share_runes_frame_indices_with_diagrams() {
    let source = r"Inline $x$ and `$y$`.

$$x^2$$

> \[y^2\]

```mermaid
graph TD
A --> B
```

```math
z^2
```

```
sequenceDiagram
A->>B: Hi
```";
    let parsed = plan(source).unwrap();
    assert!(parsed.contains(2));
    assert!(parsed.contains(4));
}

#[test]
fn mixed_tagged_and_bare_frames_only_rewrite_explicit_info_words() {
    let source = "```mermaid\nflowchart LR\nA --> B\n```\n\n\
                  ```\nsequenceDiagram\nA->>B: Hi\n```\n\n\
                  ~~~ MeRmAiD title\nstateDiagram-v2\n[*] --> Idle\n~~~\n\n\
                  ```text\nflowchart LR\n```\n\n\
                  ```rust\nfn main() {}\n```\n\n\
                  ```\nerDiagram\nA ||--o{ B : has\n```\n";
    let parsed = plan(source).unwrap();
    for (frame, expected) in [
        (0, true),
        (1, true),
        (2, true),
        (3, false),
        (4, false),
        (5, true),
    ] {
        assert_eq!(parsed.contains(frame), expected, "frame {frame}");
    }
    let changed = parsed.prepare(source.to_owned());
    assert_eq!(
        changed,
        source
            .replace("```mermaid", &format!("```{FRAME_LANGUAGE}"))
            .replace("~~~ MeRmAiD", &format!("~~~ {FRAME_LANGUAGE}"))
    );
    assert!(changed.contains("```\nsequenceDiagram\nA->>B: Hi\n```"));
    assert!(changed.contains("```\nerDiagram\nA ||--o{ B : has\n```"));
    assert_eq!(changed.len(), source.len());
}

#[test]
fn candidate_recognises_bare_declarations_and_keeps_the_last_fence_prefix() {
    let bare = "intro\n\n```\nflowchart LR\nA --> B\n```\n";
    assert_eq!(candidate(bare), Some(bare));
    assert_eq!(candidate(&format!("{bare}Next paragraph…")), Some(bare));

    let opener = "```\n";
    assert!(candidate(opener).is_none());
    assert!(candidate(&format!("{opener}flowch")).is_none());
    assert_eq!(candidate(&format!("{opener}flowchart LR\n")), Some(opener));
    assert_eq!(
        candidate(&format!("{opener}flowchart LR\nA --> B\n")),
        Some(opener)
    );
    assert!(plan(&format!("{opener}flowchart LR\nA --> B\n")).is_none());

    assert!(candidate("> ~~~\n> sequenceDiagram\n> A->>B: Hi\n> ~~~\n").is_some());
    assert!(candidate("- ```\n  graph TD\n  A --> B\n  ```\n").is_some());

    for source in [
        "ordinary paragraph with Mermaid in it",
        "```rust\n// mermaid\n```\n",
        "~~~mermaidish\nexample\n~~~\n",
        "```\nfn main() {}\n```\n",
        "```text\nflowchart LR\n```\n",
        "```rust\n/// graph TD\n```\n",
        "```\ngraph LR is not a chart\n```\n",
        "```\nclassDiagram is a diagram\n```\n",
        "```,foo\nflowchart LR\n```\n",
        "```merm&#97;id\nflowchart LR\n```\n",
        "    ```\n    flowchart LR\n    ```\n",
    ] {
        assert!(candidate(source).is_none(), "{source}");
    }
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
