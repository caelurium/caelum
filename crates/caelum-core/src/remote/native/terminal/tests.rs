use super::*;
use crate::remote::native::Access;
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

fn access(temp: &Path, root: &Path) -> Access {
    Access::new(
        temp.join("control"),
        "vm.example.test".into(),
        root.to_string_lossy().into_owned(),
    )
}

fn option<'a>(launch: &'a Launch, name: &str) -> Option<&'a str> {
    launch
        .args()
        .windows(2)
        .find(|pair| pair[0] == "-o" && pair[1].starts_with(name))
        .map(|pair| pair[1].strip_prefix(name).unwrap())
}

fn value_after<'a>(launch: &'a Launch, flag: &str) -> Option<&'a str> {
    launch
        .args()
        .windows(2)
        .find(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
}

#[tokio::test]
async fn a_launch_reuses_the_verified_master_without_its_own_identity_or_host_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let access = access(temp.path(), &root);
    let launch = access.terminal_launch().unwrap();
    assert_eq!(launch.program(), "ssh");
    assert_eq!(
        value_after(&launch, "-S"),
        temp.path().join("control").to_str()
    );
    assert!(launch.args().iter().any(|arg| arg == "-tt"));
    assert!(!launch.args().iter().any(|arg| arg == "-i"));
    assert!(!launch.args().iter().any(|arg| arg == "-T"));
    for (name, expected) in [
        ("ProxyCommand=", "false"),
        ("BatchMode=", "yes"),
        ("StrictHostKeyChecking=", "yes"),
        ("HostKeyAlias=", "caelum-boat"),
        ("GlobalKnownHostsFile=", "/dev/null"),
        ("UserKnownHostsFile=", "/dev/null"),
        ("IdentitiesOnly=", "yes"),
        ("IdentityAgent=", "none"),
        ("ForwardAgent=", "no"),
    ] {
        assert_eq!(option(&launch, name), Some(expected), "{name}");
    }
    let separator = launch.args().iter().position(|arg| arg == "--").unwrap();
    assert_eq!(launch.args()[separator + 1], "vm.example.test");
    assert!(launch.args()[separator + 2].starts_with("cd -P "));
    assert!(launch.command().get_current_dir().is_none());
}

#[tokio::test]
async fn a_remote_shell_is_anchored_to_the_exact_checkout_and_never_evaluates_its_path() {
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp
        .path()
        .join("checkout; touch injected $(touch injected2)");
    fs::create_dir(&checkout).unwrap();
    let checkout = fs::canonicalize(&checkout).unwrap();
    let shell = temp.path().join("shell");
    fs::write(&shell, "#!/bin/sh\nprintf '%s\\n' \"$PWD\"\n").unwrap();
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).unwrap();
    let access = access(temp.path(), &checkout);
    let launch = access.terminal_launch().unwrap();
    let remote = launch.args().last().unwrap();
    let output = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(remote)
        .current_dir(temp.path())
        .env("SHELL", &shell)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        checkout.to_string_lossy()
    );
    assert!(!temp.path().join("injected").exists());
    assert!(!temp.path().join("injected2").exists());
}

#[tokio::test]
async fn a_closed_master_and_an_invalid_checkout_fail_closed() {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let access = access(temp.path(), &root);
    access.close();
    assert_eq!(
        access.terminal_launch().unwrap_err(),
        "The VM terminal connection closed. Reopen the terminal."
    );

    let invalid = Access::new(
        temp.path().join("control"),
        "vm.example.test".into(),
        "/workspace/../outside".into(),
    );
    assert_eq!(
        invalid.terminal_launch().unwrap_err(),
        "Refresh the VM checkout to verify its directory."
    );
}
