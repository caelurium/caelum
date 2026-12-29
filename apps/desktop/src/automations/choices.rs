use super::{
    controls,
    form::{Editor, Menu},
    templates,
};
use crate::{
    Workspace,
    live::{live, live_mut},
    select::Select,
};
use rune::{El, FileDialogOptions, Tx, row};
use rune_kit::Kit;
use std::rc::Rc;

pub(super) fn project_name(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
}

pub(super) fn select(
    s: &Workspace,
    menu: Menu,
    values: &[impl AsRef<str>],
    current: Option<&str>,
) -> Select {
    let (key, label) = match menu {
        Menu::Project => ("automation-project", "Project"),
        Menu::Definition => ("automation-definition", "Automation"),
        Menu::Status => ("automation-status", "Status"),
        Menu::Template => ("automation-template", "Template"),
        Menu::Trigger => ("automation-trigger", "Trigger"),
        Menu::Repeat => ("automation-repeat", "Repeat"),
        Menu::Target => ("automation-target", "Execution target"),
        Menu::Provider => ("automation-provider", "Provider"),
        Menu::Policy => ("automation-policy", "Permission"),
        Menu::Model => ("automation-model", "Model"),
        Menu::Effort => ("automation-effort", "Reasoning effort"),
    };
    let state = &live(s).automations;
    let face = match menu {
        Menu::Project if state.editor.is_none() => {
            controls::Picker::Filter(state.project_filter.is_some())
        }
        Menu::Definition => controls::Picker::Filter(state.definition_filter.is_some()),
        Menu::Status => controls::Picker::Filter(state.status.is_some()),
        _ => controls::Picker::Field,
    };
    Select::new(key, values)
        .compact_menu()
        .trigger_with(move |k, value, open| face.render(value, open, k))
        .label(label)
        .current(current)
        .open(state.menu == Some(menu))
        .on_toggle(move |s: &mut Workspace| {
            let state = &mut live_mut(s).automations;
            state.menu = (state.menu != Some(menu)).then_some(menu);
        })
        .on_close(|s: &mut Workspace| live_mut(s).automations.menu = None)
}

fn choose_folder(s: &mut Workspace, tx: &mut Tx) {
    let generation = live(s).automations.draft_generation;
    tx.open_folder(
        FileDialogOptions {
            title: "Choose a project for this automation".into(),
            ..Default::default()
        },
        move |s: &mut Workspace, result, _| {
            if !super::active(s) {
                return;
            }
            let a = &mut live_mut(s).automations;
            if a.draft_generation != generation || a.editor.is_none() {
                return;
            }
            match result {
                Ok(Some(path)) => {
                    a.project = Some(path.to_string_lossy().into_owned());
                    a.form_error = None;
                }
                Ok(None) => {}
                Err(error) => a.form_error = Some(error.to_string()),
            }
        },
    );
}

fn project(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editing: bool) -> El {
    const BROWSE: &str = "Choose folder…";
    let l = live(s);
    let state = &l.automations;
    let mut paths = Vec::new();
    if state.menu == Some(Menu::Project) {
        paths.extend(
            l.app
                .projects
                .iter()
                .filter(|p| l.app.project_is_open(&p.path))
                .map(|p| p.path.as_str())
                .chain(state.definitions.iter().map(|d| d.project.as_str()))
                .chain(state.project.as_deref()),
        );
        paths.sort_unstable();
        paths.dedup();
        if editing {
            paths.push(BROWSE);
        } else {
            paths.insert(0, "All projects");
        }
    }
    let current = if editing {
        state.project.as_deref()
    } else {
        Some(state.project_filter.as_deref().unwrap_or("All projects"))
    };
    let mut field = select(s, Menu::Project, &paths, current);
    if editing {
        field = field.placeholder("Select project");
    }
    if let Some(path) = current {
        field = field.display(project_name(path));
    }
    let field = field
        .on_choose(move |s: &mut Workspace, value, tx| {
            let state = &mut live_mut(s).automations;
            state.menu = None;
            if editing && value == BROWSE {
                choose_folder(s, tx);
            } else if editing {
                state.draft_generation += 1;
                state.project = Some(value.into());
                state.form_error = None;
            } else {
                state.project_filter = (value != "All projects").then(|| value.into());
                state.definition_filter = None;
                state.pending_delete = None;
                state.expanded_run = None;
            }
        })
        .build(k, layers);
    if editing {
        field
    } else {
        field.max_w(156.).min_w(0.).shrink()
    }
}

pub(super) fn filters(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    let state = &live(s).automations;
    let bar = row()
        .min_w(0.)
        .shrink()
        .flex_wrap()
        .gap(6.)
        .center_y()
        .child(project(s, k, layers, false));
    if !state.inbox {
        return bar;
    }
    let definitions = definition_filter(s).build(k, layers).min_w(0.).shrink();
    let statuses = [
        "All results",
        "Unread",
        "Queued",
        "Running",
        "Failed",
        "Succeeded",
        "Cancelled",
        "Archived",
    ];
    let status = select(
        s,
        Menu::Status,
        &statuses,
        Some(state.status.as_deref().unwrap_or("All results")),
    )
    .on_choose(|s: &mut Workspace, v, _| {
        let a = &mut live_mut(s).automations;
        a.status = (v != "All results").then(|| v.into());
        a.expanded_run = None;
        a.menu = None;
    })
    .build(k, layers);
    bar.child(definitions).child(status)
}

fn definition_filter(s: &Workspace) -> Select {
    const ALL: &str = "All automations";
    let state = &live(s).automations;
    if state.menu != Some(Menu::Definition) && state.definition_filter.is_none() {
        return select(s, Menu::Definition, &[ALL], Some(ALL));
    }
    let mut items = vec![(ALL.to_owned(), None)];
    for d in &state.definitions {
        if state
            .project_filter
            .as_ref()
            .is_some_and(|p| p != &d.project)
        {
            continue;
        }
        let mut name = format!("{} · {}", d.spec.name, project_name(&d.project));
        if items.iter().any(|(label, _)| label == &name) {
            name.push_str(&format!(" · {}", d.id));
        }
        items.push((name, Some(d.id.clone())));
    }
    let items = Rc::new(items);
    let names: Vec<_> = items.iter().map(|(name, _)| name.as_str()).collect();
    let current = items
        .iter()
        .find(|(_, id)| id == &state.definition_filter)
        .map(|(name, _)| name.as_str());
    let mut definitions = select(s, Menu::Definition, &names, current);
    if let Some(d) = state
        .definition_filter
        .as_deref()
        .and_then(|id| state.definition(id))
    {
        definitions = definitions.display(&d.spec.name);
    }
    definitions.on_choose(move |s: &mut Workspace, v, _| {
        let a = &mut live_mut(s).automations;
        a.definition_filter = items
            .iter()
            .find(|(name, _)| name == v)
            .and_then(|(_, id)| id.clone());
        a.menu = None;
        a.expanded_run = None;
    })
}

pub(super) fn fields(s: &Workspace, k: &Kit, layers: &mut Vec<El>, editor: &Editor) -> El {
    if editor.id.is_some() {
        let path = live(s).automations.project.as_deref().unwrap_or_default();
        return super::editor::field(
            "Project",
            crate::ui::caption(project_name(path), k)
                .truncate()
                .help(path)
                .label("Project")
                .a11y_value(path),
            k,
        );
    }
    let body = row().w_full().gap(12.).child(super::editor::field(
        "Project",
        project(s, k, layers, true),
        k,
    ));
    let names = templates::ALL.map(|t| t.name);
    let template = select(s, Menu::Template, &names, Some(editor.template))
        .on_choose(|s: &mut Workspace, value, _| {
            let a = &mut live_mut(s).automations;
            a.menu = None;
            if let Some(e) = &mut a.editor
                && e.template != value
                && let Some(t) = templates::ALL.iter().find(|t| t.name == value)
            {
                t.apply(e);
                a.form_error = None;
            }
        })
        .build(k, layers);
    body.child(super::editor::field("Template", template, k))
}
