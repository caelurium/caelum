use std::{path::PathBuf, sync::mpsc};

use super::super::model::{AutomationSpec, Trigger};
use super::{Occurrence, WorkerOutcome};

pub(crate) enum Command {
    OrphanCleanup(bool),
    Mark {
        id: String,
        read: bool,
        archived: bool,
    },
    Retry(String),
    Cancel(String),
    Save {
        project: PathBuf,
        id: Option<String>,
        spec: AutomationSpec,
    },
    Pause {
        project: PathBuf,
        id: String,
        paused: bool,
    },
    Delete {
        project: PathBuf,
        id: String,
    },
    RunNow {
        project: PathBuf,
        id: String,
    },
}

pub(crate) enum Inbound {
    Register(
        Box<super::super::retention::Record>,
        mpsc::SyncSender<Result<(), String>>,
    ),
    Storage(super::super::retention::Request),
    Reserve(String, mpsc::SyncSender<Result<(), String>>),
    Released,
    Scanned(Vec<super::super::RetainedCheckout>, Vec<String>),
    Command(Command, Option<mpsc::SyncSender<()>>),
    Shutdown,
    Completed {
        run_id: String,
        outcome: WorkerOutcome,
    },
    Polled {
        definition_id: String,
        trigger: Trigger,
        generation: u64,
        started_ms: i64,
        result: Result<Vec<Occurrence>, String>,
    },
}
