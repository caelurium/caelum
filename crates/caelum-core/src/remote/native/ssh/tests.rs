use super::*;
mod workspace;
use crate::remote::{Host, MachineId};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;
use wiremock::{
    matchers::{body_json, method, path},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn reauthorizes_the_exact_machine_and_replaces_its_host_pin_after_resume() {
    let temp = tempfile::tempdir().unwrap();
    let (path_to_key, public) = identity(&temp.path().join("identity")).unwrap();
    let (_, resumed) = identity(&temp.path().join("identity")).unwrap();
    assert_eq!(public, resumed);
    assert_eq!(
        fs::metadata(&path_to_key).unwrap().permissions().mode() & 0o077,
        0
    );
    let (_, second_host) = identity(&temp.path().join("host2")).unwrap();
    let server = MockServer::start().await;
    let boat = Boat {
        client: boat_sdk::Client::from_config(
            boat_sdk::Config::new("example-key")
                .unwrap()
                .with_base_url(&server.uri())
                .unwrap(),
        )
        .unwrap(),
        account: "account-1".into(),
    };
    let mut target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: "another".into(),
            id: "vm-1".into(),
        },
        repository: "example/project".into(),
        checkout_root: "/workspace/checkout".into(),
    };
    assert!(authorize(&boat, &target, public.clone()).await.is_err());
    assert!(server.received_requests().await.unwrap().is_empty());
    target.machine.account.clone_from(&boat.account);
    for (address, port, host_key) in [
        (None, 22, &public),
        (Some("ssh.example.org:2222"), 2222, &second_host),
    ] {
        let mock = Mock::given(method("POST")).and(path("/sandboxes/vm-1/sshkey"))
            .and(body_json(json!({"key":public}))).respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ok":true,"type":"sshkey","sshEndpoint":address,"machineIp":"192.0.2.3","hostKey":host_key,"sshUser":"user"
            }))).expect(1).mount_as_scoped(&server).await;
        let endpoint =
            Endpoint::new(authorize(&boat, &target, public.clone()).await.unwrap()).unwrap();
        assert_eq!(endpoint.port, port);
        assert_eq!(
            endpoint.host,
            if address.is_some() {
                "ssh.example.org"
            } else {
                "192.0.2.3"
            }
        );
        assert_eq!(
            endpoint.pin,
            format!(
                "caelum-boat ssh-ed25519 {}\n",
                host_key.split_whitespace().nth(1).unwrap()
            )
        );
        drop(mock);
    }
}

#[test]
fn an_incomplete_pin_or_unusable_forwarded_endpoint_never_falls_back() {
    for (addr, key) in [
        (None, None),
        (Some("-f:22"), Some("ssh-ed25519 AAAA")),
        (Some("host:0"), Some("ssh-ed25519 AAAA")),
        (Some("host:222"), Some("ssh-ed25519 AAAA\nextra")),
        (None, Some("ssh-ed25519 invalid!!!")),
    ] {
        assert!(Endpoint::new(serde_json::from_value(json!({"ok":true,"type":"sshkey","machineIp":"192.0.2.1","sshEndpoint":addr,"hostKey":key})).unwrap()).is_err());
    }
}

#[test]
fn personal_destinations_use_the_saved_machine_validation() {
    let machine = |destination: &str| SshMachine {
        name: "Host".into(),
        destination: destination.into(),
        port: None,
    };
    for good in [
        "workstation",
        "team@dev-box",
        "laptop.tailnet.ts.net",
        "user@100.64.0.7",
        "user@[fd7a:115c:a1e0::1]",
        "[fe80::1]",
    ] {
        machine(good)
            .validate()
            .unwrap_or_else(|e| panic!("{good}: {e}"));
    }
    for bad in [
        "",
        "-oProxyCommand=sh",
        "host name",
        "host\nname",
        "host;reboot",
        "host`whoami`",
        "*",
    ] {
        assert!(machine(bad).validate().is_err(), "{bad}");
    }
    // The saved validator accepts a valid user@hostname longer than 255 bytes;
    // transport must use the same validator instead of rejecting it later.
    let host = [
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61),
    ]
    .join(".");
    let longest = format!("user@{host}");
    assert!(longest.len() > 255 && longest.len() <= 320);
    machine(&longest).validate().unwrap();
}

#[test]
fn personal_first_use_and_changed_keys_never_autoaccept() {
    let first = personal_failure(
        "dev-box",
        None,
        b"No ED25519 host key is known for dev-box and you have requested strict checking.\nHost key verification failed.\n".to_vec(),
    );
    assert!(first.contains("ssh -- dev-box"));
    assert!(first.contains("will not accept an unknown host key"));

    let changed = personal_failure(
        "dev-box",
        Some(2222),
        b"WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!\nHost key for dev-box has changed.\n"
            .to_vec(),
    );
    assert!(changed.contains("ssh -p 2222 -- dev-box"));
    assert!(changed.contains("will not accept a changed key"));

    let denied = personal_failure(
        "team@dev-box",
        None,
        b"Permission denied (publickey).\n".to_vec(),
    );
    assert!(denied.contains("user, key and agent"));
}

#[tokio::test]
async fn remote_paths_do_not_depend_on_the_laptop_filesystem() {
    use crate::{
        application::{Command as Op, Task},
        projects::Project,
    };
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("remote-only");
    let path = missing.to_str().unwrap();
    let access = Access::new(
        temp.path().join("closed-socket"),
        "fixture.invalid".into(),
        path.into(),
    );
    let root = Project::for_provider(path, Some(&access)).unwrap();
    assert!(!missing.exists() && root.matches(path));
    std::fs::create_dir(&missing).unwrap();
    let alias = temp.path().join("laptop-alias");
    std::os::unix::fs::symlink(&missing, &alias).unwrap();
    assert!(!root.matches(alias.to_str().unwrap()));
    // A same-named laptop file must not become readable after a tunnel loss.
    std::fs::write(missing.join("note"), "laptop").unwrap();
    tokio::task::spawn_blocking(move || {
        let task = Op::Task(Task::File {
            project: access.root.clone(),
            path: "note".into(),
        });
        assert!(access
            .checkout_command(&task, &crate::session_branches::SessionBranches::new(None))
            .unwrap()
            .is_err());
    })
    .await
    .unwrap();
}
