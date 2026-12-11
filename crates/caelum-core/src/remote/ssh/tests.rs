use super::*;
use crate::remote::{
    native::{checkout_id, lane, project_key, runner_project},
    Saved,
};
use serde_json::json;

fn machine(destination: &str) -> SshMachine {
    SshMachine {
        name: "Workstation".into(),
        destination: destination.into(),
        port: Some(2222),
    }
}

#[test]
fn plain_aliases_users_and_ip_addresses_are_valid() {
    for destination in [
        "devbox",
        "dev-box.example.com",
        "ubuntu@devbox",
        "root@192.0.2.10",
        "192.0.2.10",
        "2001:db8::1",
        "[2001:db8::1]",
        "ubuntu@[2001:db8::1]",
        "user@::1",
        "build_host-1",
        "laptop.tailnet.ts.net",
        "user@100.64.0.7",
        "user@[fd7a:115c:a1e0::1]",
        "[fe80::1]",
    ] {
        machine(destination).validate().unwrap();
    }
    // The host can be 253 bytes before adding the login name.
    let host = [
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61),
    ]
    .join(".");
    SshMachine {
        port: None,
        ..machine(&format!("user@{host}"))
    }
    .validate()
    .unwrap();
}

#[test]
fn ipv6_brackets_separate_the_port_only_for_display() {
    for address in ["me@fd7a:115c:a1e0::1", "me@[fd7a:115c:a1e0::1]"] {
        let mut machine = machine(address);
        assert_eq!(machine.display_address(), "me@[fd7a:115c:a1e0::1]:2222");
        assert_eq!(machine.openssh_destination(), "me@fd7a:115c:a1e0::1");
        machine.port = None;
        assert_eq!(machine.display_address(), address);
    }
    assert_eq!(machine("::1").display_address(), "[::1]:2222");
    assert_eq!(machine("dev@box").display_address(), "dev@box:2222");
}

#[test]
fn options_shell_syntax_and_malformed_addresses_are_rejected() {
    for destination in [
        "",
        "-oProxyCommand=touch /tmp/pwned",
        "devbox extra",
        "devbox;rm -rf ~",
        "devbox$(id)",
        "devbox`id`",
        "devbox\nother",
        "user@@devbox",
        "@devbox",
        "user@",
        "-user@devbox",
        "user@-devbox",
        "devbox:22",
        "[2001:db8::1",
        "2001:db8::1]",
        "[devbox]",
        "[192.0.2.1]",
        "devbox/project",
        "devbox\\x",
        "devbox#comment",
        "devbox?",
        "*",
        "host:bad",
        "fe80::1%en0",
    ] {
        assert!(
            machine(destination).validate().is_err(),
            "accepted {destination:?}"
        );
    }
}

#[test]
fn names_and_ports_are_validated() {
    let mut candidate = machine("devbox");
    candidate.port = Some(0);
    assert!(candidate.validate().is_err());
    candidate.port = Some(u16::MAX);
    candidate.validate().unwrap();
    candidate.name = "  ".into();
    assert!(candidate.validate().is_err());
    candidate.name = "bad\nname".into();
    assert!(candidate.validate().is_err());
}

#[test]
fn old_snapshots_have_no_ssh_machines_and_new_ones_round_trip() {
    let old: Saved = serde_json::from_value(json!({
        "checkouts": {},
        "selected": null
    }))
    .unwrap();
    assert!(old.ssh_machines.is_empty());
    assert!(old.ssh_providers.is_empty());

    let mut saved = Saved::default();
    saved.ssh_machines.insert(
        "6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71".into(),
        machine("devbox"),
    );
    let value = serde_json::to_value(&saved).unwrap();
    assert_eq!(
        value["ssh_machines"]["6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71"]["port"],
        2222
    );
    assert_eq!(serde_json::from_value::<Saved>(value).unwrap(), saved);
}

#[test]
fn personal_checkout_projects_use_their_own_scheme_without_changing_boat() {
    assert_eq!(project_key("vm-1"), "boat://checkout/vm-1");
    assert_eq!(
        project_key("ssh-6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71"),
        "ssh://checkout/ssh-6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71"
    );
    let personal = project_key("ssh-6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71/opencode");
    assert_eq!(
        checkout_id(&personal),
        Some("ssh-6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71")
    );
    assert_eq!(
        lane(&personal),
        Some("ssh-6c9e6d3c-71f6-4d31-9c3c-52e4f4d3aa71/opencode")
    );
    assert!(runner_project(&personal));
    assert!(!runner_project(&project_key("vm-1")));
}
