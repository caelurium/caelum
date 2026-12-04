use super::*;

const FLOWCHART: &str = r#"flowchart TD
  A[Start] --> B{Ready?}
  B -->|Yes| C[Ship]
  B -->|No| D[Wait]
  subgraph Work
    C --> E[(Cache)]
  end
"#;

const SEQUENCE: &str = r#"sequenceDiagram
  participant U as User
  participant S as Server
  U->>S: request
  alt ok
    S-->>U: response
  else error
    S-->>U: failure
  end
"#;

const STATE: &str = r#"stateDiagram-v2
  [*] --> Idle
  Idle --> Running: start
  state Running {
    [*] --> Busy
    Busy --> [*]
  }
  Running --> [*]
"#;

const CLASS: &str = r#"classDiagram
  class Animal {
    +String name
    +speak() void
  }
  Animal <|-- Dog
"#;

const ER: &str = r#"erDiagram
  CUSTOMER ||--o{ ORDER : places
  ORDER {
    string id PK
    string customer_id FK
  }
"#;

fn palette(dark: bool) -> Palette {
    Palette::from_kit(&rune_kit::Kit::neutral(dark))
}

fn color(value: u32) -> Color {
    let [r, g, b, a] = value.to_be_bytes();
    let channel = |value: u8| rune::color::srgb_decode(f32::from(value) / 255.0);
    Color {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: f32::from(a) / 255.0,
    }
}

fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (color(a).luminance(), color(b).luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn count_color(rgba: &[u8], value: u32) -> usize {
    let [r, g, b, a] = value.to_be_bytes();
    rgba.chunks_exact(4)
        .filter(|pixel| {
            pixel[3] >= 250
                && pixel[0].abs_diff(r) <= 2
                && pixel[1].abs_diff(g) <= 2
                && pixel[2].abs_diff(b) <= 2
                && pixel[3].abs_diff(a) <= 2
        })
        .count()
}

fn assert_drawn(name: &str, source: &str, dark: bool) {
    let image = render(source, palette(dark))
        .unwrap_or_else(|| panic!("{name} should render (dark={dark})"));
    assert!(image.is_ready(), "image should be decoded before returning");
    assert!(image.error().is_none(), "{:?}", image.error());
    let (width, height, rgba) = image.to_rgba().expect("decoded RGBA");
    assert!(width >= 200 && height >= 100, "{width}×{height}");
    assert_eq!(rgba.len(), width as usize * height as usize * 4);

    let background = &rgba[..4];
    let visible = rgba
        .chunks_exact(4)
        .filter(|pixel| {
            pixel
                .iter()
                .zip(background)
                .any(|(a, b)| a.abs_diff(*b) > 8)
        })
        .count();
    assert!(
        visible > 500,
        "{source:?}: only {visible} non-background pixels"
    );
}

#[test]
fn renders_issue_categories_in_both_themes() {
    for (name, source) in [
        ("flowchart", FLOWCHART),
        ("sequence", SEQUENCE),
        ("state", STATE),
        ("class", CLASS),
        ("er", ER),
    ] {
        for dark in [false, true] {
            assert_drawn(name, source, dark);
        }
    }
}

#[test]
fn raster_is_twice_the_logical_size() {
    let paint = palette(true);
    let (diagram, _) = mermaid_svg::parse_with_meta(FLOWCHART).expect("parsed diagram");
    let svg = mermaid_svg::render_diagram_with(&diagram, &theme(paint)).expect("SVG");
    let tree = usvg::Tree::from_str(&svg, &options(paint)).expect("SVG tree");
    let logical = logical_size(&tree).expect("logical size");
    let image = render(FLOWCHART, paint).expect("render");
    let [width, height] = image.size().expect("decoded size");
    assert_eq!(width, (logical[0] * RASTER_SCALE).round() as u32);
    assert_eq!(height, (logical[1] * RASTER_SCALE).round() as u32);
}

#[test]
fn dark_graph_labels_and_node_fills_are_visible() {
    let paint = palette(true);
    for (name, source) in [("state", STATE), ("class", CLASS), ("er", ER)] {
        let image = render(source, paint).unwrap_or_else(|| panic!("{name} should render"));
        let (_, _, rgba) = image.to_rgba().expect("decoded RGBA");
        let text = count_color(&rgba, paint.text);
        let fill = count_color(&rgba, paint.node_fill);
        assert!(text > 100, "{name}: only {text} text pixels");
        assert!(fill > 1_000, "{name}: only {fill} node-fill pixels");
    }
}

#[test]
fn representative_state_and_class_variants_render() {
    let state = r#"stateDiagram-v2
  state Choice <<choice>>
  [*] --> Choice
  state Split {
    [*] --> Left
    --
    [*] --> Right
  }
  Choice --> Split
"#;
    assert_drawn("state variants", state, true);

    let class = r#"classDiagram
  class Service {
    <<interface>>
    +run() void
  }
  class Impl
  Service <|.. Impl : implements
"#;
    assert_drawn("class variants", class, false);
}

#[test]
fn render_is_safe_on_a_background_thread() {
    let handle = std::thread::spawn(|| render(FLOWCHART, palette(false)));
    let image = handle.join().expect("worker did not panic").expect("image");
    assert!(image.is_ready());
}

#[test]
fn palette_tracks_theme_tokens_with_readable_contrast() {
    for dark in [false, true] {
        let kit = rune_kit::Kit::neutral(dark);
        let palette = Palette::from_kit(&kit);
        assert_eq!(palette.dark, dark);
        assert!(
            contrast(palette.text, palette.surface) >= 4.5,
            "text on surface: {:.2}",
            contrast(palette.text, palette.surface)
        );
        assert!(
            contrast(palette.text, palette.node_fill) >= 4.5,
            "text on nodes: {:.2}",
            contrast(palette.text, palette.node_fill)
        );
        assert!(
            contrast(palette.muted, palette.surface) >= 3.0,
            "muted on surface: {:.2}",
            contrast(palette.muted, palette.surface)
        );
    }
    assert_ne!(palette(false), palette(true));
}

#[test]
fn named_and_mono_fonts_keep_a_sans_fallback() {
    let mut kit = rune_kit::Kit::neutral(true);
    kit.ty.ui.family = rune::Family::Named("Inter");
    assert_eq!(font_family(Palette::from_kit(&kit)), "Inter, sans-serif");
    kit.ty.ui.family = rune::Family::Mono;
    assert_eq!(
        font_family(Palette::from_kit(&kit)),
        "monospace, sans-serif"
    );
}

#[test]
fn directives_are_ignored_without_external_reads() {
    let source = r#"%%{init: {'theme': 'dark', 'themeCSS': '@import url(https://example.invalid/theme.css);'}}%%
flowchart LR
  A --> B
"#;
    assert_drawn("directive", source, true);

    let light = render(source, palette(false)).expect("light render");
    let (_, _, rgba) = light.to_rgba().expect("decoded pixels");
    assert!(
        rgba[0] > 128,
        "a source theme directive must not override the app palette: {:?}",
        &rgba[..4]
    );

    let options = options(palette(true));
    assert!((options.image_href_resolver.resolve_string)("assets/local.svg", &options).is_none());
    assert!(
        (options.image_href_resolver.resolve_data)("image/png", Arc::new(Vec::new()), &options)
            .is_none()
    );
}

#[test]
fn comments_and_semicolons_are_preserved() {
    let source = r#"%% leading comment
%%{init: {'flowchart': {'curve': 'linear'}}}%%
flowchart TD
  A[one; two] --> B[three; four] %% inline comment
  %% trailing comment
"#;
    assert_drawn("comments", source, true);
    assert_drawn(
        "compact flow",
        "flowchart LR;subgraph S;loop[Retry] --> done[Ready];end",
        false,
    );
}

#[test]
fn malformed_or_oversized_sources_fail_silently() {
    let bad = [
        "",
        " \n\t\n",
        "%% only a comment",
        "notAMermaidDiagram\n  A",
        "kanban\n  Todo",
        "pie\n  \"A\" : 1",
        "gantt\n  title Plan",
        "flowchart TD\n  A -->",
        "flowchart TD\n  A --> B\n  subgraph X\n    A --> C",
        "flowchart TD\n  A[\"unclosed] --> B",
        "flowchart TD\n  A[broken --> B",
        "flowchart TD\n  A --> B &",
        "sequenceDiagram\n  alt ok\n    A->>B: hi",
        "sequenceDiagram\n  A->>B: hi\n  end",
        "stateDiagram-v2\n  A --> B\n}",
        "classDiagram\n  class A {\n    +x",
        "classDiagram\n  class A {\n    +x\n  }\n}",
        "erDiagram\n  A ||--o{ B : has\n  ENTITY {",
        "```mermaid\nflowchart TD\nA --> B\n```",
        "flowchart TD\nA --> B\nA --> \u{0007}",
    ];
    for source in bad {
        assert!(render(source, palette(true)).is_none(), "{source:?}");
    }

    let oversized = "x".repeat(MAX_SOURCE_BYTES + 1);
    assert!(render(&oversized, palette(true)).is_none());
    let many_lines = format!(
        "flowchart TD\n{}",
        (0..=MAX_SOURCE_LINES)
            .map(|i| format!("A{i} --> B{i}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(render(&many_lines, palette(true)).is_none());
}

#[test]
fn excessive_work_is_rejected_before_layout() {
    let deep = format!(
        "flowchart TD\n{}A\n{}",
        "subgraph s\n".repeat(MAX_BLOCKS + 1),
        "end\n".repeat(MAX_BLOCKS + 1)
    );
    assert!(render(&deep, palette(true)).is_none());

    let fanout = format!(
        "flowchart TD\nA --> {}C",
        (0..=MAX_FANOUT)
            .map(|i| format!("B{i} & "))
            .collect::<String>()
    );
    assert!(render(&fanout, palette(true)).is_none());

    let many = format!(
        "flowchart TD\n{}",
        (0..=MAX_STATEMENTS)
            .map(|i| format!("A{i} --> B{i}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(render(&many, palette(true)).is_none());

    let linked = format!(
        "flowchart TD\n{}",
        (0..250)
            .map(|i| format!("A{i} --> A{}", i + 1))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(render(&linked, palette(true)).is_none());

    let long = format!("flowchart TD\nA[{}]", "x".repeat(MAX_LINE_BYTES + 1));
    assert!(render(&long, palette(true)).is_none());
}
