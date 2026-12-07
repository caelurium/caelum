use std::{path::PathBuf, sync::mpsc};

use super::super::model::{AutomationSpec, Trigger};
use super::{Occurrence, WorkerOutcome};

pub(crate) enum Command {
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
