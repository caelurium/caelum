use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use super::icons;
use crate::{theme::PALETTE, ui};
use caelum_core::application::Workspace;
use rune::{El, SurfaceFit, TextStyle, icon, row, text};
use rune_kit::Kit;

#[derive(Default)]
pub(super) struct State {
    colours: HashMap<String, usize>,
    pub(super) icons: icons::Cache,
}

impl State {
    pub(super) fn sync(&mut self, app: &Workspace) -> bool {
        let previous = self.colours.len();
        self.colours
            .retain(|root, _| app.group_path(root) == root && app.project_is_open(root));
        let mut changed = self.icons.sync(app) || self.colours.len() != previous;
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
        crate::theme::palette_ink(self.index(app, path), k)
    }

    pub(super) fn sidebar_marker(
        &self,
        app: &Workspace,
        path: Option<&str>,
        name: &str,
        k: &Kit,
    ) -> El {
        let tile = row()
            .key("project-marker")
            .size(icons::SIZE, icons::SIZE)
            // Grow around the navigation glyph's centre without shifting the label.
            .mx((14. - icons::SIZE) / 2.)
            .center()
            .radius(5.)
            .a11y_hidden();
        let Some(path) = path else {
            return tile.child(
                icon(&ui::navigation::CHAT_ICON, 14.)
                    .color(k.c.icon_muted)
                    .group_color(k.c.icon_base),
            );
        };
        if let Some(image) = self.icons.get(app, path) {
            return tile.pixels_fit(image.pixels(), SurfaceFit::Fit);
        }
        let ink = self.ink(app, path, k);
        tile.fill(k.alpha(ink, if k.dark { 0.14 } else { 0.10 }))
            .border(1., k.alpha(ink, if k.dark { 0.24 } else { 0.18 }))
            .child(
                text(monogram(name))
                    .font(TextStyle::new(9.5, 680.).mono().lh(12.).tracking(-0.25))
                    .color(ink),
            )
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
            (icon(&crate::ui::navigation::CHAT_ICON, 13.), k.c.icon_muted)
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

fn monogram(name: &str) -> String {
    let mut chars = name.chars().peekable();
    let Some(first) = chars.find(|c| c.is_alphanumeric()) else {
        return "·".into();
    };
    let mut previous = first;
    let mut second = None;
    while let Some(c) = chars.next() {
        if c.is_whitespace() || matches!(c, '-' | '_' | '.') {
            second = chars.find(|c| c.is_alphanumeric()).or(second);
            break;
        }
        if !c.is_alphanumeric() {
            continue;
        }
        // An uppercase run stays together until a new word starts (HTTPServer).
        if c.is_uppercase()
            && (!previous.is_uppercase() || chars.peek().is_some_and(|next| next.is_lowercase()))
        {
            second = Some(c);
            break;
        }
        second.get_or_insert(c);
        previous = c;
    }
    std::iter::once(first)
        .chain(second)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}

fn preferred(root: &str) -> usize {
    let mut hash = DefaultHasher::new();
    root.hash(&mut hash);
    hash.finish() as usize % PALETTE.len()
}

#[cfg(test)]
mod tests;
