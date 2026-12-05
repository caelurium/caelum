use rune::{El, col};
use rune_kit::{Dialog, Kit};

use crate::Workspace;
use crate::live::{live, live_mut};

use super::launcher::launcher;
use super::{Panels, Screen};

pub(super) enum Overlay {
    Standard(StandardOverlay),
    Attachment(Box<crate::composer::Preview>),
    CreateWorktree(Box<crate::worktree::Form>),
    Diagram(crate::diagrams::Preview),
    Image(crate::media::Preview),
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
    CreateVm,
    Fork,
    Launcher,
    RemotePicker,
    Rename,
    Runner,
    Session,
    Sessions,
    Settings,
    Shells,
    Stats,
    Subagents,
    Timeline,
    Usage,
    VmHandoff,
    VmThreads,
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
            Self::Attachment(_) => Screen::Attachment,
            Self::Diagram(_) => Screen::Diagram,
            Self::Image(_) => Screen::Image,
            Self::CreateWorktree(_) => Screen::CreateWorktree,
            Self::Palette(_) => Screen::Palette,
            Self::RemoveVm(_) => Screen::RemoveVm,
            Self::VmStats(_) => Screen::VmStats,
        }
    }
}

impl Panels {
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
        if overlay.is_none()
            && let Some(Overlay::Attachment(preview)) =
                self.overlay.take().or_else(|| self.pop_route())
        {
            self.attachment_restore = Some(preview.restore);
        }
        if overlay.is_some() {
            self.overlay = overlay;
        }
    }

    pub(crate) fn open_attachment(&mut self, preview: crate::composer::Preview) {
        self.attachment_restore = None;
        self.overlay = Some(Overlay::Attachment(Box::new(preview)));
    }

    pub(crate) fn attachment(&self) -> Option<&crate::composer::Preview> {
        match self.payload() {
            Some(Overlay::Attachment(preview)) => Some(preview),
            _ => None,
        }
    }

    pub(crate) fn take_attachment_restore(&mut self) -> Option<crate::composer::Restore> {
        self.attachment_restore.take()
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
        self.overlay = Some(Overlay::Palette(Box::new(state)));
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
        Some(Screen::Fork) => l.app.dismiss_fork(),
        Some(Screen::Usage) => l.commands.usage_target = None,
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
        Screen::VmThreads => (
            "Conversations on this VM",
            "",
            crate::remote::threads_view(s, k),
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
        Screen::Shells => (
            "Background commands",
            "Live output from this session.",
            crate::shells::panel(s, k),
        ),
        Screen::Subagents => (
            "Subagents",
            "Inspect, filter, and control subagents spawned by this session.",
            crate::subagents::panel(s, k),
        ),
        Screen::Runner => (
            "Run checkout command",
            "Run a command in this checkout and attach its output to your prompt.",
            crate::runner::panel(s, k),
        ),
        Screen::Timeline => (
            "Timeline",
            "Find and reveal an earlier prompt.",
            crate::commands::view(s, k, screen, menus),
        ),
        Screen::Checkpoints => (
            "Git checkpoints",
            "Inspect per-turn working-tree diffs and restore files to any pre-turn snapshot.",
            crate::commands::checkpoints_view(s, k),
        ),
        Screen::Fork => {
            let (title, description) = crate::commands::history_header(s);
            (
                title,
                description,
                crate::commands::view(s, k, screen, menus),
            )
        }
        Screen::Rename => (
            "Rename session",
            "This title is saved with the provider and stops automatic naming in Caelum.",
            crate::commands::view(s, k, screen, menus),
        ),
        Screen::Sessions => (
            "Sessions",
            "Browse earlier conversations from this provider.",
            crate::commands::view(s, k, screen, menus),
        ),
        Screen::Usage => {
            let antigravity = crate::commands::usage_provider(s)
                == caelum_core::application::Provider::Antigravity;
            (
                if antigravity {
                    "Antigravity usage"
                } else {
                    "OpenCode Go usage"
                },
                if antigravity {
                    "Quota and reset windows."
                } else {
                    "Subscription allowances."
                },
                crate::commands::view(s, k, screen, menus),
            )
        }
        Screen::Stats => (
            "Statistics",
            "Tokens, cost and activity across recorded history.",
            crate::commands::view(s, k, screen, menus),
        ),
        Screen::Diagram => {
            let Overlay::Diagram(preview) = payload else {
                return None;
            };
            (
                "Diagram preview",
                "Zoom in or drag to pan.",
                preview.view(s, k),
            )
        }
        Screen::Image => {
            let Overlay::Image(preview) = payload else {
                return None;
            };
            (
                "Image preview",
                "Fit, zoom and scroll the image.",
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
            let (title, description) = crate::composer::preview_header(preview);
            (
                title,
                description,
                crate::composer::preview_view(preview, s, k),
            )
        }
        Screen::Launcher if crate::home::is_home(s) => ("Choose a destination", "", launcher(s, k)),
        Screen::Launcher => ("New session", "", launcher(s, k)),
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
    let padding = if screen == Screen::Attachment {
        16.0
    } else {
        24.0
    };
    let frame = col()
        .w_full()
        .min_h(0.0)
        .px(padding)
        .pb(padding)
        .child(body);
    let shell = rune::memo::window_layout("shell");
    let (width, frame) = if screen == Screen::Settings {
        (740.0, frame.shrink())
    } else {
        let (width, height) = fixed_dialog_size(s, screen);
        let available = shell.map_or(height, |r| (r[3] - 170.0).max(220.0));
        (width, frame.h(height.min(available)))
    };
    let width = if matches!(
        screen,
        Screen::Settings
            | Screen::CreateVm
            | Screen::Diagram
            | Screen::RemotePicker
            | Screen::VmThreads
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
        Screen::Launcher => (560.0, 380.0),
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
        Screen::Subagents => (740.0, 560.0),
        Screen::Checkpoints => (760.0, 520.0),
        Screen::Sessions | Screen::Fork => (580.0, 420.0),
        Screen::VmThreads => {
            let saved = &live(s).app.remote.saved;
            let parked = saved
                .selected
                .as_ref()
                .and_then(|id| saved.checkouts.get(id))
                .map_or(0, |c| c.other_threads.len());
            (460.0, 100.0 + 48.0 * parked.min(6) as f32)
        }
        Screen::Rename => (460.0, 155.0),
        Screen::Stats => (720.0, 620.0),
        Screen::Image => (760.0, 480.0),
        Screen::Diagram => (920.0, 620.0),
        Screen::Attachment => (
            760.0,
            live(s)
                .panels
                .attachment()
                .map_or(120.0, crate::composer::preview_height),
        ),
        _ => (660.0, 420.0),
    }
}
