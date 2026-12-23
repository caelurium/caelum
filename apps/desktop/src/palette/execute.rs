use caelum_core::application::HistoryAction;
use rune::Tx;

use crate::{
    Workspace,
    live::{live, live_mut},
    panels::{self, Screen},
};

use super::{Action, Mode, splits};

pub(super) fn execute(s: &mut Workspace, tx: &mut Tx, action: Action) {
    if let Some(Mode::Split(orientation)) = live(s).panels.palette().map(|p| &p.mode) {
        splits::open(s, action, *orientation, tx);
        return;
    }
    live_mut(s).panels.set_overlay(None);
    match action {
        Action::Clone => super::clone::open(s),
        Action::NewSession => s.new_session(),
        Action::NewGeneralSession => crate::live::new_general_session(s),
        Action::AttachToProject(i) => live_mut(s).attach_menu = Some(i),
        Action::Launcher => panels::open_launcher(s),
        Action::Home => crate::home::open(s),
        Action::Overview => crate::overview::open(s, tx),
        Action::PullRequests => {
            crate::overview::open_from_nav(s, crate::overview::Tab::PullRequests, tx)
        }
        Action::Settings(page) => {
            live_mut(s).panels.settings_page = page;
            panels::show(s, Screen::Settings);
        }
        Action::Worktrees => panels::show(s, Screen::Worktrees),
        Action::Automations => crate::automations::open_active(s),
        Action::ToggleSidebar => {
            s.toggle_sidebar();
            live_mut(s).focus();
        }
        Action::ToggleInspector => {
            s.inspector.toggle();
            live_mut(s).focus();
        }
        Action::TogglePeacefulMode => {
            let l = live_mut(s);
            l.app.preferences.peaceful_mode = !l.app.preferences.peaceful_mode;
            l.focus();
        }
        Action::Density(density) => {
            live_mut(s).app.preferences.density = density;
            live_mut(s).focus();
        }
        Action::Files => panels::find_files(s, false),
        Action::Changes => panels::show(s, Screen::Changes),
        Action::Terminal => panels::open_terminal(s, tx),
        Action::Runner => crate::runner::open(s),
        Action::ChooseSplit(orientation) => splits::choose_split(s, orientation, tx),
        Action::RotateSplit => crate::split::rotate_forward(s),
        Action::ToggleSplitOrientation => crate::split::toggle_orientation(s),
        Action::CloseSplit => crate::split::close(s, tx),
        Action::OpenProject => crate::live::open_project(s, tx),
        Action::ChooseModel => crate::models::open(s, None),
        Action::Timeline => crate::commands::open_timeline(s),
        Action::Checkpoints => crate::commands::open_checkpoints(s),
        Action::Usage => {
            if let Some(index) = crate::split::composer_target(live(s)).or(live(s).app.selected) {
                crate::commands::open_session_usage(s, index);
            }
        }
        Action::Stats => crate::commands::open_stats(s),
        Action::Monitor(kind) => crate::monitor::toggle(s, kind, tx),
        Action::ProviderSessions => {
            if let Some(index) = crate::split::composer_target(live(s)).or(live(s).app.selected) {
                crate::commands::sessions::open_history(s, index, tx);
            }
        }
        Action::Fork => {
            if let Some(index) = crate::split::composer_target(live(s)).or(live(s).app.selected) {
                crate::commands::history(s, index, HistoryAction::Fork, None);
            }
        }
        Action::Rename => {
            if let Some(index) = crate::split::composer_target(live(s)) {
                crate::commands::rename::heading(s, index, tx);
            }
        }
        Action::SideQuestion(index) => crate::commands::open_side(s, index, "", tx),
        Action::SelectSession(target) => {
            crate::live::select_feed(s, &target);
            live_mut(s).focus();
        }
        Action::SelectCheckout(path) => super::destinations::select_checkout(s, &path),
        Action::VmChatGptLogin(id) => crate::remote::login::open_for(s, &id),
        Action::Review { project, url } => crate::panels::open_review(s, project, url),
    }
}
