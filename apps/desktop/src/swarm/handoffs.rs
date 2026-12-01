use super::{Workspace, live};
use crate::ui;
use caelum_core::application::{
    presentation::excerpt,
    swarm::{Delivery, Run},
};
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
    let count = run.handoffs.len();
    let clearance = crate::composer::clearance();
    let rows = col()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            count + 1,
            58.,
            move |_: &Workspace, n| {
                if n == count {
                    "swarm-handoffs-tail".into()
                } else {
                    format!("swarm-handoff-{n}").into()
                }
            },
            move |s: &Workspace, n| {
                if n == count {
                    return el().w_full().h(clearance);
                }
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
                let (status, tone) = match h.delivery {
                    Delivery::Pending => ("Pending", kit.c.text_muted),
                    Delivery::Sending => ("Sending", kit.c.text_accent),
                    Delivery::Unconfirmed => ("Unconfirmed", kit.c.warning.fg),
                    Delivery::Delivered => ("Delivered", kit.c.success.fg),
                    Delivery::NotDelivered => ("Not delivered", kit.c.text_muted),
                };
                let route = format!(
                    "{} #{:02} → {} #{:02}",
                    host(h.from),
                    h.from + 1,
                    host(h.to),
                    h.to + 1
                );
                let to = h.to;
                col()
                    .w_full()
                    .child(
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
                                        .child(ui::caption(status, &kit).color(tone)),
                                )
                                .child(
                                    ui::caption(excerpt(&h.text), &kit).truncate().help(&h.text),
                                ),
                        )
                        .role("button")
                        .focusable(true)
                        .label(format!("Inspect recipient of finding: {}", h.text))
                        .on_press(move |s: &mut Workspace| super::inspect::open(s, i, to)),
                    )
                    .child(ui::divider(&kit))
            },
        )
        .virtual_rows_version((clearance.round() as u32, &run.id, &run.handoffs));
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
