//! Saved SSH folders and activation of a typed, saved or freshly prepared checkout.
use super::{active, active_mut, detail::folder_row, in_picker, switching};
use crate::{
    Workspace,
    composer::chrome::Draft,
    live::{Live, live_mut},
    remote::{native, status},
    ui,
};
use caelum_core::{
    application::{Provider, Workspace as Application},
    remote::{
        Checkout,
        native::{SessionIntent, project_key},
    },
};
use rune::{El, col, icon, text};
use rune_kit::{Kit, glyphs};

pub(in crate::remote) fn checkout_root(checkout: &Checkout) -> &str {
    checkout
        .root
        .as_deref()
        .unwrap_or(&checkout.source.repository)
}

pub(in crate::remote) fn machine_checkouts<'a>(
    app: &'a Application,
    machine: &str,
) -> impl Iterator<Item = (&'a String, &'a Checkout)> {
    app.remote
        .saved
        .checkouts
        .iter()
        .filter(move |(_, checkout)| checkout.ssh_machine_id() == Some(machine))
}

pub(super) fn provider(
    app: &Application,
    checkout: Option<&str>,
    selected: Option<Provider>,
) -> Provider {
    selected
        .or_else(|| checkout.map(|id| native::personal_provider(app, id)))
        .unwrap_or(Provider::Codex)
}

pub(super) fn branch<'a>(
    app: &'a Application,
    checkout: &'a Checkout,
    lane: &str,
) -> Option<&'a str> {
    crate::checkouts::branch_label(app, &project_key(lane)).or_else(|| checkout.branch())
}

pub(super) fn saved(l: &Live, machine: &str, selected: Option<Provider>, k: &Kit) -> Option<El> {
    let mut checkouts: Vec<_> = machine_checkouts(&l.app, machine).collect();
    if checkouts.is_empty() {
        return None;
    }
    checkouts.sort_by_key(|(_, checkout)| checkout_root(checkout));
    let mut rows = col()
        .w_full()
        .focus_group()
        .role("list")
        .label("Saved checkouts");
    for (index, (id, checkout)) in checkouts.into_iter().enumerate() {
        if index > 0 {
            rows = rows.child(ui::divider(k));
        }
        rows = rows.child(saved_row(l, id, checkout, selected, k));
    }
    Some(rows)
}

fn saved_row(l: &Live, id: &str, checkout: &Checkout, selected: Option<Provider>, k: &Kit) -> El {
    let root = checkout_root(checkout);
    let provider = provider(&l.app, Some(id), selected);
    let lane = native::personal_lane(&l.app, id, Some(provider));
    let branch = branch(&l.app, checkout, &lane).filter(|b| Some(*b) != checkout.personal_folder());
    let owner = id.to_owned();
    let key = format!("ssh-checkout-{id}");
    let focused = l.focus_key.as_deref() == Some(&key);
    folder_row(
        text(root).font(k.ty.mono).help_when_truncated(root),
        focused,
        k,
    )
    .min_h(40.0)
    .py(7.0)
    .hover_group()
    .gap(10.0)
    .children(branch.map(|branch| {
        ui::metadata(branch, k)
            .max_w(144.)
            .min_w(0.)
            .shrink()
            .truncate_middle()
            .help_when_truncated(branch)
    }))
    .children(l.native.status(&lane).map(|connection| {
        status::status_with(&l.app.remote, id, checkout, Some(connection)).view(k)
    }))
    .child(ui::caption(provider.name(), k))
    .child(
        icon(&glyphs::CARET_RIGHT, 12.0)
            .color(k.c.icon_muted)
            .group_color(k.c.icon_base)
            .a11y_hidden(),
    )
    .label(format!("Open {root} with {}", provider.name()))
    .description(branch.map_or_else(|| root.to_owned(), |b| format!("{root} · {b}")))
    .key(key)
    .on_press(move |s: &mut Workspace| open_saved(live_mut(s), &owner))
}

fn open_saved(l: &mut Live, id: &str) {
    let Some(checkout) = l.app.remote.saved.checkouts.get(id) else {
        return;
    };
    let Some(machine_id) = checkout.ssh_machine_id().map(str::to_owned) else {
        return;
    };
    let root = checkout_root(checkout).to_owned();
    active_mut(l).create.cancel();
    open(l, &machine_id, &root);
}

pub(super) fn open(l: &mut Live, machine_id: &str, root: &str) {
    let provider = active(l).provider;
    if let Err(error) = activate(l, machine_id, root, provider, None) {
        active_mut(l).error = Some(error);
    }
}

/// Resolve the saved session before registration records the provider choice.
pub(super) fn activate(
    l: &mut Live,
    machine_id: &str,
    root: &str,
    selected: Option<Provider>,
    repository: Option<&str>,
) -> Result<(), String> {
    let root = root.trim_end_matches('/');
    if root.is_empty() {
        return Err("The SSH checkout has no directory.".into());
    }
    let owner = active(l).owner.clone();
    if owner.is_some() && owner != Draft::current(l) {
        return Err("The original composer is no longer active.".into());
    }
    let saved = l.app.ssh_checkout_at(machine_id, root);
    let provider = provider(&l.app, saved, selected);
    let intent = if saved.is_some() {
        SessionIntent::Reopen
    } else {
        SessionIntent::New
    };
    let checkout_id = if in_picker(l)
        && let Some(source) = &l.remote.ssh_picker.source
    {
        l.app
            .register_ssh_target(machine_id, root, provider, &source.path)?
    } else {
        l.app.register_ssh_checkout(machine_id, root, provider)?
    };
    if let Some(url) = repository {
        // Only a successfully prepared, credential-free clone URL is remembered.
        let checkout = l
            .app
            .remote
            .saved
            .checkouts
            .get_mut(&checkout_id)
            .expect("registered checkout");
        checkout.source.repository = url.to_owned();
    }

    let p = active_mut(l);
    p.error = None;
    // The choice now belongs to this checkout, not the next folder opened in Settings.
    p.provider = None;
    p.path.replace_text(root);
    if let Some(owner) = owner {
        let lane = native::personal_lane(&l.app, &checkout_id, Some(provider));
        switching::switch(l, &owner, &project_key(&lane));
        return Ok(());
    }
    if native::open_ssh_checkout(l, &checkout_id, provider, intent) {
        Ok(())
    } else {
        Err("The SSH checkout could not be opened.".into())
    }
}
