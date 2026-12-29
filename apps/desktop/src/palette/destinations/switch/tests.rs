use super::*;
use caelum_core::{
    application::{Attachment, Command, HandoffPhase, Scope, VmDestination},
    remote::{
        Checkout, Inventory, Machine, MachineId, Operation, Phase, Picker, Source, Thread,
        VmProvider,
    },
};

mod conversation;
mod home;

fn project(app: &mut Application, path: &str, name: &str) {
    app.projects.push(caelum_protocol::ProjectInfo {
        path: path.into(),
        name: name.into(),
    });
}

fn machine(account: &str) -> Machine {
    named_machine(account, "vm-fixture", "dev")
}

fn named_machine(account: &str, id: &str, name: &str) -> Machine {
    Machine {
        key: MachineId {
            host: caelum_core::remote::Host::Boat,
            account: account.into(),
            id: id.into(),
        },
        name: name.into(),
        state: "idle".into(),
        auto_stop_unix: None,
    }
}

fn checkout(source: &str, thread: Thread) -> Checkout {
    checkout_to(source, thread, machine("example"))
}

fn checkout_to(source: &str, thread: Thread, machine: Machine) -> Checkout {
    Checkout {
        source: Source {
            project: source.into(),
            account: "example".into(),
            repository: "example/project".into(),
            base: "main".into(),
            publish: None,
            published_tip: Some("a".repeat(40)),
            environment: None,
        },
        phase: Phase::Ready {
            machine,
            branch: "main".into(),
        },
        opencode_runner: false,
        lifetime: Default::default(),
        defaults: None,
        root: Some("/workspace/checkout".into()),
        thread,
        other_threads: Vec::new(),
        pinned_stats: false,
    }
}

fn saved_thread() -> Thread {
    let mut thread = Thread::with_continuation(
        VmProvider::Codex,
        caelum_core::remote::Continuation {
            id: "thread-example".into(),
            title: "Saved VM thread".into(),
            chat: Default::default(),
            base: None,
        },
        "Parked VM draft".into(),
    );
    thread.last_activity = Some(1);
    thread
}

fn home_draft_with_two_vms() -> Workspace {
    let mut s = Workspace::live(None);
    let l = live_mut(&mut s);
    project(&mut l.app, "/root", "Root");
    l.panels.screen = Screen::Home;
    l.app.home.draft.project = Some("/root".into());
    l.app.home.draft.text = "Home draft".into();
    l.home.editor.replace_text("Home draft");
    l.app.home.draft.attachments.push(Attachment::new(
        "/root/notes.txt".into(),
        "notes".into(),
        None,
        false,
    ));
    let mut machines = Vec::new();
    for (checkout, id, name) in [
        ("checkout-a", "vm-a", "dev-a"),
        ("checkout-b", "vm-b", "dev-b"),
    ] {
        let machine = named_machine("example", id, name);
        l.app.remote.saved.checkouts.insert(
            checkout.into(),
            checkout_to("/root", saved_thread(), machine.clone()),
        );
        machines.push(machine);
    }
    l.app.remote.inventory = Some(Inventory {
        account_label: None,
        account: "example".into(),
        machines,
    });
    s
}

fn assert_no_new_work(s: &mut Workspace) {
    let commands = live_mut(s).app.commands();
    assert!(commands.iter().all(|(_, command)| !matches!(
        command,
        Command::Start(..)
            | Command::Send(..)
            | Command::Remote(Operation::Prompt(..) | Operation::Create(..))
    )));
}
