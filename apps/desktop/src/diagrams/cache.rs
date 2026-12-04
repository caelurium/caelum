//! One bounded worker and shared memory budget for fence detection and diagram rendering.

use super::fences::{Plan, plan};
use super::render::{Palette, Rendered, render};
use rune::Waker;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
};

const MAX_ENTRIES: usize = 32;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_DIAGRAM_INPUT_BYTES: usize = 64 * 1024;
const MAX_JOBS: usize = 16;
const ENTRY_OVERHEAD: usize = 128;

type Renderer = Arc<dyn Fn(&str, Palette) -> Option<Rendered> + Send + Sync>;
type Planner = Arc<dyn Fn(&str) -> Option<Plan> + Send + Sync>;

#[derive(Clone, Copy)]
struct Limits {
    entries: usize,
    bytes: usize,
    image_input: usize,
    markdown_input: usize,
    jobs: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            entries: MAX_ENTRIES,
            bytes: MAX_BYTES,
            image_input: MAX_DIAGRAM_INPUT_BYTES,
            markdown_input: super::fences::MAX_MARKDOWN,
            jobs: MAX_JOBS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Image(Palette),
    Fences,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    digest: u64,
    len: usize,
    kind: Kind,
}

impl Key {
    fn image(source: &str, palette: Palette) -> Self {
        Self::new(source, Kind::Image(palette))
    }

    fn fences(markdown: &str) -> Self {
        Self::new(markdown, Kind::Fences)
    }

    fn new(text: &str, kind: Kind) -> Self {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hash);
        Self {
            digest: hash.finish(),
            len: text.len(),
            kind,
        }
    }

    fn cost(self) -> usize {
        self.len.saturating_add(ENTRY_OVERHEAD)
    }
}

#[derive(Clone)]
enum Ready {
    Image(Rendered),
    Plan(Plan),
}

impl Ready {
    fn bytes(&self) -> usize {
        match self {
            Self::Image(rendered) => rendered.image.size().map_or(0, decoded_bytes),
            Self::Plan(plan) => plan.bytes(),
        }
    }
}

/// `ImageCache` keeps an RGBA mip chain down to 1x1, not just the base bitmap.
fn decoded_bytes([width, height]: [u32; 2]) -> usize {
    let (mut width, mut height) = (width as usize, height as usize);
    let mut total = 0usize;
    loop {
        total = total.saturating_add(width.saturating_mul(height).saturating_mul(4));
        if width == 1 && height == 1 {
            return total;
        }
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
}

enum Value {
    Pending { replacing_image: bool },
    Ready(Ready),
    Invalid,
}

impl Value {
    fn bytes(&self) -> usize {
        match self {
            Self::Ready(ready) => ready.bytes(),
            Self::Pending { .. } | Self::Invalid => 0,
        }
    }
}

struct Entry {
    source: Arc<str>,
    value: Value,
    bytes: usize,
    used: u64,
    commit: u64,
    attempt: u64,
}

struct Job {
    key: Key,
    source: Arc<str>,
    attempt: u64,
}

enum Message {
    Work(Job),
    #[cfg(test)]
    Drain(mpsc::Sender<()>),
}

#[derive(Default)]
struct State {
    entries: HashMap<Key, Entry>,
    bytes: usize,
    clock: u64,
    next_attempt: u64,
    commit: u64,
    pending: usize,
    waiting_for_capacity: bool,
    started: bool,
}

enum Lookup {
    Ready(Ready),
    Pending,
    Invalid,
    Miss,
    Collision,
}

impl State {
    fn advance(&mut self, now: u64) {
        self.commit = self.commit.max(now);
    }

    fn lookup(&mut self, key: Key, source: &str, now: u64) -> Lookup {
        self.clock = self.clock.wrapping_add(1);
        let clock = self.clock;
        let Some(entry) = self.entries.get_mut(&key) else {
            return Lookup::Miss;
        };
        if entry.source.as_ref() != source {
            return Lookup::Collision;
        }
        entry.used = clock;
        entry.commit = entry.commit.max(now);
        match &entry.value {
            Value::Ready(ready) => Lookup::Ready(ready.clone()),
            Value::Pending { .. } => Lookup::Pending,
            Value::Invalid => Lookup::Invalid,
        }
    }

    fn touch(&mut self, key: Key, now: u64) {
        self.clock = self.clock.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.used = self.clock;
            entry.commit = entry.commit.max(now);
        }
    }

    fn remove(&mut self, key: Key) {
        if let Some(entry) = self.entries.remove(&key) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
    }

    /// Don't evict an image this view is drawing to make room for its next diagram.
    fn keep(&self, slot: Key, key: Key, entry: &Entry, now: u64) -> bool {
        if let (Kind::Image(wanted), Kind::Image(have)) = (slot.kind, key.kind)
            && wanted != have
        {
            return false;
        }
        now > 0 && entry.commit == now
    }

    fn make_room(&mut self, cost: usize, now: u64, limits: Limits, slot: Key) -> bool {
        if cost > limits.bytes {
            return false;
        }
        while self.entries.len() >= limits.entries || self.bytes.saturating_add(cost) > limits.bytes
        {
            let victim = self
                .entries
                .iter()
                .filter(|(key, entry)| **key != slot && !self.keep(slot, **key, entry, now))
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| *key);
            let Some(victim) = victim else {
                return false;
            };
            self.remove(victim);
        }
        true
    }

    fn insert(
        &mut self,
        key: Key,
        source: &str,
        value: Value,
        attempt: u64,
        now: u64,
        limits: Limits,
    ) -> bool {
        let cost = key.cost().saturating_add(value.bytes());
        if !self.make_room(cost, now, limits, key) {
            return false;
        }
        self.clock = self.clock.wrapping_add(1);
        self.bytes = self.bytes.saturating_add(cost);
        self.entries.insert(
            key,
            Entry {
                source: Arc::from(source),
                value,
                bytes: cost,
                used: self.clock,
                commit: self.commit.max(now),
                attempt,
            },
        );
        true
    }

    fn schedule(
        &mut self,
        key: Key,
        source: &str,
        now: u64,
        limits: Limits,
        queue: &SyncSender<Message>,
    ) -> bool {
        if self.pending >= limits.jobs {
            self.waiting_for_capacity = true;
            return false;
        }
        let attempt = self.next_attempt;
        self.next_attempt = self.next_attempt.wrapping_add(1);
        let replacing_image =
            matches!(key.kind, Kind::Image(_)) && self.other_palette(key, source).is_some();
        if !self.insert(
            key,
            source,
            Value::Pending { replacing_image },
            attempt,
            now,
            limits,
        ) {
            return false;
        }
        let job = Job {
            key,
            source: self.entries[&key].source.clone(),
            attempt,
        };
        match queue.try_send(Message::Work(job)) {
            Ok(()) => {
                self.pending = self.pending.saturating_add(1);
                true
            }
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.remove(key);
                false
            }
        }
    }

    fn finish(&mut self, job: &Job, ready: Option<Ready>, limits: Limits) -> bool {
        let Some(entry) = self.entries.get(&job.key) else {
            return false;
        };
        let Value::Pending { replacing_image } = entry.value else {
            return false;
        };
        if entry.attempt != job.attempt {
            return false;
        }
        let Some(ready) = ready else {
            let cost = job.key.cost();
            let entry = self.entries.get_mut(&job.key).expect("entry checked");
            self.bytes = self.bytes.saturating_sub(entry.bytes).saturating_add(cost);
            entry.value = Value::Invalid;
            entry.bytes = cost;
            self.clock = self.clock.wrapping_add(1);
            entry.used = self.clock;
            entry.commit = self.commit;
            return replacing_image;
        };
        let source = entry.source.clone();
        let attempt = job.attempt;
        self.remove(job.key);
        if job.key.cost().saturating_add(ready.bytes()) > limits.bytes {
            self.insert(
                job.key,
                &source,
                Value::Invalid,
                attempt,
                self.commit,
                limits,
            );
            return false;
        }
        // If the result fits the budget but not beside the protected working set, leave it out;
        // a later request after the view changes may render it again.
        self.insert(
            job.key,
            &source,
            Value::Ready(ready),
            attempt,
            self.commit,
            limits,
        )
    }

    fn prefix_plan(&self, markdown: &str, exact: Key) -> Option<Key> {
        let mut best: Option<Key> = None;
        for (key, entry) in &self.entries {
            if !matches!(key.kind, Kind::Fences)
                || *key == exact
                || !matches!(entry.value, Value::Ready(Ready::Plan(_)))
            {
                continue;
            }
            let old = entry.source.as_ref();
            if old.len() >= markdown.len() || !markdown.starts_with(old) {
                continue;
            }
            if !old.ends_with('\n') && markdown.as_bytes().get(old.len()) != Some(&b'\n') {
                continue;
            }
            if best.is_none_or(|best| old.len() > best.len) {
                best = Some(*key);
            }
        }
        best
    }

    fn plan(&self, key: Key) -> Option<Plan> {
        match self.entries.get(&key).map(|entry| &entry.value) {
            Some(Value::Ready(Ready::Plan(plan))) => Some(plan.clone()),
            _ => None,
        }
    }

    fn other_palette(&self, key: Key, source: &str) -> Option<Key> {
        self.entries
            .iter()
            .filter(|(entry_key, entry)| {
                entry_key.digest == key.digest
                    && **entry_key != key
                    && matches!(entry_key.kind, Kind::Image(_))
                    && entry.source.as_ref() == source
                    && matches!(entry.value, Value::Ready(Ready::Image(_)))
            })
            .max_by_key(|(_, entry)| entry.used)
            .map(|(entry_key, _)| *entry_key)
    }

    fn palette_fallback(&mut self, key: Key, source: &str, now: u64) -> Option<Rendered> {
        let fallback = self.other_palette(key, source)?;
        self.touch(fallback, now);
        match self.entries.get(&fallback).map(|entry| &entry.value) {
            Some(Value::Ready(Ready::Image(image))) => Some(image.clone()),
            _ => None,
        }
    }
}

struct Inner {
    state: Mutex<State>,
    queue: Mutex<Option<Receiver<Message>>>,
    sender: SyncSender<Message>,
    wake: Waker,
    renderer: Renderer,
    planner: Planner,
    limits: Limits,
    changed: AtomicBool,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn signal(&self) {
        if !self.changed.swap(true, Ordering::AcqRel) {
            (self.wake)();
        }
    }

    fn invalidate_pending(&self, state: &mut State) {
        for entry in state.entries.values_mut() {
            if matches!(entry.value, Value::Pending { .. }) {
                let cost = entry.source.len().saturating_add(ENTRY_OVERHEAD);
                state.bytes = state.bytes.saturating_sub(entry.bytes).saturating_add(cost);
                entry.value = Value::Invalid;
                entry.bytes = cost;
            }
        }
        state.pending = 0;
    }
}

#[derive(Clone)]
pub(super) struct Cache {
    inner: Arc<Inner>,
}

impl Cache {
    pub(super) fn new(wake: Waker) -> Self {
        Self::build(wake, Arc::new(render), Arc::new(plan), Limits::default())
    }

    fn build(wake: Waker, renderer: Renderer, planner: Planner, limits: Limits) -> Self {
        let (sender, receiver) = mpsc::sync_channel(limits.jobs.max(1));
        let inner = Arc::new(Inner {
            state: Mutex::new(State::default()),
            queue: Mutex::new(Some(receiver)),
            sender,
            wake,
            renderer,
            planner,
            limits,
            changed: AtomicBool::new(false),
        });
        Self { inner }
    }

    pub(super) fn image(&self, source: &str, palette: Palette) -> Option<Rendered> {
        self.image_at(source, palette, rune::commit_generation())
    }

    pub(super) fn fences(&self, markdown: &str) -> Option<Plan> {
        self.fences_at(markdown, rune::commit_generation())
    }

    pub(super) fn poll(&self) -> bool {
        self.inner.changed.swap(false, Ordering::AcqRel)
    }

    fn image_at(&self, source: &str, palette: Palette, now: u64) -> Option<Rendered> {
        if source.len() > self.inner.limits.image_input || source.trim().is_empty() {
            return None;
        }
        let key = Key::image(source, palette);
        let mut schedule = false;
        let image = {
            let mut state = self.inner.lock();
            state.advance(now);
            match state.lookup(key, source, now) {
                Lookup::Ready(Ready::Image(image)) => Some(image),
                Lookup::Pending => state.palette_fallback(key, source, now),
                Lookup::Miss => {
                    let fallback = state.palette_fallback(key, source, now);
                    schedule =
                        state.schedule(key, source, now, self.inner.limits, &self.inner.sender);
                    fallback
                }
                Lookup::Ready(_) | Lookup::Invalid | Lookup::Collision => None,
            }
        };
        if schedule {
            self.ensure_worker();
        }
        image
    }

    fn fences_at(&self, markdown: &str, now: u64) -> Option<Plan> {
        if markdown.len() > self.inner.limits.markdown_input || markdown.trim().is_empty() {
            return None;
        }
        let key = Key::fences(markdown);
        let (fallback, schedule) = {
            let mut state = self.inner.lock();
            state.advance(now);
            let exact = match state.lookup(key, markdown, now) {
                Lookup::Ready(Ready::Plan(plan)) => return Some(plan),
                Lookup::Ready(_) | Lookup::Pending | Lookup::Invalid => true,
                Lookup::Collision => return None,
                Lookup::Miss => false,
            };
            let fallback = state.prefix_plan(markdown, key).and_then(|prefix| {
                state.touch(prefix, now);
                state.plan(prefix)
            });
            let schedule =
                !exact && state.schedule(key, markdown, now, self.inner.limits, &self.inner.sender);
            (fallback, schedule)
        };
        if schedule {
            self.ensure_worker();
        }
        fallback
    }

    fn ensure_worker(&self) {
        let receiver = {
            let mut state = self.inner.lock();
            if state.started {
                return;
            }
            state.started = true;
            let mut queue = self
                .inner
                .queue
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            queue.take()
        };
        let Some(receiver) = receiver else {
            return;
        };
        let weak = Arc::downgrade(&self.inner);
        if thread::Builder::new()
            .name("caelum-diagrams".into())
            .spawn(move || work(weak, receiver))
            .is_err()
        {
            let mut state = self.inner.lock();
            self.inner.invalidate_pending(&mut state);
        }
    }

    #[cfg(test)]
    fn settle(&self) {
        if self.inner.lock().started {
            let (tx, rx) = mpsc::channel();
            self.inner.sender.send(Message::Drain(tx)).unwrap();
            rx.recv_timeout(std::time::Duration::from_secs(5))
                .expect("diagram worker stalled");
        }
    }
}

fn work(weak: Weak<Inner>, receiver: Receiver<Message>) {
    for message in receiver {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        match message {
            Message::Work(job) => complete(&inner, job),
            #[cfg(test)]
            Message::Drain(done) => {
                let _ = done.send(());
            }
        }
    }
}

fn complete(inner: &Inner, job: Job) {
    let ready = catch_unwind(AssertUnwindSafe(|| match job.key.kind {
        Kind::Image(palette) => (inner.renderer)(&job.source, palette).map(Ready::Image),
        Kind::Fences => (inner.planner)(&job.source).map(Ready::Plan),
    }))
    .ok()
    .flatten();
    let changed = {
        let mut state = inner.lock();
        state.pending = state.pending.saturating_sub(1);
        state.finish(&job, ready, inner.limits) | std::mem::take(&mut state.waiting_for_capacity)
    };
    if changed {
        inner.signal();
    }
}

#[cfg(test)]
mod tests;
