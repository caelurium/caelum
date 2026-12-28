use super::{Choice, EditorOwner, choices, choose};
use crate::{Workspace, live::live, ui};
use caelum_core::application::{Completion, CompletionKind, Task};
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{Kit, ScrollBar, glyphs};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Section {
    Commands,
    Templates,
    Custom,
    Files,
    PullRequests,
    Skills,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Commands => "Commands",
            Self::Templates => "Templates",
            Self::Custom => "Custom",
            Self::Files => "Files",
            Self::PullRequests => "Pull requests",
            Self::Skills => "Skills",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Commands => "commands",
            Self::Templates => "templates",
            Self::Custom => "custom",
            Self::Files => "files",
            Self::PullRequests => "pull-requests",
            Self::Skills => "skills",
        }
    }
    fn glyph(self) -> &'static rune::Icon {
        match self {
            Self::Commands => &ui::TERMINAL,
            Self::Templates => &ui::EDIT,
            Self::Custom => &ui::TOOL,
            Self::Files => &ui::FILE,
            Self::PullRequests => &ui::BRANCH,
            Self::Skills => &glyphs::SPARKLE,
        }
    }
}

#[derive(Clone, Copy)]
enum Row {
    Section(Section),
    Choice(usize),
}

const ROW_HEIGHT: f32 = 30.0;
const VIEWPORT: f32 = 210.0;

fn layout(items: &[Choice], force_sections: bool) -> Vec<Row> {
    let grouped = force_sections
        || items
            .windows(2)
            .any(|pair| pair[0].section != pair[1].section);
    let mut rows = Vec::new();
    if grouped {
        for (index, item) in items.iter().enumerate() {
            if index == 0 || items[index - 1].section != item.section {
                rows.push(Row::Section(item.section));
            }
            rows.push(Row::Choice(index));
        }
    } else {
        rows.extend((0..items.len()).map(Row::Choice));
    }
    rows
}

fn count_section(items: &[Choice], section: Section) -> usize {
    items.iter().filter(|item| item.section == section).count()
}

pub(super) fn panel(s: &Workspace, k: &Kit, token: Completion) -> El {
    let items = choices(s, &token);
    let count = items.len();
    let selected = live(s).completion.active.min(count.saturating_sub(1));
    let (heading, hint) = match token.kind {
        CompletionKind::Command => ("Slash commands", "↑↓ Navigate · Tab Complete · ↵ Run"),
        CompletionKind::Skill => ("Skills", "↑↓ Navigate · Tab / ↵ Complete"),
        CompletionKind::File => ("Attach file", "↑↓ Navigate · Tab / ↵ Attach"),
        CompletionKind::PullRequest => ("Attach pull request", "↑↓ Navigate · Tab / ↵ Attach"),
    };
    let count_label = match (token.kind, count) {
        (_, 0) => None,
        (CompletionKind::Command, 1) => Some("1 option".into()),
        (CompletionKind::Command, n) => Some(format!("{n} options")),
        (_, 1) => Some("1 match".into()),
        (_, n) => Some(format!("{n} matches")),
    };
    let mut content = col().w_full().min_h(0.0).gap(4.0).child(ui::popup_header(
        heading,
        None,
        count_label.map(|label| ui::caption(label, k)),
        k,
    ));
    let l = live(s);
    let owner = EditorOwner::current(l).unwrap();
    let session = owner.index().map(|i| &l.app.sessions[i]);
    let skill_scope = (token.kind == CompletionKind::Skill)
        .then(|| owner.skill_scope(l))
        .flatten();
    let skill_catalog = skill_scope.as_ref().and_then(|s| l.app.skills.get(s));
    let busy = session.is_some_and(|s| s.attaching > 0)
        || skill_scope.is_some() && skill_catalog.is_none()
        || token.kind == CompletionKind::File
            && l.app.services.busy(&Task::Completions {
                project: session.unwrap().scope.project.clone(),
                query: token.query.clone(),
            });
    if busy {
        content = content.child(ui::skeleton("Loading context", 1, k).px(8.0));
    }
    if token.kind == CompletionKind::Command
        && matches!(
            l.app.templates,
            caelum_core::templates::Catalog::Loading { .. }
        )
    {
        content = content.child(ui::caption("Loading prompt templates…", k).px(8.0));
    }
    if let Some(error) = skill_catalog
        .and_then(|r| r.as_ref().err())
        .or_else(|| {
            session.and_then(|s| {
                s.error.as_ref().or_else(|| {
                    l.app
                        .services
                        .checkouts
                        .get(&s.scope.project)?
                        .error
                        .as_ref()
                })
            })
        })
        .or_else(|| match &l.app.templates {
            caelum_core::templates::Catalog::Failed { error, .. }
                if token.kind == CompletionKind::Command =>
            {
                Some(error)
            }
            _ => None,
        })
    {
        content = content.child(ui::caption(error, k).color(k.c.danger.fg).px(8.0));
    }
    if items.is_empty() && !busy {
        let empty_title = match token.kind {
            CompletionKind::Command => "No matching commands",
            CompletionKind::Skill => "No matching skills",
            CompletionKind::File => "No matching files",
            CompletionKind::PullRequest => "No matching pull requests",
        };
        content = content.child(
            col()
                .w_full()
                .gap(2.0)
                .px(8.0)
                .py(10.0)
                .child(text(empty_title).font(k.ty.ui_medium).color(k.c.text_base))
                .child(ui::caption(
                    "Try a shorter query or press Esc to dismiss.",
                    k,
                )),
        );
    }
    let kit = k.clone();
    let layout = layout(&items, token.kind == CompletionKind::Command);
    let total = layout.len();
    let captured_owner = owner.clone();
    let layout = std::rc::Rc::new(layout);
    let keys = layout.clone();
    let rows = layout.clone();
    let options = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            total,
            ROW_HEIGHT,
            move |_: &Workspace, i| match keys[i] {
                Row::Section(section) => format!("completion-section-{}", section.key()).into(),
                Row::Choice(index) => format!("completion-{index}").into(),
            },
            move |_: &Workspace, i| match rows[i] {
                Row::Section(section) => section_row(section, count_section(&items, section), &kit),
                Row::Choice(index) => {
                    let choice = items[index].clone();
                    let t = token.clone();
                    let captured = captured_owner.clone();
                    completion_row(&choice, index == selected, &kit)
                        .disabled(busy)
                        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                            if EditorOwner::current(live(s)).as_ref() == Some(&captured) {
                                choose(s, choice.clone(), t.clone(), false, tx)
                            }
                        })
                        .w_full()
                        .h(ROW_HEIGHT)
                }
            },
        );
    content
        .child(
            col()
                .w_full()
                .shrink()
                .min_h(0.0)
                .max_h(VIEWPORT)
                .key("completion-list")
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(options)
                .scroll_bar(k),
        )
        .child(ui::divider(k))
        .child(
            row()
                .w_full()
                .px(8.0)
                .pt(3.0)
                .pb(1.0)
                .gap(8.0)
                .center_y()
                .justify_between()
                .child(ui::caption(hint, k).truncate().grow(1.0).min_w(0.0))
                .child(ui::caption("Esc", k)),
        )
        .padding(6.0)
        .keeps_text_selection()
        .on_press(|_: &mut Workspace| {})
        .key("completion-menu")
}

pub(super) fn command_args(
    command: caelum_core::application::commands::LocalCommand,
) -> &'static str {
    use caelum_core::application::commands::LocalCommand;
    match command {
        LocalCommand::Effort => "[level]",
        LocalCommand::Rename => "[title]",
        LocalCommand::Export => "[md|json]",
        LocalCommand::SideQuestion => "[question]",
        _ => "",
    }
}

fn section_row(section: Section, count: usize, k: &Kit) -> El {
    row()
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .role("presentation")
        .child(
            text(section.title())
                .font(k.ty.small)
                .color(k.c.text_faint)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            text(count.to_string())
                .font(k.ty.small)
                .color(k.c.text_faint)
                .a11y_hidden(),
        )
}

fn completion_row(item: &Choice, selected: bool, k: &Kit) -> El {
    let icon_color = if selected {
        k.c.text_accent
    } else {
        k.c.icon_muted
    };
    let body = match item.section {
        Section::Files => {
            let (parent, name) = item
                .title
                .rsplit_once('/')
                .unwrap_or(("", item.title.as_str()));
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(name)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .min_w(0.0)
                        .truncate()
                        .shrink(),
                )
                .children(
                    (!parent.is_empty())
                        .then(|| ui::caption(parent, k).truncate().grow(1.0).min_w(0.0)),
                )
        }
        Section::Commands | Section::Templates | Section::Custom => row()
            .grow(1.0)
            .min_w(0.0)
            .gap(10.0)
            .center_y()
            .child(
                text(&item.title)
                    .font(k.ty.mono)
                    .color(if selected {
                        k.c.text_accent
                    } else {
                        k.c.text_base
                    })
                    .min_w(0.0)
                    .truncate()
                    .shrink(),
            )
            .children(
                (!item.detail.is_empty())
                    .then(|| ui::caption(&item.detail, k).truncate().grow(1.0).min_w(0.0)),
            ),
        Section::PullRequests | Section::Skills => row()
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(
                text(&item.title)
                    .font(k.ty.mono)
                    .color(if selected {
                        k.c.text_accent
                    } else {
                        k.c.text_muted
                    })
                    .min_w(0.0)
                    .truncate()
                    .shrink(),
            )
            .child(
                text(&item.detail)
                    .font(k.ty.ui_medium)
                    .color(k.c.text_base)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            ),
    };
    let description = if item.detail.is_empty() {
        item.title.as_str()
    } else {
        item.detail.as_str()
    };
    k.interactive(
        row()
            .w_full()
            .min_h(30.0)
            .px(8.0)
            .py(4.0)
            .gap(8.0)
            .center_y()
            .radius(6.0)
            .fill(if selected {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .child(
                icon(item.section.glyph(), 14.0)
                    .color(icon_color)
                    .a11y_hidden(),
            )
            .child(body)
            .children((!item.hint.is_empty()).then(|| {
                text(&item.hint)
                    .font(k.ty.small)
                    .color(if selected {
                        k.c.text_muted
                    } else {
                        k.c.text_faint
                    })
                    .max_w(120.0)
                    .truncate()
                    .shrink()
                    .a11y_hidden()
            })),
    )
    .role("button")
    .label(&item.title)
    .description(description)
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
}
