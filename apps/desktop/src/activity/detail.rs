use crate::{Workspace, copy_feedback, theme, ui};
use caelum_core::application::{
    Entry,
    presentation::{Fetch, Outcome, Tool, ToolResult},
};
use rune::{El, Icon, col, text};
use rune_kit::{Kit, ScrollBar, glyphs};

pub(super) fn glyph(name: &str) -> &'static Icon {
    match name {
        "Run" => &ui::TERMINAL,
        "Code" => &ui::CODE,
        "Read" => &ui::FILE,
        "Search" => &glyphs::SEARCH,
        "Fetch" => &ui::EXTERNAL,
        "MCP" => &ui::SERVER,
        "Plan" => &ui::QUEUE,
        "Patch" => &ui::EDIT,
        "Thinking" | "Thought" => &ui::BRAIN,
        _ => &ui::TOOL,
    }
}

pub(super) fn running_label(name: &str) -> &str {
    match name {
        "Run" => "Running",
        "Code" => "Running code",
        "Read" => "Reading",
        "Search" => "Searching",
        "Fetch" => "Fetching",
        "MCP" => "Calling",
        "Plan" => "Planning",
        "Patch" => "Editing",
        other => other,
    }
}

pub(crate) fn fetch_url(s: &Workspace, k: &Kit, fetch: &Fetch, key: String) -> El {
    let url = fetch.url.clone();
    let feedback = key.clone();
    col()
        .w_full()
        .min_h(24.)
        .pr(32.)
        .child(
            col()
                .w_full()
                .key(format!("{key}-scroll"))
                .max_h(4. * k.ty.small.line_height)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(&url)
                        .font(k.ty.small)
                        .color(k.c.text_base)
                        .wrap_anywhere()
                        .selectable(true)
                        .pr(8.)
                        .w_full(),
                )
                .scroll_bar(k),
        )
        .child(
            copy_feedback::button(s, &key, "Copy URL")
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    copy_feedback::text(s, tx, feedback.clone(), url.clone());
                })
                .build(k)
                .key(key)
                .pin(None, Some(0.), Some(0.), None),
        )
}

pub(crate) fn fetch_markdown(k: &Kit, value: &str) -> El {
    let mut style = theme::markdown(k)
        .body_font(k.ty.ui)
        .paragraph_margin(0., 6.);
    for level in 1..=3 {
        style = style
            .heading_font(level, k.ty.ui_medium)
            .heading_margin(level, 6., 4.);
    }
    ui::markdown::document(value)
        .selectable(true)
        .wrap_anywhere(true)
        .render(&style)
}

pub(super) fn status(mut header: El, tool: &Tool, k: &Kit) -> El {
    let label = match tool.outcome {
        Outcome::Failure => tool.failed_exit.map_or_else(
            || "Failed".to_owned(),
            |exit| format!("Failed · exit {exit}"),
        ),
        Outcome::Interrupted => "Interrupted".to_owned(),
        Outcome::Running => "Running".to_owned(),
        Outcome::Success => "Succeeded".to_owned(),
        _ => String::new(),
    };
    header = header.description(&label);
    if matches!(tool.outcome, Outcome::Failure | Outcome::Interrupted) {
        let ink = if tool.outcome == Outcome::Failure {
            k.c.danger.fg
        } else {
            k.c.warning.fg
        };
        header = header.child(text(label).font(k.ty.small_medium).color(ink));
    }
    if !tool.timing.is_empty() {
        header = header.child(ui::metadata(&tool.timing, k));
    }
    if tool.outcome == Outcome::Success {
        header = header.child(ui::status_dot(k.c.success.fg).key("status-success"));
    } else if !matches!(
        tool.outcome,
        Outcome::Running | Outcome::Failure | Outcome::Interrupted
    ) {
        header = header.child(ui::outcome(tool.outcome, k));
    }
    header
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Command,
    Arguments,
    Error,
    Output,
}

impl Part {
    pub(super) fn body(self, k: &Kit, tool: &Tool, displayed: &str) -> El {
        if self == Self::Output && tool.fetch.as_ref().is_some_and(|f| f.markdown) {
            return fetch_markdown(k, displayed);
        }
        let spans = crate::live::rows_cache::highlight(k, self.language(tool), displayed);
        text(displayed)
            .font(super::output_font(k))
            .color(k.c.text_base)
            .spans(spans)
            .wrap_anywhere()
            .selectable(true)
    }

    pub(super) fn name(self, tool: &Tool) -> &'static str {
        match self {
            Self::Command if tool.name == "Code" => "Code",
            Self::Command => "Command",
            Self::Arguments => "Arguments",
            Self::Error => "Error",
            Self::Output => "Output",
        }
    }

    fn language(self, tool: &Tool) -> Option<&str> {
        match self {
            Self::Error => None,
            Self::Command if tool.name == "Code" => Some("js"),
            Self::Command => Some("bash"),
            Self::Arguments => Some("json"),
            _ if tool.name == "Read" && tool.paths.len() == 1 => {
                std::path::Path::new(&tool.paths[0]).extension()?.to_str()
            }
            _ => None,
        }
    }

    pub(super) fn value(self, tool: &Tool) -> &str {
        match self {
            Self::Command => tool.command.as_deref().unwrap_or_default(),
            Self::Arguments if tool.name == "MCP" && tool.input != "{}" => &tool.input,
            Self::Arguments => "",
            Self::Error => &tool.error,
            Self::Output if tool.output == tool.error => "",
            Self::Output => &tool.output,
        }
    }

    pub(super) fn latest(self, entry: &Entry) -> String {
        match self {
            Self::Command => Tool::heading(entry).command.unwrap_or_default(),
            Self::Arguments => {
                let input = Tool::mcp_arguments(entry);
                if input == "{}" { String::new() } else { input }
            }
            Self::Error => ToolResult::from_entry(entry).error.into_owned(),
            Self::Output => {
                let result = ToolResult::from_entry(entry);
                if result.output == result.error {
                    String::new()
                } else {
                    result.output.into_owned()
                }
            }
        }
    }
}
