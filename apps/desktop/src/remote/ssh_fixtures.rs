use crate::{
    Workspace,
    live::live,
    tests::{advance, design_runtime, element, reveal},
};
use rune::Runtime;

pub(crate) fn machine_for(rt: &Runtime<Workspace>, name: &str) -> String {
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

pub(crate) fn checkout_count(rt: &Runtime<Workspace>) -> usize {
    live(&rt.state).app.remote.saved.checkouts.len()
}

pub(crate) fn personal_runtime(scene: &str, size: (f32, f32)) -> Runtime<Workspace> {
    let mut rt = design_runtime("", size);
    rt.update(|s, _| crate::remote::scene(s, scene));
    advance(&mut rt, 0.2);
    rt
}

pub(crate) fn runtime(scene: &str) -> Runtime<Workspace> {
    personal_runtime(scene, (800., 620.))
}

pub(crate) fn assert_visible(rt: &mut Runtime<Workspace>, key: &str) {
    reveal(rt, key);
    let e = element(rt, key);
    assert!(e.visible[3] >= 24.0, "{key}: {e:?}");
}
