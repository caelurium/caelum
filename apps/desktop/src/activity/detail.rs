use crate::ui;
use caelum_core::application::presentation::{Outcome, Tool};
use rune::{El, Icon, text};
use rune_kit::{Kit, glyphs};

pub(super) fn glyph(name: &str) -> &'static Icon {
    match name {
        "Run" => &ui::TERMINAL,
        "Code" => &ui::CODE,
        "Read" => &ui::FILE,
        "Search" => &glyphs::SEARCH,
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
        "MCP" => "Calling",
        "Plan" => "Planning",
        "Patch" => "Editing",
        other => other,
    }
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
    pub(super) fn name(self, tool: &Tool) -> &'static str {
        match self {
            Self::Command if tool.name == "Code" => "Code",
            Self::Command => "Command",
            Self::Arguments => "Arguments",
            Self::Error => "Error",
            Self::Output => "Output",
        }
    }

    pub(super) fn language(self, tool: &Tool) -> Option<&str> {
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
}
