use super::*;
use crate::automations::{
    engine::{Backend, Config, Occurrence, WorkerOutcome},
    executor,
    tests::wait_until,
    AutomationProvider, AutomationService, ExecutionTarget, Policy,
};
use std::{sync::mpsc, time::Duration};

struct Worker {
    ready: mpsc::Sender<PathBuf>,
    resume: Mutex<mpsc::Receiver<()>>,
}

impl Backend for Worker {
    fn poll(&self, _: &Path, _: &Trigger, _: i64) -> Result<Vec<Occurrence>, String> {
        unreachable!()
    }

    fn execute(
        &self,
        project: &Path,
        id: &str,
        _: &str,
        _: Policy,
        _: Option<&str>,
        _: Option<&str>,
        _: Option<u64>,
        _: AutomationProvider,
        _: Option<&str>,
        _: Option<&str>,
        _: ExecutionTarget,
    ) -> WorkerOutcome {
        let path =
            executor::prepare_for_test(project, id, project.with_file_name("managed")).unwrap();
        self.ready.send(path.clone()).unwrap();
        self.resume
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(20))
            .unwrap();
        WorkerOutcome {
            result: Ok("Done".into()),
            checkout: Some(path),
            session_id: None,
        }
    }
}

#[test]
fn new_worker_blocks_confirmation_and_registers_before_provider_finishes() {
    let f = Fixture::new();
    let (ready, started) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let service = AutomationService::open_with(
        f.dir.database(),
        Config::default(),
        Arc::new(Worker {
            ready,
            resume: Mutex::new(resume),
        }),
    );
    let timeout = Duration::from_secs(15);
    let activity = || Some(CheckoutActivity::default());
    service.inspect_checkouts(activity());
    wait_until("preview", timeout, || {
        !service.checkout_storage().entries.is_empty()
    });
    let preview = service.checkout_storage();
    let first = &preview.entries[0];
    assert_eq!(first.skip, None);
    service.run_now(&f.repo, &first.definition);
    let second = started.recv_timeout(timeout).unwrap();
    service.remove_reviewed(activity(), &preview);
    wait_until("worker registered", timeout, || {
        service.checkout_storage().entries.len() == 2
    });
    assert!(service
        .checkout_storage()
        .entries
        .iter()
        .all(|e| e.skip.is_some()));
    assert!(f.root.is_dir() && second.is_dir());
    release.send(()).unwrap();
    wait_until("worker finished", timeout, || {
        service.runs(&f.repo).iter().all(|r| r.terminal)
    });
    service.remove_reviewed(activity(), &preview);
    wait_until("reviewed checkout removed", timeout, || {
        service.checkout_storage().removed == 1
    });
    assert!(!f.root.exists() && second.is_dir());
    let runs = service.runs(&f.repo);
    assert_eq!(runs.len(), 2);
    assert!(runs
        .iter()
        .find(|r| r.id == first.id)
        .unwrap()
        .checkout
        .is_none());
    assert!(runs.iter().any(|r| r.checkout.as_ref() == Some(&second)));
}
