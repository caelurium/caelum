//! Local checkout inventory has a different lifetime from Inbox history.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use super::executor::worktree::ownership::{self, Identity};
use crate::application::Workspace;

#[cfg(all(test, unix))]
mod tests;

pub(crate) struct Record {
    pub id: String,
    pub definition: String,
    pub name: String,
    pub project: String,
    pub root: PathBuf,
    pub identity: Option<Identity>,
    pub session: Option<String>,
    pub orphan: bool,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckoutStorage {
    pub automatic: bool,
    pub busy: bool,
    pub entries: Arc<[RetainedCheckout]>,
    pub removed: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetainedCheckout {
    pub id: String,
    pub definition: String,
    pub name: String,
    pub project: String,
    pub root: PathBuf,
    pub orphan: bool,
    pub bytes: Option<u64>,
    pub skip: Option<String>,
    pub(crate) head: Option<String>,
}

pub(crate) enum Request {
    Inspect,
    Remove(BTreeMap<String, String>),
    Orphans,
}

#[derive(Default)]
pub struct CheckoutActivity {
    paths: BTreeSet<PathBuf>,
    sessions: BTreeSet<String>,
}

pub(crate) type Guard = Arc<Mutex<Option<CheckoutActivity>>>;

impl CheckoutActivity {
    /// Snapshot in-memory activity only. All filesystem inspection runs on the worker.
    pub fn capture<'a>(app: &Workspace, terminals: impl Iterator<Item = &'a str>) -> Option<Self> {
        if !app.restored() || app.persistence_error().is_some() {
            return None;
        }
        let mut state = Self::default();
        state.paths.extend(terminals.map(PathBuf::from));
        let home = &app.home.draft;
        if !home.text.is_empty() || !home.attachments.is_empty() || app.home.attaching > 0 {
            state.paths.extend(home.project.iter().map(PathBuf::from));
            state
                .paths
                .extend(home.attachments.iter().map(|a| PathBuf::from(&a.path)));
        }
        state
            .paths
            .extend(app.active_project.iter().map(PathBuf::from));
        state
            .paths
            .extend(app.projects.iter().map(|p| PathBuf::from(&p.path)));
        state.paths.extend(
            app.runner
                .running_commands()
                .map(|(path, _)| PathBuf::from(path)),
        );
        for session in &app.sessions {
            if (!session.archived() && !session.forgotten())
                || session.working()
                || !session.queue.is_empty()
                || !session.shells.is_empty()
                || !session.background_tasks.is_empty()
                || !session.draft.is_empty()
                || !session.side_draft.is_empty()
                || !session.attachments.is_empty()
                || !session.side_attachments.is_empty()
                || session.failed_prompt.is_some()
                || session.attaching > 0
            {
                state.paths.insert(session.scope.project.clone().into());
                state.paths.extend(
                    session
                        .attachments
                        .iter()
                        .chain(&session.side_attachments)
                        .map(|a| PathBuf::from(&a.path)),
                );
                state.sessions.extend(session.remote_id.clone());
            }
        }
        Some(state)
    }
}

fn inactive(record: &Record, guard: &Guard) -> Result<(), String> {
    if record.active {
        return Err("Automation running or queued.".into());
    }
    let activity = guard
        .lock()
        .map_err(|_| "Cannot verify workspace activity.")?;
    let state = activity.as_ref().ok_or("Workspace unavailable.")?;
    if state
        .paths
        .iter()
        .any(|path| path.starts_with(&record.root))
        || record
            .session
            .as_ref()
            .is_some_and(|id| state.sessions.contains(id))
    {
        return Err("Open checkout, linked session or draft.".into());
    }
    Ok(())
}

fn usage(root: &Path) -> std::io::Result<u64> {
    let mut pending = vec![root.to_path_buf()];
    let mut total = 0_u64;
    while let Some(dir) = pending.pop() {
        for child in fs::read_dir(dir)? {
            let child = child?;
            let metadata = child.metadata()?;
            if metadata.is_dir() {
                pending.push(child.path());
            } else {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    Ok(total)
}

fn inspect(record: &Record, guard: &Guard, entry: &mut RetainedCheckout) -> Result<String, String> {
    let project = Path::new(&record.project);
    let Some(identity) = &record.identity else {
        return Err("Legacy checkout: original ownership unavailable.".into());
    };
    identity.verify(project, &record.root)?;
    entry.bytes = Some(usage(&record.root).map_err(|_| "Cannot measure all checkout files.")?);
    identity.idle()?;
    inactive(record, guard)?;
    ownership::review(&record.root, &ownership::filters(&record.root)?)
}

fn remove<R>(
    record: &Record,
    guard: &Guard,
    expected: &str,
    reserve: &impl Fn(&str) -> Result<R, String>,
) -> Result<(), String> {
    let project = Path::new(&record.project);
    let identity = record.identity.as_ref().ok_or("Unverified checkout.")?;
    identity.verify(project, &record.root)?;
    let filters = ownership::filters(&record.root)?;
    if ownership::review(&record.root, &filters)? != expected {
        return Err("Checkout revision changed since preview.".into());
    }
    let _reservation = reserve(&record.definition)?;
    identity.check_files(&record.root)?;
    // `git worktree remove` tolerates ignored files, so check again after
    // waiting for the scheduler, even though removal never uses --force.
    ownership::clean(&record.root, &filters)?;
    identity.idle()?;
    inactive(record, guard)?;
    ownership::remove(project, &record.root, &filters)
}

pub(crate) fn run<R>(
    records: Vec<Record>,
    guard: Guard,
    request: Request,
    reserve: impl Fn(&str) -> Result<R, String>,
) -> (Vec<RetainedCheckout>, Vec<String>) {
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    for record in records {
        let mut entry = RetainedCheckout {
            id: record.id.clone(),
            definition: record.definition.clone(),
            name: record.name.clone(),
            project: record.project.clone(),
            root: record.root.clone(),
            orphan: record.orphan,
            ..Default::default()
        };
        match inspect(&record, &guard, &mut entry) {
            Ok(head) => {
                let expected = match &request {
                    Request::Remove(reviewed) => reviewed.get(&record.id),
                    Request::Orphans if record.orphan => Some(&head),
                    _ => None,
                };
                if let Some(expected) = expected {
                    match remove(&record, &guard, expected, &reserve) {
                        Ok(()) => {
                            removed.push(record.id);
                            continue;
                        }
                        Err(reason) => entry.skip = Some(reason),
                    }
                } else {
                    entry.head = Some(head);
                }
            }
            Err(reason) => entry.skip = Some(reason),
        }
        kept.push(entry);
    }
    (kept, removed)
}
