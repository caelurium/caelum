use super::{Workspace, live};
use crate::ui;
use caelum_core::application::swarm::{Delivery, Run};
use rune::{El, ScrollSpec, col, el, row};
use rune_kit::{Kit, ScrollBar};

pub(super) fn view(i: usize, run: &Run, k: &Kit) -> El {
    if run.handoffs.is_empty() {
        return ui::empty(
            "No handoffs yet",
            "Findings addressed to another worker appear here.",
            k,
        );
    }
    let kit = k.clone();
    let rows = col()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            run.handoffs.len(),
            58.,
            move |_: &Workspace, n| format!("swarm-handoff-{n}").into(),
            move |s: &Workspace, n| {
                let Some(r) = live(s)
                    .app
                    .sessions
                    .get(i)
                    .and_then(|s| s.swarm.run.as_ref())
                else {
                    return el();
                };
                let Some(h) = r.handoffs.get(n) else {
                    return el();
                };
                let host = |slot| {
                    r.setup
                        .placement(slot)
                        .map_or("Runner", |p| p.name.as_str())
                };
                let status = match h.delivery {
                    Delivery::Pending => "Pending",
                    Delivery::Sending => "Sending",
                    Delivery::Unconfirmed => "Unconfirmed",
                    Delivery::Delivered => "Delivered",
                };
                let route = format!(
                    "{} #{:02} → {} #{:02}",
                    host(h.from),
                    h.from + 1,
                    host(h.to),
                    h.to + 1
                );
                let to = h.to;
                kit.interactive(
                    col()
                        .w_full()
                        .gap(4.)
                        .py(6.)
                        .child(
                            row()
                                .w_full()
                                .gap(8.)
                                .child(ui::caption(route, &kit).grow(1.).truncate())
                                .child(ui::caption(status, &kit).color(kit.c.text_accent)),
                        )
                        .child(ui::caption(&h.text, &kit).truncate().help(&h.text)),
                )
                .role("button")
                .focusable(true)
                .label(format!("Inspect recipient of finding: {}", h.text))
                .on_press(move |s: &mut Workspace| super::inspect::open(s, i, to))
            },
        )
        .virtual_rows_version((&run.id, &run.handoffs));
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(rows)
        .scroll_bar(k)
}
