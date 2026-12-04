use crate::live::Live;
use caelum_core::remote::{Activity, Checkout, Monitor, Process, Sample};
use serde_json::json;
use std::time::{Duration, Instant};

pub(super) fn seed(l: &mut Live) {
    let remote = &mut l.app.remote;
    for (name, state) in [("build-01", "running"), ("test-02", "idle")] {
        let checkout: Checkout = serde_json::from_value(json!({
            "source": {"project": "/projects/rune", "account": "example", "repository": "example/rune", "base": "main"},
            "phase": {"Ready": {"branch": "main", "machine": {
                "key": {"host": "Boat", "account": "example", "id": name}, "name": name, "state": state
            }}}
        }))
        .unwrap();
        if name == "test-02" {
            remote.monitor = Monitor::Showing {
                owner: name.into(),
                sample: Sample {
                    machine: checkout.machine().unwrap().clone(),
                    vcpu: Some(4),
                    memory_gb: Some(8),
                    activity: Activity::LastSample(Some(Process {
                        name: "cargo".into(),
                        cpu_percent: 36.0,
                        memory_mb: Some(410.0),
                    })),
                },
                next: Instant::now() + Duration::from_secs(60),
            };
        }
        remote.saved.checkouts.insert(name.into(), checkout);
    }
}
