//! One bounded worker and shared memory budget for fence detection and diagram rendering.

use super::fences::{Plan, plan};
use super::render::{MAX_SOURCE_BYTES, Palette, Rendered, render};
use rune::Waker;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

const MAX_ENTRIES: usize = 32;
const MAX_BYTES: usize = 64 * 1024 * 1024;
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
            image_input: MAX_SOURCE_BYTES,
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

struct Entry {
    source: Arc<str>,
    value: Value,
    bytes: usize,
    used: u64,
    commit: u64,
}

struct Job {
    key: Key,
    source: Arc<str>,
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
    commit: u64,
    pending: usize,
    waiting_for_capacity: bool,
    // Taken by the first successful enqueue, before releasing the state lock.
    receiver: Option<Receiver<Message>>,
}

enum Lookup {
    Ready(Ready),
    Pending,
    Invalid,
    Miss,
    Collision,
}

impl State {
    fn lookup(&mut self, key: Key, source: &str, now: u64) -> Lookup {
        self.commit = self.commit.max(now);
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

    fn touch(&mut self, key: Key, now: u64) -> &mut Entry {
        self.clock = self.clock.wrapping_add(1);
        let entry = self.entries.get_mut(&key).expect("cached entry");
        entry.used = self.clock;
        entry.commit = entry.commit.max(now);
        entry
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
        let inserting = !self.entries.contains_key(&slot);
        while (inserting && self.entries.len() >= limits.entries)
            || self.bytes.saturating_add(cost) > limits.bytes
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

    fn schedule(
        &mut self,
        key: Key,
        source: &str,
        now: u64,
        replacing_image: bool,
        limits: Limits,
        queue: &SyncSender<Message>,
    ) -> Option<Receiver<Message>> {
        if self.pending >= limits.jobs {
            self.waiting_for_capacity = true;
            return None;
        }
        let cost = key.cost();
        if !self.make_room(cost, now, limits, key) {
            return None;
        }
        let source = Arc::<str>::from(source);
        let job = Job {
            key,
            source: source.clone(),
        };
        if queue.try_send(Message::Work(job)).is_err() {
            return None;
        }
        self.pending += 1;
        self.clock = self.clock.wrapping_add(1);
        self.bytes += cost;
        self.entries.insert(
            key,
            Entry {
                source,
                value: Value::Pending { replacing_image },
                bytes: cost,
                used: self.clock,
                commit: self.commit,
            },
        );
        self.receiver.take()
    }

    fn finish(&mut self, job: &Job, ready: Option<Ready>, limits: Limits) -> bool {
        let Some(entry) = self.entries.get(&job.key) else {
            return false;
        };
        let Value::Pending { replacing_image } = entry.value else {
            return false;
        };
        // Each enqueue owns a fresh allocation, even for a retry of the same key.
        if !Arc::ptr_eq(&entry.source, &job.source) {
            return false;
        }
        let extra = ready.as_ref().map_or(0, Ready::bytes);
        let oversized = entry.bytes.saturating_add(extra) > limits.bytes;
        // The pending slot already accounts for its source. Only grow it by the
        // result; retry later if the protected working set blocks that growth.
        if !oversized && extra > 0 && !self.make_room(extra, self.commit, limits, job.key) {
            self.remove(job.key);
            return false;
        }
        let entry = self.touch(job.key, self.commit);
        if let Some(ready) = ready.filter(|_| !oversized) {
            entry.value = Value::Ready(ready);
            entry.bytes += extra;
            self.bytes += extra;
            true
        } else {
            entry.value = Value::Invalid;
            replacing_image && !oversized
        }
    }

    fn prefix_plan(&mut self, markdown: &str, now: u64) -> Option<Plan> {
        let mut best: Option<Key> = None;
        for (key, entry) in &self.entries {
            if key.len >= markdown.len()
                || best.is_some_and(|best| key.len <= best.len)
                || !matches!(entry.value, Value::Ready(Ready::Plan(_)))
            {
                continue;
            }
            let old = entry.source.as_ref();
            if !old.ends_with('\n') && markdown.as_bytes().get(old.len()) != Some(&b'\n') {
                continue;
            }
            if markdown.starts_with(old) {
                best = Some(*key);
            }
        }
        match &self.touch(best?, now).value {
            Value::Ready(Ready::Plan(plan)) => Some(plan.clone()),
            _ => None,
        }
    }

    fn palette_fallback(&mut self, key: Key, source: &str, now: u64) -> Option<Rendered> {
        let (fallback, _) = self
            .entries
            .iter()
            .filter(|(entry_key, entry)| {
                entry_key.digest == key.digest
                    && **entry_key != key
                    && matches!(entry.value, Value::Ready(Ready::Image(_)))
                    && entry.source.as_ref() == source
            })
            .max_by_key(|(_, entry)| entry.used)?;
        match &self.touch(*fallback, now).value {
            Value::Ready(Ready::Image(image)) => Some(image.clone()),
            _ => None,
        }
    }
}

struct Inner {
    state: Mutex<State>,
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
            state: Mutex::new(State {
                receiver: Some(receiver),
                ..State::default()
            }),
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

    pub(super) fn trim(&self, commit: u64, budget: usize) {
        let mut state = self.inner.lock();
        while state.bytes > budget {
            let Some(victim) = state
                .entries
                .iter()
                .filter(|(_, entry)| {
                    commit.saturating_sub(entry.commit) > 1
                        && matches!(entry.value, Value::Ready(Ready::Image(_)))
                })
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            state.remove(victim);
        }
    }

    fn image_at(&self, source: &str, palette: Palette, now: u64) -> Option<Rendered> {
        if source.len() > self.inner.limits.image_input || source.trim().is_empty() {
            return None;
        }
        match self.request(Key::image(source, palette), source, now)? {
            Ready::Image(image) => Some(image),
            Ready::Plan(_) => None,
        }
    }

    fn fences_at(&self, markdown: &str, now: u64) -> Option<Plan> {
        if markdown.len() > self.inner.limits.markdown_input || markdown.trim().is_empty() {
            return None;
        }
        match self.request(Key::fences(markdown), markdown, now)? {
            Ready::Plan(plan) => Some(plan),
            Ready::Image(_) => None,
        }
    }

    fn request(&self, key: Key, source: &str, now: u64) -> Option<Ready> {
        let mut state = self.inner.lock();
        let missing = match state.lookup(key, source, now) {
            Lookup::Ready(ready) => return Some(ready),
            Lookup::Collision => return None,
            // A failed theme switch must stop showing the old bitmap. A
            // partial Markdown update can still use a complete prefix.
            Lookup::Invalid if matches!(key.kind, Kind::Image(_)) => return None,
            Lookup::Invalid | Lookup::Pending => false,
            Lookup::Miss => true,
        };
        let fallback = match key.kind {
            Kind::Image(_) => state.palette_fallback(key, source, now).map(Ready::Image),
            Kind::Fences => state.prefix_plan(source, now).map(Ready::Plan),
        };
        if missing
            && let Some(receiver) = state.schedule(
                key,
                source,
                now,
                matches!(fallback, Some(Ready::Image(_))),
                self.inner.limits,
                &self.inner.sender,
            )
        {
            drop(state);
            self.start_worker(receiver);
        }
        fallback
    }

    fn start_worker(&self, receiver: Receiver<Message>) {
        let weak = Arc::downgrade(&self.inner);
        if thread::Builder::new()
            .name("caelum-diagrams".into())
            .spawn(move || work(weak, receiver))
            .is_err()
        {
            let mut state = self.inner.lock();
            for entry in state.entries.values_mut() {
                if matches!(entry.value, Value::Pending { .. }) {
                    entry.value = Value::Invalid;
                }
            }
            state.pending = 0;
        }
    }

    #[cfg(test)]
    fn settle(&self) {
        if self.inner.lock().receiver.is_none() {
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
