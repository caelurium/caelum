use crate::{
    Workspace,
    activity::group::{self, Disclosure, Step},
    live::{live, live_mut},
    theme, ui,
};
use caelum_core::application::{FeedSession, presentation::Outcome};
use caelum_core::remote::{
    Checkout, Job, Line, Message, Phase, Speaker, Thread, ToolState, Turn, TurnEnd,
};
use rune::{El, ScrollSpec, col, icon, row};
use rune_kit::{Kit, ScrollBar};
use std::{
    borrow::Cow,
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

#[derive(Hash)]
enum Entry {
    History(usize),
    Boundary,
    Line(usize),
    Step(usize),
    Work(Box<Disclosure>),
}

fn history_owner<'a>(checkout: &'a str, thread: &'a str, index: usize) -> impl Hash + 'a {
    ("remote-transcript", "history", checkout, thread, index)
}

fn line_owner<'a>(
    checkout: &'a str,
    thread: &'a str,
    line: &'a Line,
    index: usize,
) -> impl Hash + 'a {
    let key = line.key.as_deref();
    (
        "remote-transcript",
        "line",
        checkout,
        thread,
        key,
        key.is_none().then_some(index),
    )
}

fn entries(t: &Thread) -> &[Message] {
    t.continuation().map_or(&[], |c| c.chat.messages.as_slice())
}

fn line_id(thread: &str, line: &Line, index: usize) -> String {
    match &line.key {
        Some(key) => format!("remote-{thread}-line-{key}"),
        None => format!("remote-{thread}-line-{index}"),
    }
}

fn line_visible(line: &Line, peaceful: bool) -> bool {
    !peaceful
        || match line.speaker {
            Speaker::Tool(ToolState::Failed) => true,
            Speaker::Tool(_) | Speaker::ReasoningSummary => false,
            _ => true,
        }
}

pub(crate) fn line_key(line: &Line, index: usize) -> Cow<'_, str> {
    line.key
        .as_deref()
        .map_or_else(|| format!("slot-{index}").into(), Cow::Borrowed)
}

fn step(line: &Line) -> Option<(Step, Outcome)> {
    match line.speaker {
        Speaker::ReasoningSummary if line.partial => Some((Step::Thought, Outcome::Running)),
        Speaker::ReasoningSummary => Some((Step::Thought, Outcome::Neutral)),
        Speaker::Tool(state) => Some((Step::tool(&line.text)?, activity::tool_status(state).0)),
        _ => None,
    }
}

fn rows(s: &Workspace, id: &str, thread: &Thread) -> Vec<Entry> {
    let l = live(s);
    let owner = thread.editor_key(id);
    let editor = l.remote.editors.get(owner);
    let mut rows: Vec<_> = (0..entries(thread).len()).map(Entry::History).collect();
    if !rows.is_empty() {
        rows.push(Entry::Boundary);
    }
    let lines = &thread.lines;
    let peaceful = l.app.preferences.peaceful_mode;
    if peaceful || !l.app.preferences.group_tool_calls {
        rows.extend(
            (0..lines.len())
                .filter(|&i| line_visible(&lines[i], peaceful))
                .map(Entry::Line),
        );
        return rows;
    }
    let tool = l.app.remote.tool.as_ref();
    let is_open = |key: &str| {
        editor.is_some_and(|e| e.open_work.contains(key) || e.summary.as_deref() == Some(key))
            || tool.is_some_and(|p| p.owns(id, owner, key))
    };
    for (run, counts) in group::runs(lines, step) {
        let Some(counts) = counts else {
            rows.extend(run.map(Entry::Line));
            continue;
        };
        let steps = &lines[run.clone()];
        let duration_ms = steps
            .iter()
            .filter_map(|l| l.started_at)
            .min()
            .zip(steps.iter().filter_map(|l| l.ended_at).max())
            .and_then(|(first, last)| last.checked_sub(first))
            .filter(|ms| *ms > 0);
        let group = Disclosure {
            key: line_key(&lines[run.start], run.start).into_owned(),
            counts,
            duration_ms,
            open_keys: run
                .clone()
                .map(|i| line_key(&lines[i], i))
                .filter(|key| is_open(key))
                .map(Cow::into_owned)
                .collect(),
        };
        let open = group.expanded();
        rows.push(Entry::Work(Box::new(group)));
        if open {
            rows.extend(run.map(Entry::Step));
        }
    }
    rows
}

fn toggle(s: &mut Workspace, id: &str, owner: &str, group: &Disclosure) {
    let l = live_mut(s);
    let saved = &l.app.remote.saved;
    if saved.selected.as_deref() != Some(id)
        || saved
            .checkouts
            .get(id)
            .is_none_or(|c| c.thread.editor_key(id) != owner)
    {
        return;
    }
    let Some(editor) = l.remote.editors.get_mut(owner) else {
        return;
    };
    if !group.expanded() {
        editor.open_work.insert(group.key.clone());
        return;
    }
    for key in &group.open_keys {
        editor.open_work.remove(key);
        if editor.summary.as_ref() == Some(key) {
            editor.summary = None;
        }
        if l.app
            .remote
            .tool
            .as_ref()
            .is_some_and(|p| p.owns(id, owner, key))
        {
            l.app.remote.tool = None;
        }
    }
}

pub(super) fn view(
    s: &Workspace,
    k: &Kit,
    id: &str,
    c: &Checkout,
    padding: f32,
    reduced: bool,
) -> El {
    let peaceful = live(s).app.preferences.peaceful_mode;
    let density = theme::density(live(s).app.preferences.density);
    let owner = c.thread.editor_key(id);
    let session = FeedSession::Vm(caelum_core::remote::VmLink {
        checkout: id.to_owned(),
        thread: owner.to_owned(),
    });
    let visible = Rc::new(rows(s, id, &c.thread));
    let count = visible.len();
    let mut identities = DefaultHasher::new();
    owner.hash(&mut identities);
    live(s)
        .catchup
        .get(&session)
        .map(|mark| &mark.reply)
        .hash(&mut identities);
    peaceful.hash(&mut identities);
    density.preset.hash(&mut identities);
    for entry in visible.iter() {
        entry.hash(&mut identities);
        if let Entry::Line(index) | Entry::Step(index) = entry {
            c.thread.lines[*index].key.hash(&mut identities);
        }
    }
    let following = matches!(c.phase, Phase::Ready { .. })
        && c.thread.turn().run().is_some()
        && matches!(
            live(s).app.remote.feeds.get(id),
            Some(Job::Busy(_) | Job::Wait(_))
        );
    let pending = following
        .then(|| match c.thread.turn() {
            Turn::Queued(_) => Some("Queued on Boat…"),
            Turn::Stopping(_) => Some("Stopping turn…"),
            Turn::Finishing(_) => Some("Receiving final updates…"),
            Turn::Following(_)
                if !c
                    .thread
                    .lines
                    .iter()
                    .rev()
                    .take_while(|l| l.speaker != Speaker::You)
                    .any(|l| {
                        (!peaceful && l.speaker == Speaker::Tool(ToolState::Running))
                            || (l.partial && line_visible(l, peaceful))
                    }) =>
            {
                Some("Working on VM…")
            }
            _ => None,
        })
        .flatten();
    let clearance = crate::composer::clearance();
    pending.is_some().hash(&mut identities);
    (clearance.round() as u32).hash(&mut identities);
    let viewport = col()
        .key(format!("remote-transcript-{owner}"))
        .role("region")
        .label("Remote conversation")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true });
    let l = live(s);
    if matches!(&l.remote.open_when_ready, Some((owner, super::checkout::Open::Native(caelum_core::remote::native::SessionIntent::New, _) | super::checkout::Open::Pi)) if owner == id)
    {
        return viewport;
    }
    if count == 0 && pending.is_none() {
        if super::setup::Dock::for_checkout(l, id, c) == super::setup::Dock::Setup {
            return viewport;
        }
        return viewport.child(
            col()
                .w_full()
                .max_w(crate::theme::READING_WIDTH)
                .grow(1.)
                .justify_center()
                .pb(clearance)
                .px(padding)
                .child(ui::empty(c.title(), c.thread.provider.name(), k).py(0.)),
        );
    }
    let kit = k.clone();
    let keys = id.to_owned();
    let builders = keys.clone();
    let thread = owner.to_owned();
    let rows_owner = thread.clone();
    let mut viewport = viewport;
    let mut far = false;
    if l.remote
        .mounted
        .as_ref()
        .is_some_and(|(key, _)| key == owner)
        && let Some(e) = l.remote.editors.get(owner)
    {
        let position = e.reading.clone();
        let key = thread.clone();
        far = e.far_from_bottom;
        viewport = viewport
            .on_scroll_offset(move |p| position.set(p))
            .on_far_from_bottom_if(160., None, move |s: &mut Workspace, far| {
                let Some(editor) = live_mut(s).remote.editors.get_mut(&key) else {
                    return false;
                };
                std::mem::replace(&mut editor.far_from_bottom, far) != far
            });
    }
    let key_lines = visible.clone();
    let tail = count + usize::from(pending.is_some());
    let rows_session = session.clone();
    let viewport = viewport
        .child(
            col()
                .key(format!("remote-rows-{owner}"))
                .w_full()
                .max_w(crate::theme::READING_WIDTH)
                .growth(rune::GrowthSpec::default())
                .virtual_rows(
                    tail + 1,
                    92.0,
                    move |s: &Workspace, i| {
                        if i == tail {
                            return format!("remote-tail-{thread}").into();
                        }
                        if i == count {
                            return format!("remote-progress-{thread}").into();
                        }
                        if let Some(Entry::Work(group)) = key_lines.get(i) {
                            return format!("remote-work-{thread}-{}", group.key).into();
                        }
                        if let Some(Entry::Line(index) | Entry::Step(index)) = key_lines.get(i)
                            && let Some(c) = live(s).app.remote.saved.checkouts.get(&keys)
                            && c.thread.editor_key(&keys) == thread
                            && let Some(line) = c.thread.lines.get(*index)
                        {
                            let id = line_key(line, *index);
                            return format!("remote-line-{thread}-{id}").into();
                        }
                        format!("remote-row-{thread}-{i}").into()
                    },
                    move |s: &Workspace, i| {
                        if i == tail {
                            return rune::el().w_full().h(clearance).a11y_hidden();
                        }
                        let Some(c) = live(s)
                            .app
                            .remote
                            .saved
                            .checkouts
                            .get(&builders)
                            .filter(|c| c.thread.editor_key(&builders) == rows_owner)
                        else {
                            return col();
                        };
                        if i == count
                            && let Some(label) = pending
                        {
                            return row()
                                .w_full()
                                .px(padding)
                                .py(density.row_py)
                                .gap(7.)
                                .center_y()
                                .role("status")
                                .label(label)
                                .child(icon(&ui::CLOCK, 14.).color(kit.c.icon_muted))
                                .child(ui::busy_text(label, kit.ty.small_medium, &kit));
                        }
                        let Some(e) = visible.get(i) else {
                            return col();
                        };
                        let answer = |l: &Line, line_index, who| {
                            reply(
                                s,
                                &kit,
                                &l.text,
                                (who != c.thread.provider.name()).then_some(who),
                                l.partial && following,
                                reduced,
                                line_owner(&builders, &rows_owner, l, line_index),
                                format!("copy-{}", line_id(&rows_owner, l, line_index)),
                            )
                        };
                        let body = match *e {
                            Entry::History(i) => match entries(&c.thread).get(i) {
                                Some(Message::User(v)) => user(
                                    s,
                                    &kit,
                                    density,
                                    &format!("remote-{rows_owner}-history-{i}"),
                                    v,
                                    history_owner(&builders, &rows_owner, i),
                                ),
                                Some(Message::Assistant(v)) => reply(
                                    s,
                                    &kit,
                                    v,
                                    Some("Assistant · local history"),
                                    false,
                                    reduced,
                                    history_owner(&builders, &rows_owner, i),
                                    format!("copy-remote-{rows_owner}-history-{i}"),
                                ),
                                None => return col(),
                            },
                            Entry::Boundary => row()
                                .w_full()
                                .center_y()
                                .gap(10.0)
                                .child(ui::divider(&kit).min_w(0.0).grow(1.0))
                                .child(ui::caption("Continued on VM", &kit))
                                .child(ui::divider(&kit).min_w(0.0).grow(1.0)),
                            Entry::Work(ref group) => {
                                let id = builders.clone();
                                let owner = rows_owner.clone();
                                let running = group
                                    .counts
                                    .running
                                    .filter(|_| following)
                                    .and_then(|i| c.thread.lines.get(i))
                                    .map(|line| group::Running {
                                        label: if line.speaker == Speaker::ReasoningSummary {
                                            "Thinking".into()
                                        } else {
                                            caelum_core::application::presentation::tool_action(
                                                &line.text,
                                                line.tool_detail.as_deref(),
                                            )
                                        },
                                        started_at: line.started_at,
                                    });
                                return group.view(
                                    &kit,
                                    padding,
                                    density,
                                    running,
                                    format!("vm-work-{owner}-{}", group.key),
                                    move |s, group| toggle(s, &id, &owner, group),
                                );
                            }
                            Entry::Line(line_index) | Entry::Step(line_index) => {
                                let Some(l) = c.thread.lines.get(line_index) else {
                                    return col();
                                };
                                match l.speaker {
                                    Speaker::You => user(
                                        s,
                                        &kit,
                                        density,
                                        &line_id(&rows_owner, l, line_index),
                                        &l.text,
                                        line_owner(&builders, &rows_owner, l, line_index),
                                    ),
                                    Speaker::Codex => answer(l, line_index, "Codex"),
                                    Speaker::Pi => answer(l, line_index, "Pi"),
                                    Speaker::Antigravity => answer(l, line_index, "Antigravity"),
                                    Speaker::OpenCode => answer(l, line_index, "OpenCode"),
                                    Speaker::Tool(state) => activity::tool(
                                        s,
                                        &kit,
                                        &builders,
                                        &rows_owner,
                                        l,
                                        state,
                                        following,
                                    ),
                                    Speaker::ReasoningSummary => activity::summary(
                                        s,
                                        &kit,
                                        &builders,
                                        &rows_owner,
                                        l,
                                        line_index,
                                        following,
                                    ),
                                    Speaker::Outcome(end) => row()
                                        .w_full()
                                        .center_y()
                                        .gap(6.0)
                                        .child(ui::outcome(
                                            match end {
                                                TurnEnd::Finished => Outcome::Success,
                                                TurnEnd::Failed => Outcome::Failure,
                                                TurnEnd::Interrupted => Outcome::Interrupted,
                                                TurnEnd::Other => Outcome::Neutral,
                                            },
                                            &kit,
                                        ))
                                        .child(ui::caption(end.label(), &kit)),
                                    Speaker::Activity => row()
                                        .w_full()
                                        .center_y()
                                        .gap(7.0)
                                        .child(icon(&ui::CLOCK, 12.0).color(kit.c.icon_muted))
                                        .child(
                                            ui::caption(&l.text, &kit).min_w(0.0).selectable(true),
                                        ),
                                }
                            }
                        };
                        let mut content = col().w_full().px(padding).py(density.row_py);
                        if let Entry::Line(index) = *e
                            && let Some(mark) = live(s).catchup.get(&rows_session)
                            && mark.reply == line_key(&c.thread.lines[index], index)
                        {
                            content = content.child(mark.divider(rows_session.clone(), &kit));
                        }
                        let body = content.child(body);
                        if matches!(e, Entry::Step(_)) {
                            group::nested(body, padding, density, &kit)
                        } else {
                            body
                        }
                    },
                )
                .virtual_overscan(0.5, 0.1)
                .virtual_rows_version(identities.finish()),
        )
        .scroll_bar(k);
    crate::live::wrap_with_jump(
        viewport,
        l,
        "remote",
        session,
        far,
        following,
        (clearance + 12.).max(16.),
        k,
    )
}

fn user(
    s: &Workspace,
    k: &Kit,
    density: theme::Density,
    id: &str,
    message: &str,
    owner: impl Hash,
) -> El {
    ui::prompt(
        s,
        k,
        density,
        id,
        message.to_owned(),
        |source| crate::diagrams::chat_markdown(s, k, owner, source),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn reply(
    s: &Workspace,
    k: &Kit,
    message: &str,
    who: Option<&str>,
    partial: bool,
    reduced: bool,
    owner: impl Hash,
    copy_key: String,
) -> El {
    let copy = message.to_owned();
    let feedback_key = copy_key.clone();
    let reveal = s.copy_feedback.is_active(&copy_key, s.clock)
        || live(s)
            .focus_key
            .as_ref()
            .is_some_and(|key| key.ends_with(&copy_key));
    col()
        .w_full()
        .hover_group()
        .gap(6.0)
        .children(
            if partial { Some("Responding…") } else { who }.map(|label| {
                row()
                    .w_full()
                    .center_y()
                    .gap(7.0)
                    .child(icon(&ui::MATRIX, 12.0).color(k.c.icon_muted).a11y_hidden())
                    .child(ui::caption(label, k))
            }),
        )
        .child(
            crate::diagrams::chat_markdown(s, k, owner, message)
                .selectable(true)
                .streaming(partial)
                .reveal(if reduced { 0.0 } else { 0.12 })
                .render(&theme::markdown(k)),
        )
        .child(
            crate::copy_feedback::button(s, &copy_key, "Copy response")
                .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                    crate::copy_feedback::text(s, tx, feedback_key.clone(), copy.clone());
                })
                .build(k)
                .key(copy_key)
                .self_start()
                .group_motion(k.motion.control, k.motion.control)
                .group_opacity(if reveal { 1.0 } else { 0.0 }, 1.0),
        )
}

mod activity;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaceful_mode_keeps_failed_remote_tools_and_outcomes_visible() {
        let failed = Line::new(Speaker::Tool(ToolState::Failed), "Bash");
        let complete = Line::new(Speaker::Tool(ToolState::Complete), "Bash");
        let reasoning = Line::new(Speaker::ReasoningSummary, "Checking the route");
        let outcome = Line::new(Speaker::Outcome(TurnEnd::Interrupted), "Turn stopped");

        assert!(line_visible(&failed, true));
        assert!(!line_visible(&complete, true));
        assert!(!line_visible(&reasoning, true));
        assert!(line_visible(&outcome, true));
        assert!(line_visible(&complete, false));
    }
}
