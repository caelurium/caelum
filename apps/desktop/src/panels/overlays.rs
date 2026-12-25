use rune::{El, col};
use rune_kit::{Dialog, Kit};

use crate::Workspace;
use crate::live::{live, live_mut};

use super::{Panels, Screen};

/// Build the title actions and the body from the same preview snapshot.
pub(crate) struct Content {
    pub body: El,
    pub heading: Option<El>,
    pub media_actions: Option<El>,
}

impl From<El> for Content {
    fn from(body: El) -> Self {
        Self {
            body,
            heading: None,
            media_actions: None,
        }
    }
}

pub(super) enum Overlay {
    Standard(StandardOverlay),
    Attachment(Box<crate::composer::Preview>),
    Recorded(Box<super::recorded::Edits>),
    Diagram(crate::diagrams::Preview),
    Image(crate::media::Preview),
    ExpandedMedia(crate::media::Picture),
    Palette(Box<crate::palette::State>),
    Handoff(Box<super::handoff::Form>),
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
    VmLogin,
    VmSetup,
    Fork,
    Runner,
    Settings,
    Stats,
    Subagents,
    Timeline,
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
            Self::Recorded(_) => Screen::Recorded,
            Self::Diagram(_) => Screen::Diagram,
            Self::Image(_) => Screen::Image,
            Self::ExpandedMedia(_) => Screen::ExpandedMedia,
            Self::Palette(_) => Screen::Palette,
            Self::Handoff(_) => Screen::Handoff,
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

    pub(crate) fn has_route(&self, screen: Screen) -> bool {
        self.navigation
            .stack
            .iter()
            .any(|route| route.content.screen() == screen)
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
        self.worktree_form.as_deref()
    }

    pub(crate) fn worktree_mut(&mut self) -> Option<&mut crate::worktree::Form> {
        self.worktree_form.as_deref_mut()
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
        l.panels.focus_route_close();
    }
}

pub(super) fn dismiss(l: &mut crate::live::Live, overlay: Option<Screen>) {
    match overlay {
        Some(Screen::Fork) => l.app.cancel_rewind_confirmation(),
        Some(Screen::Timeline) => l.app.dismiss_fork(),
        Some(Screen::Worktrees) => crate::worktree::cancel(l),
        Some(Screen::VmSetup) => crate::remote::close_setup(l),
        Some(Screen::VmStats) => crate::remote::close_inspection(l),
        Some(Screen::VmLogin) => crate::remote::login::cancel(l),
        _ => {}
    }
}

impl Overlay {
    pub(super) fn title<'a>(&'a self, s: &'a Workspace) -> &'a str {
        match self {
            Self::Standard(screen) => match screen {
                StandardOverlay::Settings => "Settings",
                StandardOverlay::VmSetup => live(s).remote.setup.title(),
                StandardOverlay::Worktrees => "Worktrees",
                StandardOverlay::Subagents => "Subagents",
                StandardOverlay::Runner => "Run checkout command",
                StandardOverlay::Timeline => crate::commands::timeline_title(live(s)),
                StandardOverlay::Checkpoints => "Git checkpoints",
                StandardOverlay::Context => "Context usage",
                StandardOverlay::ApprovalRules => "Session approval rules",
                StandardOverlay::RestoreCheckpoint => "Restore checkpoint files?",
                StandardOverlay::VmLogin => "ChatGPT sign-in on VM",
                StandardOverlay::Fork => "Confirm rewind",
                StandardOverlay::Stats => "Usage",
            },
            Self::VmStats(_) => "Machine stats",
            Self::RemoveVm(removal) if removal.machine.is_some() => "Delete VM on Boat?",
            Self::RemoveVm(_) => "Remove VM setup?",
            Self::ExpandedMedia(picture) => &picture.name,
            Self::Diagram(_) => "Mermaid diagram",
            Self::Image(preview) => &preview.media.name,
            Self::Attachment(preview) => crate::composer::preview_title(preview),
            Self::Recorded(edits) => edits.title(),
            Self::Palette(_) if crate::palette::destinations::shown(live(s)) => {
                if crate::home::is_home(s) {
                    "Choose a destination"
                } else {
                    "New session"
                }
            }
            Self::Palette(state) => state.title(),
            Self::Handoff(form) => form.title(),
        }
    }

    pub(super) fn view(
        &self,
        s: &Workspace,
        k: &Kit,
        reduced: bool,
        menus: &mut Vec<El>,
    ) -> Content {
        let body = match self {
            Self::Standard(screen) => match screen {
                StandardOverlay::Settings => crate::settings::view(s, k, menus),
                StandardOverlay::VmSetup => crate::remote::setup_page(s, k),
                StandardOverlay::Worktrees => crate::overview::worktrees::scoped(s, k, menus),
                StandardOverlay::Subagents => return crate::subagents::panel(s, k, reduced),
                StandardOverlay::Runner => crate::runner::panel(s, k),
                StandardOverlay::Timeline => crate::commands::timeline(s, k),
                StandardOverlay::Stats => crate::overview::statistics::view(s, k),
                StandardOverlay::Checkpoints => crate::commands::checkpoints_view(s, k),
                StandardOverlay::Context => super::context_breakdown::view(s, k),
                StandardOverlay::ApprovalRules => crate::live::rules_view(s, k),
                StandardOverlay::RestoreCheckpoint => crate::commands::restore_confirmation(s, k),
                StandardOverlay::VmLogin => crate::remote::login::view(s, k),
                StandardOverlay::Fork => crate::commands::rewind_confirmation(s, k),
            },
            Self::VmStats(_) => crate::remote::machine(s, k),
            Self::RemoveVm(_) => crate::remote::removal(s, k),
            Self::ExpandedMedia(picture) => return picture.view(s, k, true),
            Self::Diagram(preview) => return preview.view(s, k),
            Self::Image(preview) => {
                return crate::media::view(
                    s,
                    k,
                    &preview.project,
                    &preview.media.name,
                    &preview.media.source,
                    &preview.viewport,
                );
            }
            Self::Attachment(preview) => return crate::composer::preview_view(preview, s, k),
            Self::Recorded(edits) => edits.view(s, k),
            Self::Palette(_) => crate::palette::view(s, k),
            Self::Handoff(form) => form.view(s, k),
        };
        body.into()
    }
}

pub fn overlays(s: &Workspace, k: &Kit, layers: &mut Vec<El>) {
    if crate::palette::destinations::picker_overlay(s, k, layers) {
        return;
    }
    let Some(payload) = &live(s).panels.overlay else {
        return;
    };
    let screen = payload.screen();
    let mut menus = Vec::new();
    let Content {
        body,
        heading,
        media_actions,
    } = payload.view(s, k, true, &mut menus);
    let padding = 24.0;
    let frame = col()
        .w_full()
        .min_h(0.0)
        .px(padding)
        .pb(padding)
        .children(heading)
        .children(media_actions)
        .child(body);
    let shell = rune::memo::window_layout("shell");
    let (width, frame) = if matches!(screen, Screen::RestoreCheckpoint | Screen::VmLogin) {
        (520.0, frame.shrink())
    } else if screen == Screen::RemoveVm {
        let available = shell.map_or(420.0, |r| (r[3] - 170.0).max(220.0));
        (460.0, frame.shrink().max_h(available))
    } else if screen == Screen::Palette
        && (crate::palette::destinations::shown(live(s)) || crate::palette::clone::shown(live(s)))
    {
        let (width, height) = fixed_dialog_size(s, screen);
        let available = shell.map_or(height, |r| (r[3] - 170.0).max(220.0));
        (width, frame.shrink().max_h(height.min(available)))
    } else {
        let (width, height) = fixed_dialog_size(s, screen);
        let available = shell.map_or(height, |r| (r[3] - 170.0).max(220.0));
        (width, frame.h(height.min(available)))
    };
    let width = shell.map_or(width, |r| width.min((r[2] - 24.).max(1.0)));
    Dialog::new("workspace", payload.title(s))
        .open(true)
        .click_outside(screen == Screen::Palette && !crate::palette::clone::opening(live(s)))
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
        Screen::Fork => (580.0, 420.0),
        Screen::Handoff => (700., 580.),
        Screen::Worktrees => (660.0, 560.0),
        _ => (660.0, 420.0),
    }
}
