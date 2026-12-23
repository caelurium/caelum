use super::*;
use crate::test_support::write_executable;

fn target(provider: Provider) -> Target {
    Target {
        scope: Scope {
            provider,
            project: "/private/project".into(),
        },
        destination: Destination::Local,
        root: "/private/project".into(),
    }
}

#[tokio::test]
async fn missing_cli_skips_dependents_but_expired_login_keeps_version() {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("codex 'fixture");
    let prefix = format!("bin={};", quote(cli.to_str().unwrap()));
    let target = target(Provider::Codex);
    let mut report = Report::default();
    target
        .check_provider(&Connection::Local, &prefix, &mut report)
        .await;
    assert_eq!(report.provider, Outcome::Unavailable);
    assert_eq!(report.version, Outcome::NotChecked);
    assert_eq!(report.auth, Outcome::NotChecked);

    write_executable(
        &cli,
        r#"#!/bin/sh
case "$*" in
    --version) echo 'codex-cli 0.171.0' ;;
    'app-server --help') echo '--listen' ;;
    'login status') echo 'expired: private@example.org'; exit 1 ;;
    *) exit 42 ;;
esac
"#,
    );
    target
        .check_provider(&Connection::Local, &prefix, &mut report)
        .await;
    assert_eq!(report.provider, Outcome::Ready);
    assert_eq!(report.version, Outcome::Ready);
    assert_eq!(report.auth, Outcome::Unavailable);
    let summary = target.summary(&report);
    assert!(summary.contains("Authentication: Unavailable"));
    assert!(!summary.contains("private"));
}

#[tokio::test]
async fn inaccessible_checkout_does_not_prevent_provider_checks() {
    let mut target = target(Provider::Antigravity);
    let dir = tempfile::tempdir().unwrap();
    target.root = dir.path().join("missing 'directory").display().to_string();
    let report = target.run().await;
    assert_eq!(report.machine, Outcome::Ready);
    assert_eq!(report.checkout, Outcome::Unavailable);
    assert_ne!(report.provider, Outcome::NotChecked);
}

#[tokio::test]
async fn unavailable_host_never_falls_back_to_local() {
    let mut target = target(Provider::Codex);
    target.destination = Destination::Ssh(SshMachine {
        name: "gone".into(),
        destination: "".into(),
        port: None,
    });
    let report = target.run().await;
    assert_eq!(report.machine, Outcome::Unavailable);
    assert_eq!(report.checkout, Outcome::NotChecked);
    assert_eq!(report.provider, Outcome::NotChecked);
}

#[tokio::test]
async fn incompatible_versions_are_distinct_from_missing_or_unparseable() {
    assert_eq!(opencode_version(VERSION, true), Outcome::Ready);
    assert_eq!(opencode_version("2.5.1", true), Outcome::Incompatible);
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("opencode");
    let prefix = format!("bin={};", quote(cli.to_str().unwrap()));
    let target = target(Provider::OpenCode);
    for (version, expected) in [
        ("1.18.21", Outcome::Incompatible),
        ("opencode v2.5.1", Outcome::Ready),
        ("3.0.0", Outcome::Incompatible),
        ("unknown", Outcome::Unavailable),
    ] {
        write_executable(&cli, format!("#!/bin/sh\necho '{version}'\n"));
        let mut report = Report::default();
        target
            .check_provider(&Connection::Local, &prefix, &mut report)
            .await;
        assert_eq!(report.version, expected);
        assert_eq!(report.auth, Outcome::Unsupported);
    }
}

#[tokio::test]
async fn timed_out_version_does_not_skip_login() {
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("codex");
    write_executable(
        &cli,
        "#!/bin/sh\ncase \"$*\" in\n--version) exec sleep 30;;\n'login status') exit 0;;\nesac\n",
    );
    let mut report = Report::default();
    let prefix = format!("bin={};", quote(cli.to_str().unwrap()));
    target(Provider::Codex)
        .check_provider(&Connection::Local, &prefix, &mut report)
        .await;
    assert_eq!(report.version, Outcome::TimedOut);
    assert_eq!(report.auth, Outcome::Ready);
}
