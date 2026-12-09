use super::{Connection, Connections, Phase};
use caelum_core::{
    application::{Command, Provider, Runtime, Scope, SessionKey, Workspace},
    remote::{
        Host, MachineId,
        native::{Binding, NativeTarget},
    },
};
use std::collections::BTreeMap;

#[test]
fn terminal_launches_never_fall_back_to_a_local_checkout() {
    let connections = Connections::default();
    assert_eq!(
        connections.terminal("/projects/local").unwrap_err(),
        "This checkout does not run on a VM."
    );
    assert_eq!(
        connections
            .terminal("boat://checkout/checkout")
            .unwrap_err(),
        "Reconnect to the VM before opening a terminal."
    );
}

#[test]
fn codex_reads_wait_for_the_vm_connection_and_keep_the_verified_checkout_owner() {
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "account".into(),
            id: "machine".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/vm/project".into(),
    };
    let binding = Binding::new("checkout", &target).unwrap();
    let connection = Connection {
        binding,
        phase: Phase::TestConnecting { reads: Vec::new() },
    };
    let mut connections = Connections(BTreeMap::from([("checkout".into(), connection)]));
    let app = Workspace::default();
    let mut local = Runtime::new(|| {});
    let key = SessionKey {
        scope: Scope {
            project: "boat://checkout/checkout".into(),
            provider: Provider::Codex,
        },
        id: "thread".into(),
    };

    connections
        .submit(&mut local, &app, None, 17, Command::History(key, None))
        .unwrap();

    let Phase::TestConnecting { reads } = &connections.0["checkout"].phase else {
        panic!("expected the connection to remain in connecting state")
    };
    let [(request, Command::History(key, None))] = reads.as_slice() else {
        panic!("expected the request to stay queued until SSH connects")
    };
    assert_eq!(*request, 17);
    assert_eq!(key.scope.project, target.checkout_root);
}
