//! Desktop fixtures shared by checkout preparation and folder browsing.
use crate::{
    Workspace,
    live::live,
    tests::{advance, design_runtime, element, reveal},
};
use rune::Runtime;

pub(super) struct Request<T>(pub(super) Option<Result<T, String>>);

impl<T: Clone> Request<T> {
    pub(super) fn try_recv(&self) -> Option<Result<T, String>> {
        self.0.clone()
    }
}

pub(super) fn runtime(scene: &str) -> Runtime<Workspace> {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, scene));
    advance(&mut rt, 0.2);
    rt
}

pub(super) fn machine_for(rt: &Runtime<Workspace>, name: &str) -> String {
    live(&rt.state)
        .app
        .remote
        .saved
        .ssh_machines
        .iter()
        .find(|(_, machine)| machine.name == name)
        .map(|(id, _)| id.clone())
        .unwrap_or_else(|| panic!("missing SSH machine {name}"))
}

pub(super) fn checkout_count(rt: &Runtime<Workspace>) -> usize {
    live(&rt.state).app.remote.saved.checkouts.len()
}

pub(super) fn assert_visible(rt: &mut Runtime<Workspace>, key: &str) {
    reveal(rt, key);
    let e = element(rt, key);
    assert!(e.visible[3] >= e.rect[3] - 1.0, "{key}: {e:?}");
    assert!(e.visible[3] >= 24.0, "{key}: {e:?}");
}
