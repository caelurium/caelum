use super::{Command, Event, Execute, Wake};
use crate::application::Task;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
        Arc,
    },
    thread::{self, JoinHandle},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
};

type Request = (u64, Command);

const NORMAL_LIMIT: usize = 8;
const HISTORY_LIMIT: usize = 2;
const ACTIONS_LIMIT: usize = 4;
const CONTROL_LIMIT: usize = 2;
const FOCUS_LIMIT: usize = 2;

pub(super) struct Mailboxes {
    normal: mpsc::Sender<Request>,
    history: mpsc::Sender<Request>,
    actions: mpsc::Sender<Request>,
    control: mpsc::Sender<Request>,
    focus: mpsc::Sender<Request>,
}

impl Mailboxes {
    pub(super) fn try_send(&self, id: u64, command: Command) -> Result<(), String> {
        let queue = match &command {
            Command::Cancel(_)
            | Command::Steer(..)
            | Command::StopCommand { .. }
            | Command::Remote(crate::remote::Operation::Interrupt(..))
            | Command::Task(Task::Shell { stop: true, .. })
            | Command::Approve(..)
            | Command::Answer(..)
            | Command::Save(..)
            | Command::Load(_) => &self.control,
            Command::SessionFocus(..) => &self.focus,
            Command::Resume(_)
            | Command::Attach(_)
            | Command::History(..)
            | Command::HandoffChat(_)
            | Command::CodexControlHistory(..)
            | Command::Inbox(_) => &self.history,
            Command::Open(_)
            | Command::Archive(..)
            | Command::DeleteSession(..)
            | Command::Task(
                Task::RemoveWorktree { .. }
                | Task::RenameWorktree { .. }
                | Task::CreateWorktree { .. }
                | Task::PruneMerged { .. }
                | Task::SwitchBranch { .. },
            ) => &self.actions,
            _ => &self.normal,
        };
        queue
            .try_send((id, command))
            .map_err(|_| "Too many pending requests; try again shortly".into())
    }
}

pub(super) struct Workers {
    thread: JoinHandle<()>,
    stop: oneshot::Sender<()>,
}

impl Workers {
    pub(super) fn start(
        execute: Execute,
        sender: SyncSender<Event>,
        wake: Wake,
        closed: Arc<AtomicBool>,
    ) -> (Mailboxes, Self) {
        let (normal_tx, normal) = mpsc::channel(1024);
        let (history_tx, history) = mpsc::channel(128);
        let (actions_tx, actions) = mpsc::channel(128);
        let (control_tx, control) = mpsc::channel(128);
        let (focus_tx, focus) = mpsc::channel(16);
        let (stop, stopped) = oneshot::channel();
        let thread = thread::Builder::new()
            .name("caelum-commands".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .max_blocking_threads(
                        NORMAL_LIMIT + HISTORY_LIMIT + ACTIONS_LIMIT + CONTROL_LIMIT + FOCUS_LIMIT,
                    )
                    .build()
                    .expect("start command runtime");
                // Share the executor, inbox and shutdown state as one handle per request.
                let run = Arc::new(move |(id, mut command): Request| {
                    if closed.load(Ordering::Acquire) {
                        return;
                    }
                    let _context = crate::diagnostics::context(id);
                    crate::diagnostics::command("started", id, &command);
                    let result = execute(&mut command);
                    crate::diagnostics::command("finished", id, &command);
                    drop(command);
                    if sender.send(Event::Completed(id, result)).is_ok() {
                        wake();
                    }
                });
                runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = stopped => {}
                        _ = async {
                            // History, user actions, and controls keep their own capacity
                            // even when catalogues, diffs, and discovery are blocked.
                            tokio::join!(
                                dispatch(normal, NORMAL_LIMIT, &run),
                                dispatch(history, HISTORY_LIMIT, &run),
                                dispatch(actions, ACTIONS_LIMIT, &run),
                                dispatch(focus, FOCUS_LIMIT, &run),
                                dispatch(control, CONTROL_LIMIT, &run),
                            );
                        } => {}
                    }
                });
                // Dropping the runtime waits for blocking work already running.
            })
            .expect("start command dispatcher");
        (
            Mailboxes {
                normal: normal_tx,
                history: history_tx,
                actions: actions_tx,
                control: control_tx,
                focus: focus_tx,
            },
            Self { thread, stop },
        )
    }

    pub(super) fn stop(self) -> JoinHandle<()> {
        let _ = self.stop.send(());
        self.thread
    }
}

async fn dispatch(
    mut mailbox: mpsc::Receiver<Request>,
    limit: usize,
    run: &Arc<impl Fn(Request) + Send + Sync + 'static>,
) {
    let mut running = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = running.join_next(), if !running.is_empty() => {}
            request = mailbox.recv(), if running.len() < limit => {
                let Some(request) = request else { break };
                let run = Arc::clone(run);
                running.spawn_blocking(move || run(request));
            }
        }
    }
}
