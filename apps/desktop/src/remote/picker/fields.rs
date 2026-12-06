use super::{Lifetime, Size, Source};
use crate::{
    Workspace,
    live::{live, live_mut},
    ui::{
        self,
        slider::{Position, Stop, stepped_slider},
    },
};
use rune::{El, col, icon, row, text};
use rune_kit::Kit;

pub(super) fn checkout(k: &Kit, source: &Source) -> El {
    if source.published_tip.is_none() {
        return ui::caption("Could not verify a published branch or origin/main. Check Git access and reopen VM setup.", k).wrap();
    }
    if let Some(publication) = &source.publish {
        let destination = match publication {
            caelum_core::remote::BranchPublication::Named(name) => format!("origin/{name}"),
            _ => "a new origin/caelum/<session-id> branch".into(),
        };
        return ui::caption(
            format!(
                "Create {destination} from origin/main ({}), then start the VM.",
                source
                    .published_tip
                    .as_deref()
                    .and_then(|tip| tip.get(..8))
                    .unwrap_or("published tip")
            ),
            k,
        )
        .wrap()
        .key("handoff-base");
    }
    let tip = source.published_tip.as_deref().unwrap_or("");
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(ui::caption("Session branch", k))
        .child(
            row()
                .center_y()
                .gap(5.0)
                .px(7.0)
                .py(2.0)
                .radius(5.0)
                .fill(k.c.layer_02)
                .min_w(0.0)
                .shrink()
                .child(icon(&ui::BRANCH, 12.0).color(k.c.icon_muted).a11y_hidden())
                .child(
                    text(&source.base)
                        .font(k.ty.small_medium)
                        .color(k.c.text_base)
                        .min_w(0.0)
                        .truncate()
                        .help(format!("Published session branch: {}", source.base))
                        .key("handoff-base"),
                ),
        )
        .children(tip.get(..8).map(|short| ui::caption(short, k).help(tip)))
}

// Boat's standard size names and capacities: https://docs.boat.dev/machines.md
const SIZES: [(Size, &str, &str); 4] = [
    (Size::Small, "Small", "2 vCPU · 4 GB"),
    (Size::Standard, "Standard", "4 vCPU · 8 GB"),
    (Size::Large, "Large", "8 vCPU · 16 GB"),
    (Size::Xlarge, "XL", "16 vCPU · 32 GB"),
];

pub(super) fn machine(s: &Workspace, k: &Kit) -> El {
    let form = &live(s).remote.form;
    let size_index = SIZES
        .iter()
        .position(|(size, _, _)| *size == form.size)
        .unwrap_or(1);
    let (_, size_name, size_spec) = SIZES[size_index];
    let size_stops: Vec<Stop> = SIZES
        .iter()
        .map(|(_, name, spec)| Stop {
            key: format!("vm-size-{name}"),
            label: name,
            description: Some(spec),
        })
        .collect();
    let size_slider = stepped_slider(
        "Machine size",
        &format!("{size_name} · {size_spec}"),
        "vm-size-slider",
        &size_stops,
        Position::Explicit(size_index),
        |s, idx| {
            if let Some(&(size, _, _)) = idx.and_then(|i| SIZES.get(i)) {
                live_mut(s).remote.form.size = size;
            }
        },
        k,
    );
    let lifetime_index = Lifetime::CHOICES
        .iter()
        .position(|&value| value == form.lifetime)
        .unwrap_or(1);
    let lifetime_stops: Vec<Stop> = Lifetime::CHOICES
        .iter()
        .map(|value| Stop {
            key: format!("vm-lifetime-{}", value.label()),
            label: value.label(),
            description: None,
        })
        .collect();
    let lifetime_slider = stepped_slider(
        "Auto-stop",
        form.lifetime.label(),
        "vm-lifetime-slider",
        &lifetime_stops,
        Position::Explicit(lifetime_index),
        |s, idx| {
            if let Some(&lifetime) = idx.and_then(|i| Lifetime::CHOICES.get(i)) {
                live_mut(s).remote.form.lifetime = lifetime;
            }
        },
        k,
    );
    let detail = match form.lifetime {
        Lifetime::UntilStopped => "Bills until you stop the VM. Requires a paid Boat plan.",
        Lifetime::Day | Lifetime::EightHours => {
            "Paid plans only. SSH sessions do not extend the timer."
        }
        _ => "SSH sessions do not extend the auto-stop timer.",
    };
    col()
        .w_full()
        .gap(14.0)
        .child(size_slider)
        .child(ui::divider(k))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(lifetime_slider)
                .child(ui::caption(detail, k).wrap().key("vm-lifetime-detail")),
        )
}
