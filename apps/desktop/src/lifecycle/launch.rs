use crate::{Workspace, evaluation, home, latency, live, notifications, spec};

enum Target {
    Home,
    RestoreSession,
    Project(String),
}

impl Target {
    fn workspace(self) -> Workspace {
        match self {
            Self::Home => home::workspace(None),
            Self::RestoreSession => Workspace::live(None),
            Self::Project(path) => home::workspace(Some(path)),
        }
    }
}

pub(crate) fn run() {
    let mut fixtures = false;
    let mut evaluation = false;
    let mut design = false;
    let mut target = Target::Home;
    let mut latency_workload = None;
    let mut args = Vec::new();
    let mut input = std::env::args().skip(1);
    while let Some(arg) = input.next() {
        match arg.as_str() {
            #[cfg(target_os = "linux")]
            "--install" => {
                super::install::run().unwrap_or_else(|error| fail(&error));
                return;
            }
            "--version" | "-V" => {
                println!("Caelum {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--fixtures" => fixtures = true,
            "--evaluation-workload" => evaluation = true,
            "--design-fixture" => design = true,
            "--latency-workload" => {
                latency_workload = input.next().as_deref().and_then(latency::Scenario::parse);
                if latency_workload.is_none() {
                    fail(
                        "--latency-workload requires small, streaming, scroll or scroll-streaming",
                    );
                }
            }
            "--restore-session" => target = Target::RestoreSession,
            "--project" | "--open-url" => {
                let Some(value) = input.next() else {
                    fail("--project/--open-url requires a directory or project link");
                };
                target = project_argument(&value).unwrap_or_else(|error| fail(&error));
            }
            _ if args.is_empty() && matches!(target, Target::Home) && !arg.starts_with('-') => {
                target = project_argument(&arg).unwrap_or_else(|error| fail(&error));
            }
            _ => args.push(arg),
        }
    }
    let mut capture = std::env::var_os("CAELUM_LATENCY_TRACE")
        .filter(|path| !path.is_empty())
        .and_then(|path| {
            match caelum_core::diagnostics::Capture::start(std::path::Path::new(&path)) {
                Ok(capture) => Some(capture),
                Err(error) => {
                    eprintln!("Cannot start latency trace: {error}");
                    None
                }
            }
        });
    #[cfg(target_os = "linux")]
    rune::set_app_id("dev.caelum.desktop");
    // Rune's fast exit skips Live::drop and never returns from run() to relaunch the update.
    rune::orderly_exit();
    let app = super::configure(
        rune::App::new(spec())
            .compositor(home::art::Compositor::default())
            .font_smoothing(rune::FontSmoothing::Off)
            .on_frame_drawn(live::frame_drawn),
    );
    let mut monitor = crate::performance::Monitor::default();
    let (gate, observe) = monitor.observer();
    let tracing = caelum_core::diagnostics::enabled();
    let profile_scroll =
        tracing && matches!(latency_workload, Some(latency::Scenario::Scroll { .. }));
    // Metal's full observer allocates a driver blit pool for timestamp
    // queries. The encoded callback alone can feed the ordinary dock.
    let lightweight = cfg!(target_os = "macos") && !profile_scroll;
    let app = if tracing || lightweight {
        let encoded = observe.clone();
        app.on_frame_encoded(move |event| {
            if tracing {
                latency::encoded(event);
            }
            if lightweight {
                encoded(rune::FrameObservation::Encoded(event));
            }
        })
    } else {
        app
    };
    let gate = if profile_scroll {
        rune::FrameGate::new(true)
    } else {
        gate
    };
    let app = app.on_frame_observation_when(gate, move |event| {
        if profile_scroll {
            latency::presentation(&event);
        }
        if !lightweight || !matches!(event, rune::FrameObservation::Encoded(_)) {
            observe(event);
        }
    });
    let handle = app.handle();
    let production = !fixtures && !evaluation && !design && latency_workload.is_none();
    #[cfg(target_os = "linux")]
    let _instance = if production {
        let store = caelum_core::application::Store::default_path();
        let project = match &target {
            Target::Project(path) => Some(path.clone()),
            _ => None,
        };
        match super::linux::start_for_state(handle.clone(), project, &store) {
            Ok(super::linux::Launch::Primary(instance)) => Some(instance),
            Ok(super::linux::Launch::Forwarded) => return,
            Err(error) => fail(&error),
        }
    } else {
        None
    };
    let notifications = notifications::State::connect(handle.clone(), production);
    let restart = crate::updates::RestartSlot::default();
    let restart_slot = restart.clone();
    let replay_capture = latency_workload.and_then(|_| capture.take());
    app.init(move || {
        let mut state = if let Some(scenario) = latency_workload {
            latency::workspace(scenario)
        } else if design {
            evaluation::design()
        } else if evaluation {
            evaluation::workspace()
        } else if fixtures {
            Workspace::new()
        } else {
            target.workspace()
        };
        if let Some(live) = &mut state.live {
            live.latency.capture = replay_capture;
            live.notifications = notifications;
            live.updates.restart = restart_slot;
        }
        state.handle = Some(handle);
        state.performance = monitor;
        state
    })
    .args(args)
    .chrome(super::chrome())
    .run();
    #[cfg(target_os = "linux")]
    drop(_instance);
    crate::updates::relaunch(restart);
}

fn project_argument(value: &str) -> Result<Target, String> {
    // Older updaters pass the active checkout key as --project on the first upgrade.
    if caelum_core::remote::native::checkout_id(value).is_some() {
        return Ok(Target::RestoreSession);
    }
    let path = if value.starts_with("caelum:") {
        caelum_core::desktop::project_from_url(value)?
    } else {
        std::path::absolute(value).map_err(|error| error.to_string())?
    };
    path.to_str()
        .filter(|value| !value.contains('\0'))
        .map(|path| Target::Project(path.to_owned()))
        .ok_or_else(|| "Expected a UTF-8 project path without NUL characters".into())
}

fn fail(message: &str) -> ! {
    eprintln!("Caelum: {message}");
    std::process::exit(2);
}

#[cfg(test)]
mod tests;
