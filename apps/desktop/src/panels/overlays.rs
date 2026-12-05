use rune::{El, col};
use rune_kit::{Dialog, Kit};

use crate::Workspace;
use crate::live::{live, live_mut};

use super::{Panels, Screen};

pub(super) enum Overlay {
    Standard(StandardOverlay),
    Allowances(caelum_core::application::Scope, Option<usize>),
    Attachment(Box<crate::composer::Preview>),
    CreateWorktree(Box<crate::worktree::Form>),
    Diagram(crate::diagrams::Preview),
    Image(crate::media::Preview),
    ExpandedMedia(crate::media::Picture),
    Palette(Box<crate::palette::State>),
    RemoveVm(Removal),
    VmStats(crate::remote::Inspection),
}

macro_rules! standard_overlays {
    ($($name:ident),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(super) enum StandardOverlay {
            $($name),+
        }

        impl StandardOverlay {
            fn from_screen(screen: Screen) -> Option<Self> {
                match screen {
                    $(Screen::$name => Some(Self::$name),)+
                    _ => None,
                }
            }

            fn screen(self) -> Screen {
                match self {
                    $(Self::$name => Screen::$name,)+
                }
            }
        }
    };
}

standard_overlays!(
    Checkpoints,
    Context,
    ApprovalRules,
    RestoreCheckpoint,
    CreateVm,
    Fork,
    RemotePicker,
    Runner,
    Session,
    Settings,
    Shells,
    Stats,
    Subagents,
    Timeline,
    VmHandoff,
    Worktrees,
);

pub(crate) struct Removal {
    pub checkout: String,
    pub machine: Option<caelum_core::remote::MachineId>,
}

impl Overlay {
    pub(super) fn screen(&self) -> Screen {
        match self {
            Self::Standard(screen) => screen.screen(),
            Self::Allowances(..) => Screen::Usage,
            Self::Attachment(_) => Screen::Attachment,
            Self::Diagram(_) => Screen::Diagram,
            Self::Image(_) => Screen::Image,
            Self::ExpandedMedia(_) => Screen::ExpandedMedia,
            Self::CreateWorktree(_) => Screen::CreateWorktree,
            Self::Palette(_) => Screen::Palette,
            Self::RemoveVm(_) => Screen::RemoveVm,
            Self::VmStats(_) => Screen::VmStats,
        }
    }
}

impl Panels {
    pub(crate) fn allowances(
        &mut self,
        scope: caelum_core::application::Scope,
        session: Option<usize>,
    ) {
        self.overlay = Some(Overlay::Allowances(scope, session));
    }

    fn payload(&self) -> Option<&Overlay> {
        self.overlay
            .as_ref()
            .or_else(|| self.route().map(|r| &r.content))
    }

    pub(crate) fn modal(&self) -> Option<Screen> {
        self.overlay.as_ref().map(Overlay::screen)
    }

    pub fn overlay(&self) -> Option<Screen> {
        self.payload().map(Overlay::screen)
    }

    pub fn set_overlay(&mut self, screen: Option<Screen>) {
        self.settings_menu = None;
        let overlay = screen
            .and_then(StandardOverlay::from_screen)
            .map(Overlay::Standard);
        if overlay.is_some() {
            self.overlay = overlay;
        } else if self.overlay.take().is_none() {
            self.pop_route();
        }
    }

    pub(crate) fn open_attachment(&mut self, preview: crate::composer::Preview) {
        self.overlay = Some(Overlay::Attachment(Box::new(preview)));
    }

    #[cfg(test)]
    pub(crate) fn attachment(&self) -> Option<&crate::composer::Preview> {
        match self.payload() {
            Some(Overlay::Attachment(preview)) => Some(preview),
            _ => None,
        }
    }

    pub(crate) fn open_image(
        &mut self,
        project: String,
        media: caelum_core::application::presentation::Media,
    ) {
        self.overlay = Some(Overlay::Image(crate::media::Preview::new(project, media)));
    }

    pub(crate) fn open_diagram(&mut self, preview: crate::diagrams::Preview) {
        self.overlay = Some(Overlay::Diagram(preview));
    }

    pub(crate) fn open_expanded_media(&mut self, picture: crate::media::Picture) {
        self.overlay = Some(Overlay::ExpandedMedia(picture));
    }

    pub(crate) fn open_worktree(&mut self, form: crate::worktree::Form) {
        self.overlay = Some(Overlay::CreateWorktree(Box::new(form)));
    }

    pub(crate) fn open_vm_stats(&mut self, inspection: crate::remote::Inspection) {
        self.overlay = Some(Overlay::VmStats(inspection));
    }

    pub(crate) fn vm_stats(&self) -> Option<&crate::remote::Inspection> {
        match self.payload() {
            Some(Overlay::VmStats(inspection)) => Some(inspection),
            _ => None,
        }
    }

    pub(crate) fn open_removal(&mut self, removal: Removal) {
        self.overlay = Some(Overlay::RemoveVm(removal));
    }

    pub(crate) fn worktree(&self) -> Option<&crate::worktree::Form> {
        match self.payload() {
            Some(Overlay::CreateWorktree(form)) => Some(form),
            _ => None,
        }
    }

    pub(crate) fn worktree_mut(&mut self) -> Option<&mut crate::worktree::Form> {
        match self
            .overlay
            .as_mut()
            .or_else(|| self.navigation.stack.last_mut().map(|r| &mut r.content))
        {
            Some(Overlay::CreateWorktree(form)) => Some(form),
            _ => None,
        }
    }

    pub(crate) fn open_palette(&mut self, state: crate::palette::State) {
        self.palette_generation += 1;
        self.overlay = Some(Overlay::Palette(Box::new(state)));
    }

    pub(crate) fn palette_id(&self) -> Option<u64> {
        self.palette().map(|_| self.palette_generation)
    }

    pub(crate) fn palette(&self) -> Option<&crate::palette::State> {
        match &self.overlay {
            Some(Overlay::Palette(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn palette_mut(&mut self) -> Option<&mut crate::palette::State> {
        match &mut self.overlay {
            Some(Overlay::Palette(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn removal(&self) -> Option<&Removal> {
        match &self.overlay {
            Some(Overlay::RemoveVm(removal)) => Some(removal),
            _ => None,
        }
    }
}

pub(super) fn close(s: &mut Workspace) {
    let l = live_mut(s);
    let overlay = l.panels.overlay();
    l.panels.set_overlay(None);
    dismiss(l, overlay);
    if l.panels.route_id().is_none() {
        l.focus();
    } else {
        l.panels.focus_route("workspace-back");
    }
}

pub(super) fn dismiss(l: &mut crate::live::Live, overlay: Option<Screen>) {
    match overlay {
        Some(Screen::Shells) => l.shell_panel = None,
        Some(Screen::Fork) => l.app.cancel_rewind_confirmation(),
        Some(Screen::Timeline) => l.app.dismiss_fork(),
        Some(Screen::VmHandoff | Screen::VmStats) => crate::remote::close_popup(l),
        _ => {}
    }
}

pub(super) fn body<'a>(
    s: &'a Workspace,
    k: &Kit,
    payload: &'a Overlay,
    menus: &mut Vec<El>,
) -> Option<(&'a str, &'a str, El)> {
    let screen = payload.screen();
    Some(match screen {
        Screen::Settings => ("Settings", "", crate::settings::view(s, k, menus)),
        Screen::CreateVm => ("Create VM", "", crate::remote::create_view(s, k)),
        Screen::RemotePicker => ("Open on remote machine", "", crate::remote::picker(s, k)),
        Screen::RemoveVm => (
            if live(s)
                .panels
                .removal()
                .is_some_and(|removal| removal.machine.is_some())
            {
                "Delete VM on Boat?"
            } else {
                "Remove VM setup?"
            },
            "",
            crate::remote::removal(s, k),
        ),
        Screen::Worktrees => (
            "Caelum worktrees",
            "Created in Caelum for this project.",
            crate::checkouts::manager(s, k),
        ),
        Screen::CreateWorktree => (
            "Create worktree",
            "A fresh checkout for an independent session.",
            crate::worktree::view(s, k, menus),
        ),
        Screen::Shells => ("Background commands", "", crate::shells::panel(s, k)),
        Screen::Subagents => ("Subagents", "", crate::subagents::panel(s, k)),
        Screen::Runner => ("Run checkout command", "", crate::runner::panel(s, k)),
        Screen::Timeline => (
            crate::commands::timeline_title(live(s)),
            "",
            crate::commands::view(s, k, screen, menus),
        ),
        Screen::Checkpoints => (
            "Git checkpoints",
            "Inspect per-turn working-tree diffs and restore files to any pre-turn snapshot.",
            crate::commands::checkpoints_view(s, k),
        ),
        Screen::Context => ("Context usage", "", super::context_breakdown::view(s, k)),
        Screen::ApprovalRules => ("Session approval rules", "", crate::live::rules_view(s, k)),
        Screen::RestoreCheckpoint => (
            "Restore checkpoint files?",
            "",
            crate::commands::restore_confirmation(s, k),
        ),
        Screen::Fork => (
            "Confirm rewind",
            "",
            crate::commands::rewind_confirmation(s, k),
        ),
        Screen::Usage => {
            let Overlay::Allowances(scope, index) = payload else {
                return None;
            };
            (
                "Overview / Allowances",
                "",
                crate::commands::usage_view(s, k, scope, *index),
            )
        }
        Screen::Stats => (
            "Overview / Statistics",
            "",
            crate::commands::view(s, k, screen, menus),
        ),
        Screen::ExpandedMedia => {
            let Overlay::ExpandedMedia(picture) = payload else {
                return None;
            };
            (&picture.name, "", picture.view(k, true))
        }
        Screen::Diagram => {
            let Overlay::Diagram(preview) = payload else {
                return None;
            };
            ("Mermaid diagram", "", preview.view(s, k))
        }
        Screen::Image => {
            let Overlay::Image(preview) = payload else {
                return None;
            };
            (
                preview.media.name.as_str(),
                "",
                crate::media::view(
                    s,
                    k,
                    &preview.project,
                    &preview.media.name,
                    &preview.media.source,
                    &preview.viewport,
                ),
            )
        }
        Screen::Attachment => {
            let Overlay::Attachment(preview) = payload else {
                return None;
            };
            (
                crate::composer::preview_title(preview),
                "",
                crate::composer::preview_view(preview, s, k),
            )
        }
        Screen::Palette if crate::palette::destinations::shown(live(s)) => (
            if crate::home::is_home(s) {
                "Choose a destination"
            } else {
                "New session"
            },
            "",
            crate::palette::view(s, k),
        ),
        Screen::Palette => ("Command palette", "", crate::palette::view(s, k)),
        _ => return None,
    })
}

pub fn overlays(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    let Some(payload) = &live(s).panels.overlay else {
        return;
    };
    let screen = payload.screen();
    if matches!(screen, Screen::VmHandoff | Screen::VmStats) {
        crate::remote::popup(s, k, layers, close);
        return;
    }
    let mut menus = Vec::new();
    let Some((title, description, body)) = body(s, k, payload, &mut menus) else {
        return;
    };
    let padding = 24.0;
    let frame = col()
        .w_full()
        .min_h(0.0)
        .px(padding)
        .pb(padding)
        .child(body);
    let shell = rune::memo::window_layout("shell");
    let (width, frame) = if screen == Screen::Settings {
        (740.0, frame.shrink())
    } else if screen == Screen::RestoreCheckpoint {
        (520.0, frame.shrink())
    } else {
        let (width, height) = fixed_dialog_size(s, screen);
        let available = shell.map_or(height, |r| (r[3] - 170.0).max(220.0));
        (width, frame.h(height.min(available)))
    };
    let width = if matches!(
        screen,
        Screen::Settings
            | Screen::RestoreCheckpoint
            | Screen::CreateVm
            | Screen::RemotePicker
            | Screen::Palette
    ) {
        shell.map_or(width, |r| width.min((r[2] - 24.).max(1.0)))
    } else {
        width
    };
    let dialog = Dialog::new("workspace", title);
    let dialog = if description.is_empty() {
        dialog
    } else {
        dialog.description(description)
    };
    dialog
        .open(true)
        .click_outside(false)
        .width(width)
        .fit()
        .on_close(close)
        .child(frame)
        .build(k, layers);
    layers.extend(menus);
}

fn fixed_dialog_size(s: &Workspace, screen: Screen) -> (f32, f32) {
    match screen {
        Screen::Palette => (580.0, 440.0),
        Screen::Worktrees => (560.0, crate::checkouts::manager_height(s)),
        Screen::RemoveVm => (
            460.0,
            if live(s).panels.removal().is_some_and(|removal| {
                live(s)
                    .app
                    .remote
                    .delete_errors
                    .contains_key(&removal.checkout)
            }) {
                320.0
            } else {
                276.0
            },
        ),
        Screen::CreateWorktree => (500.0, 330.0),
        Screen::CreateVm | Screen::RemotePicker => (556.0, crate::remote::create_height(s)),
        Screen::Timeline => (620.0, 480.0),
        Screen::Checkpoints => (760.0, 520.0),
        Screen::Fork => (580.0, 420.0),
        Screen::Stats => (720.0, 620.0),
        _ => (660.0, 420.0),
    }
}
