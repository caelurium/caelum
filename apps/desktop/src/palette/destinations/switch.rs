//! Destination selection shared by the compact Projects picker.
//!
//! Home only retargets its unsent draft. A conversation restores the exact
//! checkout or VM thread it already owns instead of manufacturing a new one.

use caelum_core::remote::native::SessionIntent;
use caelum_core::{
    application::{HandoffSource, Provider, Workspace as Application},
    remote::{Job, Phase, VmLink, native},
};

use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
};

/// Select a local project or worktree.
pub(super) fn local(s: &mut Workspace, path: &str) {
    if live(s).panels.screen == Screen::Home {
        crate::home::select_destination(live_mut(s), Some(path));
        return;
    }
    if !live(s).app.checkout_available(path) {
        return;
    }
    let owns_focused_draft = {
        let l = live(s);
        l.panels.screen == Screen::Conversation
            && crate::split::composer_target(l).is_some_and(|index| {
                l.app
                    .sessions
                    .get(index)
                    .is_some_and(|session| session.scope.project == path)
            })
    };
    if !owns_focused_draft {
        let split = {
            let l = live(s);
            l.split.is_open() && l.split.is_visible(l.window_width.get())
        };
        if split {
            // Changing the focused composer's checkout keeps the other pane and
            // its independent draft intact.
            crate::split::choose_checkout(s, path);
        } else {
            crate::checkouts::select(s, path);
        }
    }
    settle(s);
}

/// Select the general (unbound) Home draft. General only exists on Home.
pub(super) fn general(s: &mut Workspace) {
    if live(s).panels.screen == Screen::Home {
        crate::home::select_destination(live_mut(s), None);
    }
}

/// Select a saved VM destination.
///
/// In a conversation this restores the VM's saved thread in the context that
/// owns it: a native continuation/local thread when one exists, otherwise the
/// saved Boat thread. It never creates a fresh VM thread just to show a
/// destination. On Home it starts the normal Home-draft handoff instead.
pub(super) fn vm(s: &mut Workspace, id: &str) {
    if live(s).panels.screen == Screen::Home {
        home_vm(s, id);
        return;
    }

    let target = {
        let l = live(s);
        let Some(checkout) = l.app.remote.saved.checkouts.get(id) else {
            return;
        };
        if matches!(l.app.remote.jobs.get(id), Some(Job::Deleting(_))) {
            return;
        }
        (
            checkout.thread.editor_key(id).to_owned(),
            checkout.thread.provider,
            checkout.opencode_runner,
        )
    };
    let (thread, provider, runner) = target;

    if let Some(provider) = provider.native()
        && native_lane_supports(id, provider, runner)
    {
        let awaiting = live(s)
            .app
            .remote
            .saved
            .checkouts
            .get(id)
            .is_some_and(|checkout| checkout.thread.awaiting_native());
        if awaiting {
            let lane = native_project_lane(id, provider, runner);
            if crate::remote::native::open_for_thread(
                live_mut(s),
                &lane,
                SessionIntent::Reopen,
                Some(provider),
                None,
            )
            .is_some()
            {
                settle(s);
                return;
            }
        } else if let Some(index) = native_session(&live(s).app, id, provider, runner) {
            focus_native_session(s, index);
            settle(s);
            return;
        }
        // A stopped VM still keeps its saved thread; fall through to the
        // read-only remote screen instead of opening a new local composer.
    }

    let link = VmLink {
        checkout: id.to_owned(),
        thread,
    };
    crate::remote::open_session_row(s, &link);
    settle(s);
}

/// Home's VM row means "Continue draft on VM…", never "new VM session".
fn home_vm(s: &mut Workspace, id: &str) {
    let l = live_mut(s);
    let Some(checkout) = l.app.remote.saved.checkouts.get(id) else {
        block_home(l, "This VM is no longer available.", false);
        return;
    };
    let source = checkout.source.project.clone();
    let target = checkout.machine().cloned();

    if let Some(blocker) = vm_blocker(&l.app, id) {
        let sources = l
            .app
            .handoff_blocker(HandoffSource::HomeDraft)
            .is_some_and(|home| home == blocker);
        block_home(l, blocker, sources);
        return;
    }

    // General Home drafts do not have a project to hand off yet. Choosing one
    // VM defines that destination; an already-bound draft is never silently
    // moved to another project.
    if l.app.home.draft.project.is_none() {
        if !l.app.projects.iter().any(|project| project.path == source) {
            block_home(
                l,
                "Open this VM's project before continuing the draft.",
                false,
            );
            return;
        }
        l.app.home_select_project(source.clone());
    }

    if let Some(blocker) = l.app.handoff_blocker(HandoffSource::HomeDraft) {
        block_home(l, blocker, true);
        return;
    }

    let home_project = l.app.home.draft.project.as_deref().unwrap_or_default();
    if l.app.group_path(home_project) != l.app.group_path(&source) {
        block_home(
            l,
            "Choose this VM's project on Home before continuing the draft.",
            false,
        );
        return;
    }
    let Some(target) = target else {
        block_home(l, "This VM is no longer available.", false);
        return;
    };

    // Close the picker before the handoff builds its form; the picker's own
    // "New" intent must not leak into this resume-only flow.
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.app.home.error = None;
    crate::remote::begin_home(s, target);
}

fn native_lane_supports(id: &str, provider: Provider, runner: bool) -> bool {
    Provider::for_project(Some(&native_project(id, provider, runner))).contains(&provider)
}

fn native_project(id: &str, provider: Provider, runner: bool) -> String {
    native::project_key(&native_project_lane(id, provider, runner))
}

fn native_project_lane(id: &str, provider: Provider, runner: bool) -> String {
    if provider == Provider::OpenCode && runner {
        format!("{id}/opencode")
    } else {
        id.to_owned()
    }
}

/// The exact local native thread for this provider; an unrelated provider's
/// session on the same VM is not this conversation.
fn native_session(app: &Application, id: &str, provider: Provider, runner: bool) -> Option<usize> {
    let project = native_project(id, provider, runner);
    app.remembered_native_session(&project, provider)
        .or_else(|| {
            app.sessions.iter().rposition(|session| {
                session.scope.project == project
                    && session.scope.provider == provider
                    && !session.archived()
                    && !session.forgotten()
            })
        })
}

/// Keep a native thread in the pane that already owns it; otherwise use the
/// normal session selection path.
fn focus_native_session(s: &mut Workspace, index: usize) {
    let split = {
        let l = live(s);
        l.split.is_open() && l.split.is_visible(l.window_width.get())
    };
    if split {
        crate::split::bring_to_view(s, index);
    } else {
        crate::live::select_session(s, index);
    }
}

/// The reason a Home draft cannot continue on this exact VM.
pub(super) fn vm_blocker(app: &Application, id: &str) -> Option<&'static str> {
    let Some(checkout) = app.remote.saved.checkouts.get(id) else {
        return Some("This VM is no longer available.");
    };
    if matches!(app.remote.jobs.get(id), Some(Job::Deleting(_))) {
        return Some("This VM is being deleted.");
    }
    let Phase::Ready { machine, .. } = &checkout.phase else {
        return Some("Resume this VM before continuing the draft.");
    };
    if !machine.is_ready() {
        return Some("Resume this VM before continuing the draft.");
    }
    if let Some(inventory) = &app.remote.inventory {
        if inventory.account != machine.key.account {
            return Some("Connect the Boat account that owns this VM.");
        }
        if !inventory
            .machines
            .iter()
            .any(|item| item.key == machine.key && item.is_ready())
        {
            return Some("Resume this VM before continuing the draft.");
        }
    }
    if !app.can_switch_vm_thread(id) {
        return Some("Finish the current VM operation first.");
    }
    let home = app.home.draft.project.as_deref()?;
    if app.group_path(home) != app.group_path(&checkout.source.project) {
        return Some("Choose this VM's project on Home before continuing the draft.");
    }
    app.handoff_blocker(HandoffSource::HomeDraft)
}

fn block_home(l: &mut Live, reason: &'static str, sources: bool) {
    l.app.home.error = Some(reason.to_owned());
    l.app.dismiss_vm_handoff();
    if sources && l.app.handoff_blocker(HandoffSource::HomeDraft).is_some() {
        l.remote.setup = crate::remote::Setup::Handoff;
        crate::panels::open_page(l, Screen::VmSetup);
    } else {
        l.panels.clear_routes();
        l.panels.set_overlay(None);
        l.focus();
    }
    l.schedule();
}

fn settle(s: &mut Workspace) {
    let l = live_mut(s);
    l.panels.clear_routes();
    l.panels.set_overlay(None);
    l.focus();
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_core::{
        application::{Attachment, Command, HandoffPhase, Scope, VmDestination},
        remote::{
            Checkout, Inventory, Machine, MachineId, Operation, Picker, Source, Thread, VmProvider,
        },
    };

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

    fn assert_no_new_work(s: &mut Workspace) {
        let commands = live_mut(s).app.commands();
        assert!(commands.iter().all(|(_, command)| !matches!(
            command,
            Command::Start(..)
                | Command::Send(..)
                | Command::Remote(Operation::Prompt(..) | Operation::Create(..))
        )));
    }

    #[test]
    fn home_local_and_general_only_retarget_the_unsent_draft() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/one", "One");
        project(&mut l.app, "/two", "Two");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/one".into());
        l.app.home.draft.text = "Keep this draft".into();
        l.app.home.draft.attachments.push(Attachment::new(
            "/one/notes.txt".into(),
            "notes".into(),
            None,
            false,
        ));
        l.home.editor.replace_text("Keep this draft");
        let sessions = l.app.sessions.len();

        local(&mut s, "/two");
        {
            let l = live(&s);
            assert_eq!(l.app.home.draft.project.as_deref(), Some("/two"));
            assert_eq!(l.app.home.draft.text, "Keep this draft");
            assert_eq!(l.app.home.draft.attachments.len(), 1);
            assert_eq!(l.app.sessions.len(), sessions);
            assert_eq!(l.panels.screen, Screen::Home);
            assert!(l.panels.overlay().is_none());
            assert!(l.home.editor.focused);
        }

        general(&mut s);
        let l = live(&s);
        assert!(l.app.home.draft.project.is_none());
        assert_eq!(l.app.home.draft.text, "Keep this draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert_eq!(l.app.sessions.len(), sessions);
        assert!(l.home.editor.focused);
    }

    #[test]
    fn conversation_local_resumes_the_exact_checkout_only_when_it_has_no_thread() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        project(&mut l.app, "/root/tree", "Tree");
        project(&mut l.app, "/root/empty", "Empty");
        let existing = l.app.new_session(Scope {
            project: "/root/tree".into(),
            provider: Provider::Codex,
        });
        l.app.sessions[existing].draft = "Remembered worktree draft".into();
        let other = l.app.new_session(Scope {
            project: "/root".into(),
            provider: Provider::Codex,
        });
        l.app.select(other);
        l.panels.screen = Screen::Conversation;

        local(&mut s, "/root/tree");
        let l = live(&s);
        assert_eq!(l.app.selected, Some(existing));
        assert_eq!(l.app.sessions[existing].draft, "Remembered worktree draft");

        let before = l.app.sessions.len();
        local(&mut s, "/root/empty");
        let l = live(&s);
        assert_eq!(l.app.sessions.len(), before + 1);
        let created = l.app.selected.unwrap();
        assert_eq!(l.app.sessions[created].scope.project, "/root/empty");
        assert!(l.app.sessions[created].draft.is_empty());
    }

    #[test]
    fn conversation_local_keeps_the_focused_split_draft_and_pane() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root/a", "A");
        project(&mut l.app, "/root/b", "B");
        let primary = l.app.new_session(Scope {
            project: "/root/a".into(),
            provider: Provider::Codex,
        });
        let secondary = l.app.new_session(Scope {
            project: "/root/b".into(),
            provider: Provider::Codex,
        });
        l.app.sessions[primary].draft = "Primary draft".into();
        l.app.sessions[secondary].draft = "Secondary draft".into();
        l.app.select(primary);
        l.panels.screen = Screen::Conversation;
        l.window_width.set(1280.0);
        l.split.deck = vec![crate::split::SecondaryPane::Session(secondary)];
        l.split.active = crate::split::ActivePane::Secondary;
        l.sync_editors();

        local(&mut s, "/root/b");
        let l = live(&s);
        assert_eq!(l.app.selected, Some(primary));
        assert_eq!(l.app.sessions.len(), 2);
        assert_eq!(l.app.sessions[primary].draft, "Primary draft");
        assert_eq!(l.app.sessions[secondary].draft, "Secondary draft");
        assert_eq!(l.split.active, crate::split::ActivePane::Secondary);
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Session(secondary))
        );
    }

    #[test]
    fn conversation_vm_resumes_the_saved_thread_without_creating_a_session() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        let thread = saved_thread();
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-example".into(), checkout("/root", thread.clone()));
        l.panels.screen = Screen::Conversation;
        let sessions = l.app.sessions.len();
        let selected = l.app.selected;

        vm(&mut s, "checkout-example");
        let l = live(&s);
        assert_eq!(l.panels.screen, Screen::Remote);
        assert_eq!(
            l.app.remote.saved.selected.as_deref(),
            Some("checkout-example")
        );
        assert_eq!(
            l.app.remote.saved.checkouts["checkout-example"].thread,
            thread
        );
        assert_eq!(l.app.sessions.len(), sessions);
        assert_eq!(l.app.selected, selected);
        assert_no_new_work(&mut s);
    }

    #[test]
    fn conversation_vm_resumes_an_existing_native_thread_instead_of_the_boat_row() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        let id = "checkout-example";
        let native = l.app.new_session(Scope {
            project: native::project_key(id),
            provider: Provider::Codex,
        });
        l.app.sessions[native].draft = "Native draft".into();
        let unrelated = l.app.new_session(Scope {
            project: native::project_key(id),
            provider: Provider::Codex,
        });
        l.app.sessions[unrelated].scope.provider = Provider::OpenCode;
        l.app.sessions[unrelated].draft = "Other provider draft".into();
        let other = l.app.new_session(Scope {
            project: "/root".into(),
            provider: Provider::Codex,
        });
        l.app.select(other);
        l.app.remote.saved.checkouts.insert(
            id.into(),
            checkout(
                "/root",
                Thread::with_continuation(
                    VmProvider::Codex,
                    caelum_core::remote::Continuation {
                        id: "thread-example".into(),
                        title: "Saved VM thread".into(),
                        chat: Default::default(),
                        base: None,
                    },
                    "Parked VM draft".into(),
                ),
            ),
        );
        l.panels.screen = Screen::Conversation;
        let sessions = l.app.sessions.len();

        vm(&mut s, id);
        let l = live(&s);
        assert_eq!(l.app.selected, Some(native));
        assert_eq!(l.panels.screen, Screen::Conversation);
        assert_eq!(l.app.sessions[native].draft, "Native draft");
        assert_eq!(l.app.sessions[unrelated].draft, "Other provider draft");
        assert_eq!(l.app.sessions.len(), sessions);
        assert_no_new_work(&mut s);
    }

    #[test]
    fn conversation_vm_uses_the_remembered_same_provider_thread() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        let id = "checkout-example";
        let older = l.app.new_session(Scope {
            project: native::project_key(id),
            provider: Provider::Codex,
        });
        l.app.sessions[older].draft = "Remembered thread".into();
        let other = l.app.new_session(Scope {
            project: "/root".into(),
            provider: Provider::Codex,
        });
        let newer = l.app.new_session(Scope {
            project: native::project_key(id),
            provider: Provider::Codex,
        });
        l.app.sessions[newer].draft = "Newest thread".into();
        l.app.select(older);
        l.app.select(other);
        l.app
            .remote
            .saved
            .checkouts
            .insert(id.into(), checkout("/root", saved_thread()));
        l.panels.screen = Screen::Conversation;

        vm(&mut s, id);
        let l = live(&s);
        assert_eq!(l.app.selected, Some(older));
        assert_eq!(l.app.sessions[older].draft, "Remembered thread");
        assert_eq!(l.app.sessions[newer].draft, "Newest thread");
        assert_no_new_work(&mut s);
    }

    #[test]
    fn conversation_vm_keeps_a_native_thread_in_its_existing_split_pane() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        let id = "checkout-example";
        let native = l.app.new_session(Scope {
            project: native::project_key(id),
            provider: Provider::Codex,
        });
        l.app.sessions[native].draft = "Split native draft".into();
        let primary = l.app.new_session(Scope {
            project: "/root".into(),
            provider: Provider::Codex,
        });
        l.app.sessions[primary].draft = "Primary draft".into();
        l.app.select(primary);
        l.app
            .remote
            .saved
            .checkouts
            .insert(id.into(), checkout("/root", saved_thread()));
        l.panels.screen = Screen::Conversation;
        l.window_width.set(1280.0);
        l.sync_editors();
        crate::split::open_session(&mut s, native, crate::split::SplitOrientation::Vertical);

        vm(&mut s, id);
        let l = live(&s);
        assert_eq!(l.app.selected, Some(primary));
        assert_eq!(l.split.active, crate::split::ActivePane::Secondary);
        assert_eq!(
            l.split.visible_secondary(),
            Some(&crate::split::SecondaryPane::Session(native))
        );
        assert_eq!(l.app.sessions[primary].draft, "Primary draft");
        assert_eq!(l.app.sessions[native].draft, "Split native draft");
        assert_no_new_work(&mut s);
    }

    #[test]
    fn conversation_vm_does_not_borrow_an_unrelated_providers_native_session() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        let id = "checkout-example";
        let unrelated = l.app.new_session(Scope {
            project: native::project_key(id),
            provider: Provider::Codex,
        });
        l.app.sessions[unrelated].scope.provider = Provider::OpenCode;
        l.app.sessions[unrelated].draft = "Other provider draft".into();
        let thread = saved_thread();
        l.app
            .remote
            .saved
            .checkouts
            .insert(id.into(), checkout("/root", thread.clone()));
        l.panels.screen = Screen::Conversation;
        let sessions = l.app.sessions.len();

        vm(&mut s, id);
        let l = live(&s);
        assert_eq!(l.panels.screen, Screen::Remote);
        assert_eq!(l.app.remote.saved.selected.as_deref(), Some(id));
        assert_eq!(
            l.app.remote.saved.checkouts[id].thread, thread,
            "the saved Codex Boat thread stays the conversation"
        );
        assert_eq!(l.app.sessions.len(), sessions);
        assert_eq!(
            l.app.sessions[unrelated].draft, "Other provider draft",
            "an unrelated provider session is not resumed or replaced"
        );
        assert_no_new_work(&mut s);
    }

    #[test]
    fn home_vm_goes_through_the_normal_home_draft_handoff() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();
        l.app.home.draft.attachments.push(Attachment::new(
            "/root/notes.txt".into(),
            "notes".into(),
            None,
            false,
        ));
        l.home.editor.replace_text("Home draft");
        l.app.remote.inventory = Some(Inventory {
            account: "example".into(),
            machines: vec![machine("example")],
        });
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-example".into(), checkout("/root", saved_thread()));
        let sessions = l.app.sessions.len();

        vm(&mut s, "checkout-example");
        let l = live(&s);
        let handoff = l.app.vm_handoff().expect("normal Home handoff");
        assert_eq!(handoff.project, "/root");
        assert_eq!(
            handoff.target().map(|target| target.key.id.as_str()),
            Some("vm-fixture")
        );
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert_eq!(l.app.sessions.len(), sessions);
        assert_eq!(l.panels.overlay(), Some(Screen::VmSetup));
        assert_no_new_work(&mut s);
    }

    #[test]
    fn home_vm_never_hijacks_a_draft_already_bound_to_another_project() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/home", "Home");
        project(&mut l.app, "/other", "Other");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/home".into());
        l.app.home.draft.text = "Home draft".into();
        l.app.home.draft.attachments.push(Attachment::new(
            "/home/notes.txt".into(),
            "notes".into(),
            None,
            false,
        ));
        l.home.editor.replace_text("Home draft");
        l.app.remote.saved.checkouts.insert(
            "checkout-example".into(),
            checkout("/other", saved_thread()),
        );
        let sessions = l.app.sessions.len();

        vm(&mut s, "checkout-example");
        let l = live(&s);
        assert!(l.app.vm_handoff().is_none());
        assert_eq!(l.app.home.draft.project.as_deref(), Some("/home"));
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert_eq!(l.app.sessions.len(), sessions);
        assert!(l.app.home.error.is_some());
        let saved = &l.app.remote.saved.checkouts["checkout-example"].thread;
        assert_eq!(saved.title(), "Saved VM thread");
        assert_eq!(saved.draft, "Parked VM draft");
        assert_no_new_work(&mut s);
    }

    #[test]
    fn home_general_vm_binds_only_to_the_chosen_projects_handoff() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.text = "General draft".into();
        l.home.editor.replace_text("General draft");
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-example".into(), checkout("/root", saved_thread()));

        vm(&mut s, "checkout-example");
        let l = live(&s);
        assert_eq!(l.app.home.draft.project.as_deref(), Some("/root"));
        let handoff = l.app.vm_handoff().expect("normal Home handoff");
        assert_eq!(handoff.project, "/root");
        assert_eq!(l.app.home.draft.text, "General draft");
    }

    #[test]
    fn home_vm_carries_the_chosen_machine_past_the_ui_row() {
        for (selected, expected_id, expected_name) in [
            ("checkout-a", "vm-a", "dev-a"),
            ("checkout-b", "vm-b", "dev-b"),
        ] {
            let mut s = Workspace::live(None);
            let l = live_mut(&mut s);
            project(&mut l.app, "/root", "Root");
            l.panels.screen = Screen::Home;
            l.app.home.draft.project = Some("/root".into());
            l.app.home.draft.text = "Home draft".into();
            l.app.home.draft.attachments.push(Attachment::new(
                "/root/notes.txt".into(),
                "notes".into(),
                None,
                false,
            ));
            l.home.editor.replace_text("Home draft");
            let a = named_machine("example", "vm-a", "dev-a");
            let b = named_machine("example", "vm-b", "dev-b");
            l.app.remote.inventory = Some(Inventory {
                account: "example".into(),
                machines: vec![a.clone(), b.clone()],
            });
            l.app
                .remote
                .saved
                .checkouts
                .insert("checkout-a".into(), checkout_to("/root", saved_thread(), a));
            l.app
                .remote
                .saved
                .checkouts
                .insert("checkout-b".into(), checkout_to("/root", saved_thread(), b));
            let sessions = l.app.sessions.len();

            vm(&mut s, selected);
            let l = live(&s);
            let handoff = l.app.vm_handoff().expect("targeted Home handoff");
            let target = handoff.target().expect("chosen machine");
            assert_eq!(target.key.id, expected_id);
            assert_eq!(target.name, expected_name);
            assert_eq!(l.app.home.draft.text, "Home draft");
            assert_eq!(l.app.home.draft.attachments.len(), 1);
            assert_eq!(l.app.sessions.len(), sessions);
            assert_no_new_work(&mut s);
        }
    }

    #[test]
    fn targeted_home_handoff_renders_only_the_chosen_machine() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();
        l.app.home.draft.attachments.push(Attachment::new(
            "/root/notes.txt".into(),
            "notes".into(),
            None,
            false,
        ));
        l.home.editor.replace_text("Home draft");
        let a = named_machine("example", "vm-a", "dev-a");
        let b = named_machine("example", "vm-b", "dev-b");
        l.app.remote.inventory = Some(Inventory {
            account: "example".into(),
            machines: vec![a.clone(), b.clone()],
        });
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-a".into(), checkout_to("/root", saved_thread(), a));
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-b".into(), checkout_to("/root", saved_thread(), b));
        let sessions = l.app.sessions.len();

        vm(&mut s, "checkout-a");
        let source = live(&s).app.remote.saved.checkouts["checkout-a"]
            .source
            .clone();
        live_mut(&mut s).app.remote.picker = Some(Picker::Ready(source));

        let app = crate::app::spec();
        let mut rt = rune::Runtime::new(s, app.view, (800.0, 620.0), rune::Env::new(true, 1.0));
        rt.poll = app.poll;
        rt.on_key = app.on_key;
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("attach-vm-vm-a").is_some());
        assert!(rt.find("attach-vm-vm-b").is_none());
        assert!(rt.find("handoff-new-vm").is_none());
        assert!(rt.find("create-remote").is_none());
        assert!(rt.elements().iter().any(|el| {
            el.text.as_deref().is_some_and(|text| {
                text.contains("Attachments and unpublished Git work stay local.")
            })
        }));
        let l = live(&rt.state);
        assert_eq!(
            l.app
                .vm_handoff()
                .and_then(|handoff| handoff.target())
                .map(|target| target.key.id.as_str()),
            Some("vm-a")
        );
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
        assert_eq!(l.app.sessions.len(), sessions);
    }

    #[test]
    fn targeted_home_handoff_failed_source_keeps_target_and_retries() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();
        l.app.home.draft.attachments.push(Attachment::new(
            "/root/notes.txt".into(),
            "notes".into(),
            None,
            false,
        ));
        l.home.editor.replace_text("Home draft");
        let a = named_machine("example", "vm-a", "dev-a");
        let b = named_machine("example", "vm-b", "dev-b");
        l.app.remote.inventory = Some(Inventory {
            account: "example".into(),
            machines: vec![a.clone(), b.clone()],
        });
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-a".into(), checkout_to("/root", saved_thread(), a));
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-b".into(), checkout_to("/root", saved_thread(), b));

        vm(&mut s, "checkout-a");
        live_mut(&mut s).app.remote.picker = Some(Picker::Failed {
            project: "/root".into(),
            error: "No saved account".into(),
        });

        let app = crate::app::spec();
        let mut rt = rune::Runtime::new(s, app.view, (800.0, 620.0), rune::Env::new(true, 1.0));
        rt.poll = app.poll;
        rt.on_key = app.on_key;
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.elements().iter().any(|element| {
            element.text.as_deref() == Some("No saved account") && !element.exiting
        }));
        let (x, y) = rt.find("retry-handoff-target").expect("retry control");
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..10 {
            rt.frame(1.0 / 60.0);
        }
        let l = live(&rt.state);
        assert!(matches!(
            l.app.remote.picker,
            Some(Picker::Loading { .. }) | Some(Picker::Ready(_))
        ));
        assert_eq!(
            l.app
                .vm_handoff()
                .and_then(|handoff| handoff.target())
                .map(|target| target.key.id.as_str()),
            Some("vm-a")
        );
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert_eq!(l.app.home.draft.attachments.len(), 1);
    }

    #[test]
    fn targeted_home_handoff_keeps_the_chosen_machine_and_reports_its_own_blockers() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();
        l.home.editor.replace_text("Home draft");
        let a = named_machine("example", "vm-a", "dev-a");
        let b = named_machine("example", "vm-b", "dev-b");
        l.app.remote.inventory = Some(Inventory {
            account: "example".into(),
            machines: vec![a.clone(), b.clone()],
        });
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-a".into(), checkout_to("/root", saved_thread(), a));
        l.app.remote.saved.checkouts.insert(
            "checkout-b".into(),
            checkout_to("/root", saved_thread(), b.clone()),
        );
        vm(&mut s, "checkout-a");
        let source = live(&s).app.remote.saved.checkouts["checkout-a"]
            .source
            .clone();
        live_mut(&mut s).app.remote.picker = Some(Picker::Ready(source));
        let target = live(&s)
            .app
            .vm_handoff()
            .and_then(|handoff| handoff.target())
            .cloned()
            .expect("chosen machine");
        assert_eq!(live(&s).app.handoff_target_blocker(&target), None);

        let _ = live_mut(&mut s).app.commands();
        live_mut(&mut s)
            .app
            .confirm_vm_handoff(VmDestination::Existing(b), VmProvider::Codex);
        let l = live(&s);
        assert!(
            matches!(l.app.vm_handoff().unwrap().phase, HandoffPhase::Ready(_)),
            "a different machine cannot replace the chosen target"
        );
        let commands = live_mut(&mut s).app.commands();
        assert!(commands.iter().all(|(_, command)| !matches!(
            command,
            Command::Remote(Operation::DiscoverHandoff(_))
        )));

        live_mut(&mut s)
            .app
            .remote
            .inventory
            .as_mut()
            .unwrap()
            .machines
            .retain(|machine| machine.key.id != "vm-a");
        assert_eq!(
            live(&s).app.handoff_target_blocker(&target),
            Some("This VM is no longer available.")
        );

        let mut stopped = named_machine("example", "vm-a", "dev-a");
        stopped.state = "stopped".into();
        live_mut(&mut s).app.remote.inventory = Some(Inventory {
            account: "example".into(),
            machines: vec![stopped],
        });
        assert_eq!(
            live(&s).app.handoff_target_blocker(&target),
            Some("Resume this VM before continuing the draft.")
        );

        live_mut(&mut s).app.remote.inventory = Some(Inventory {
            account: "switched".into(),
            machines: Vec::new(),
        });
        assert_eq!(
            live(&s).app.handoff_target_blocker(&target),
            Some("This VM belongs to another Boat account.")
        );
    }

    #[test]
    fn vm_blocker_does_not_offer_another_machine_as_a_fallback() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();
        l.home.editor.replace_text("Home draft");
        l.app.remote.inventory = Some(Inventory {
            account: "someone-else".into(),
            machines: vec![machine("someone-else")],
        });
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-example".into(), checkout("/root", saved_thread()));

        assert_eq!(
            vm_blocker(&l.app, "checkout-example"),
            Some("Connect the Boat account that owns this VM.")
        );
        vm(&mut s, "checkout-example");
        let l = live(&s);
        assert!(l.app.vm_handoff().is_none());
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert!(l.app.home.error.is_some());
        let saved = &l.app.remote.saved.checkouts["checkout-example"].thread;
        assert_eq!(saved.title(), "Saved VM thread");
        assert_eq!(saved.draft, "Parked VM draft");
    }

    #[test]
    fn vm_turn_state_blocks_a_home_handoff_without_touching_the_draft() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        project(&mut l.app, "/root", "Root");
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();
        l.home.editor.replace_text("Home draft");
        l.app
            .remote
            .saved
            .checkouts
            .insert("checkout-example".into(), checkout("/root", saved_thread()));
        l.app
            .remote
            .jobs
            .insert("checkout-example".into(), Job::Busy(1));

        vm(&mut s, "checkout-example");
        let l = live(&s);
        assert!(l.app.vm_handoff().is_none());
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert!(l.app.home.error.is_some());
    }

    #[test]
    fn a_missing_vm_does_not_open_another_destination() {
        let mut s = Workspace::live(None);
        let l = live_mut(&mut s);
        l.panels.screen = Screen::Home;
        l.app.home.draft.project = Some("/root".into());
        l.app.home.draft.text = "Home draft".into();

        vm(&mut s, "checkout-missing");
        let l = live(&s);
        assert!(l.app.vm_handoff().is_none());
        assert!(l.app.remote.saved.checkouts.is_empty());
        assert_eq!(l.app.home.draft.text, "Home draft");
        assert!(l.app.home.error.is_some());
    }
}
