use super::Page;
use crate::{
    Workspace,
    live::{Live, live, live_mut},
    panels::Screen,
    ui::{self, Button},
};
use caelum_core::{
    application::Scope,
    remote::native::{
        checkout_id,
        diagnose::{Outcome, Report, Request, Target},
    },
};
use rune::{El, col, row};
use rune_kit::{ButtonVariant, Kit, glyphs};

pub(crate) struct Check {
    route: Option<u64>,
    scope: Scope,
    target: Target,
    request: Option<Request>,
    result: Option<Result<Report, String>>,
}

impl Check {
    fn current(&self, l: &Live) -> bool {
        self.route == l.panels.route_id()
            && l.panels.route_screen() == Some(Screen::Settings)
            && l.panels.settings_page == Page::Providers
            && l.panels.settings_project.as_ref() == Some(&self.scope.project)
            && self.target == Target::new(&l.app, self.scope.clone())
    }
}

pub(crate) fn poll(l: &mut Live) -> bool {
    let Some(check) = &l.panels.diagnostics else {
        return false;
    };
    if !check.current(l) {
        l.panels.diagnostics = None;
        return true;
    }
    let Some(result) = check.request.as_ref().and_then(Request::try_recv) else {
        return false;
    };
    let check = l.panels.diagnostics.as_mut().unwrap();
    check.request = None;
    check.result = Some(result);
    true
}

fn current<'a>(s: &'a Workspace, scope: &Scope) -> Option<&'a Check> {
    let l = live(s);
    l.panels
        .diagnostics
        .as_ref()
        .filter(|c| &c.scope == scope && c.current(l))
}

pub(super) fn control(s: &Workspace, scope: &Scope, k: &Kit) -> El {
    let check = current(s, scope);
    let running = check.is_some_and(|c| c.request.is_some());
    let label = if running {
        "Cancel"
    } else if check.is_some() {
        "Retry"
    } else {
        "Diagnose"
    };
    let scope = scope.clone();
    Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            l.panels.diagnostics = None;
            if running {
                return;
            }
            let target = Target::new(&l.app, scope.clone());
            let mut check = Check {
                route: l.panels.route_id(),
                scope: scope.clone(),
                target,
                request: None,
                result: None,
            };
            if l.fixture {
                check.result = Some(Ok(Report {
                    machine: Outcome::Ready,
                    checkout: Outcome::Ready,
                    provider: Outcome::Ready,
                    version: Outcome::Ready,
                    auth: if scope.provider == caelum_core::application::Provider::Codex {
                        Outcome::Unavailable
                    } else {
                        Outcome::Unsupported
                    },
                }));
            } else if let Some(wake) = l.waker() {
                match check.target.clone().start(move || wake()) {
                    Ok(request) => check.request = Some(request),
                    Err(e) => check.result = Some(Err(e)),
                }
            } else {
                check.result = Some(Err("No runtime".into()));
            }
            l.panels.diagnostics = Some(check);
        })
        .build(k)
        .h(26.)
        .px(8.)
        .key("provider-diagnose")
}

pub(super) fn results(s: &Workspace, scope: &Scope, k: &Kit) -> Option<El> {
    let check = current(s, scope)?;
    let mut body = col()
        .key("provider-diagnostics")
        .w_full()
        .gap(6.)
        .pt(10.)
        .child(ui::divider(k));
    if checkout_id(&scope.project).is_none() {
        body = body.child(
            ui::caption(&scope.project, k)
                .w_full()
                .truncate_middle()
                .help(scope.project.clone()),
        );
    }
    let report = match &check.result {
        None => return Some(body.child(ui::caption("Checking connection…", k).role("status"))),
        Some(Err(_)) => {
            return Some(body.child(
                ui::caption("Could not start diagnostics. Retry the check.", k).role("alert"),
            ));
        }
        Some(Ok(report)) => report,
    };
    for (name, status, next) in check.target.rows(report) {
        let failed = matches!(
            status,
            Outcome::Unavailable | Outcome::Incompatible | Outcome::TimedOut
        );
        let color = if failed {
            k.c.danger.fg
        } else if status == Outcome::Ready {
            k.c.success.fg
        } else {
            k.c.text_muted
        };
        body = body.child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(ui::status_dot(color))
                .child(ui::caption(name, k).grow(1.))
                .child(ui::caption(status.label(), k).color(color)),
        );
        if failed {
            body = body.child(ui::caption(next, k).w_full().selectable(true));
        }
    }
    let summary = check.target.summary(report);
    Some(
        body.child(
            row()
                .w_full()
                .center_y()
                .justify_between()
                .child(
                    Button::new("Copy redacted summary")
                        .variant(ButtonVariant::GhostMuted)
                        .on_press_tx(move |_: &mut Workspace, tx| tx.copy(summary.clone()))
                        .build(k)
                        .h(26.)
                        .key("provider-copy-summary"),
                )
                .child(
                    crate::quiet_button(&glyphs::CLOSE, "Close diagnostics")
                        .on_press(|s: &mut Workspace| live_mut(s).panels.diagnostics = None)
                        .build(k)
                        .key("provider-close-diagnostics"),
                ),
        ),
    )
}
