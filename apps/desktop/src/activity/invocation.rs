//! Reuse the input-dependent part of mounted tool rows across output and clock ticks.
use super::RowKey;
use caelum_core::application::{Entry, presentation::ToolCall};
use std::{
    borrow::Cow,
    cell::{OnceCell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

const MAX_CALLS: usize = 48;
const MAX_BYTES: usize = 4 * 1024 * 1024;

thread_local! {
    static CALLS: RefCell<VecDeque<Rc<Invocation>>> = const { RefCell::new(VecDeque::new()) };
}

pub(super) struct Invocation {
    inputs: (u64, u64),
    bytes: usize,
    pub owner: RowKey,
    pub header: Rc<str>,
    pub icon: Rc<str>,
    pub call: ToolCall,
    counts: OnceCell<(usize, usize)>,
}

impl Invocation {
    pub fn for_entry(index: usize, id: Cow<'_, str>, entry: &Entry) -> Rc<Self> {
        // History reconciliation can replace an invocation under the same row ID.
        // Output, errors and the running clock are read separately on every frame.
        let inputs = rune::memo::digest(&(
            std::mem::discriminant(&entry.kind()),
            entry.complete(),
            entry.background(),
            &entry.name,
            &entry.input,
            &entry.text,
            &entry.metadata,
        ));
        CALLS.with_borrow_mut(|calls| {
            if let Some(i) = calls
                .iter()
                .position(|item| item.owner.0 == index && item.owner.1 == id)
            {
                let previous = calls.remove(i).unwrap();
                if previous.inputs == inputs {
                    calls.push_front(previous.clone());
                    return previous;
                }
            }
            let item = Rc::new(Self::new(
                (index, id.into_owned()),
                inputs,
                ToolCall::from_entry(entry),
            ));
            if item.bytes <= MAX_BYTES {
                let mut used = item.bytes;
                let keep = calls
                    .iter()
                    .take(MAX_CALLS - 1)
                    .take_while(|cached| {
                        used += cached.bytes;
                        used <= MAX_BYTES
                    })
                    .count();
                calls.truncate(keep);
                calls.push_front(item.clone());
            }
            item
        })
    }

    fn new(owner: RowKey, inputs: (u64, u64), call: ToolCall) -> Self {
        let (index, id) = &owner;
        let header: Rc<str> = format!("tool-{index}-{id}").into();
        let icon: Rc<str> = format!("tool-icon-{index}-{id}").into();
        let bytes = id.capacity()
            + header.len()
            + icon.len()
            + call.name.capacity()
            + call.summary.capacity()
            + call.command.as_ref().map_or(0, String::capacity)
            + call.fetch.as_ref().map_or(0, |f| f.url.capacity())
            + call.arguments.capacity()
            + call.patch.capacity()
            + (call.paths.capacity() + call.details.capacity()) * size_of::<String>()
            + call
                .paths
                .iter()
                .chain(&call.details)
                .map(String::capacity)
                .sum::<usize>();
        Self {
            inputs,
            bytes,
            owner,
            header,
            icon,
            call,
            counts: OnceCell::new(),
        }
    }

    pub fn patch_counts(&self) -> (usize, usize) {
        *self.counts.get_or_init(|| {
            let (mut added, mut removed) = (0, 0);
            for line in self.call.patch.lines() {
                if line.starts_with('+') && !line.starts_with("+++") {
                    added += 1;
                } else if line.starts_with('-') && !line.starts_with("---") {
                    removed += 1;
                }
            }
            (added, removed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_core::application::{EntryKind, presentation::Outcome};
    use serde_json::json;

    fn invocation(entry: &Entry) -> Rc<Invocation> {
        Invocation::for_entry(0, entry.id.as_str().into(), entry)
    }

    #[test]
    fn clock_and_output_are_live_but_changed_inputs_replace_the_invocation() {
        let mut entry = Entry::new("run".into(), EntryKind::Tool, String::new(), false);
        entry.name = "bash".into();
        entry.started_at = Some(1_000);
        entry.input = json!({"command":"cargo test"}).to_string();
        let first = invocation(&entry);
        assert_eq!(first.call.result(&entry, 2_000).elapsed_ms, Some(1_000));
        entry.output = "updated".into();
        let next = invocation(&entry);
        assert!(Rc::ptr_eq(&first, &next));
        let result = next.call.result(&entry, 3_000);
        assert_eq!(result.elapsed_ms, Some(2_000));
        assert_eq!(result.output, "updated");
        entry.error = "failed".into();
        assert_eq!(next.call.result(&entry, 3_000).outcome, Outcome::Failure);
        entry.input = json!({"command":"cargo lint"}).to_string();
        assert_eq!(invocation(&entry).call.summary, "cargo lint");
        entry.metadata = json!({"cwd":"/other"});
        assert_eq!(invocation(&entry).call.details, ["/other"]);
    }
}
