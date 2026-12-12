use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use caelum_core::application::Workspace;
use rune::{El, Icon, TextStyle, color::hex, icon, row, text};
use rune_kit::Kit;

// General's G uses the stepped corners of the Caelum wordmark.
const GENERAL: Icon = Icon {
    name: "general",
    view: 10.0,
    body: r#"<path fill="currentColor" d="M2 0H10V2H3V3H2V7H3V8H7V7H8V6H5V4H10V8H8V10H2V8H0V2H2Z"/>"#,
};

const PALETTE: [(&str, &str); 12] = [
    ("#6c56b0", "#a39af6"),
    ("#216f68", "#72c7bf"),
    ("#875819", "#e4b56e"),
    ("#3568b0", "#82b4f4"),
    ("#a54163", "#e79ab0"),
    ("#406f36", "#91c788"),
    ("#a14e24", "#eda477"),
    ("#236b83", "#78c5df"),
    ("#93408c", "#da99d4"),
    ("#657127", "#c0ca7c"),
    ("#4a58a9", "#9ca8f2"),
    ("#a84444", "#ee9292"),
];

#[derive(Default)]
pub(super) struct State {
    colours: HashMap<String, usize>,
}

impl State {
    pub(super) fn sync(&mut self, app: &Workspace) -> bool {
        let previous = self.colours.len();
        self.colours
            .retain(|root, _| app.group_path(root) == root && app.project_is_open(root));
        let mut changed = self.colours.len() != previous;
        let mut uses = [0; PALETTE.len()];
        for &index in self.colours.values() {
            uses[index] += 1;
        }
        for project in app
            .projects
            .iter()
            .filter(|p| app.group_path(&p.path) == p.path)
        {
            if self.colours.contains_key(&project.path) {
                continue;
            }

            let start = preferred(&project.path);
            let index = (0..PALETTE.len())
                .map(|offset| (start + offset) % PALETTE.len())
                .min_by_key(|&index| uses[index])
                .unwrap();
            uses[index] += 1;
            self.colours.insert(project.path.clone(), index);
            changed = true;
        }
        changed
    }

    fn index(&self, app: &Workspace, path: &str) -> usize {
        let root = app.group_path(path);
        self.colours
            .get(root)
            .copied()
            .unwrap_or_else(|| preferred(root))
    }

    pub(super) fn ink(&self, app: &Workspace, path: &str, k: &Kit) -> rune::Color {
        let (light, dark) = PALETTE[self.index(app, path)];
        hex(if k.dark { dark } else { light }).unwrap()
    }

    pub(super) fn view(&self, app: &Workspace, path: Option<&str>, k: &Kit) -> El {
        let (mark, ink) = if let Some(path) = path {
            let name = crate::checkouts::project_name(app, app.group_path(path));
            let initial = name
                .chars()
                .next()
                .unwrap_or('·')
                .to_uppercase()
                .to_string();
            (
                text(initial).font(TextStyle::new(10.0, 600.0).lh(12.0)),
                self.ink(app, path, k),
            )
        } else {
            (icon(&GENERAL, 10.0), k.c.icon_muted)
        };
        row()
            .key("project-badge")
            .size(18.0, 18.0)
            .center()
            .radius(4.0)
            .fill(k.alpha(ink, if k.dark { 0.16 } else { 0.10 }))
            .a11y_hidden()
            .child(mark.color(ink))
    }
}

fn preferred(root: &str) -> usize {
    let mut hash = DefaultHasher::new();
    root.hash(&mut hash);
    hash.finish() as usize % PALETTE.len()
}

#[cfg(test)]
mod tests;
