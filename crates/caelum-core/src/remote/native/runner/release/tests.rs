use super::super::{prepare_at, ssh, valid_root, Boat, NativeTarget, VERSION};
use super::Release;
use crate::remote::{credentials, Host, MachineId};
use tokio::io::AsyncWriteExt;

/// Uses an explicitly selected Boat checkout and an isolated runner installation and registration.
#[tokio::test]
#[ignore = "requires an authenticated Boat VM with a verified checkout"]
async fn live_boat_runner_provision_and_reopen() -> Result<(), String> {
    let arg = |key| std::env::var(key).map_err(|_| format!("Set {key} for the live runner check."));
    let id = arg("CAELUM_TEST_BOAT_VM")?;
    let repository = arg("CAELUM_TEST_BOAT_REPO")?;
    let checkout_root = arg("CAELUM_TEST_BOAT_ROOT")?;
    let credential = credentials::read().await?;
    let boat =
        Boat::authenticate(boat_sdk::Client::new(credential.0.trim()).map_err(|e| e.to_string())?)
            .await?;
    let target = NativeTarget {
        machine: MachineId {
            host: Host::Boat,
            account: boat.account.clone(),
            id,
        },
        repository,
        checkout_root,
    };
    let tunnel =
        ssh::runner_tunnel(&boat, &target, crate::application::Store::default_path()).await?;
    let access = &*tunnel.access;
    let base = access
        .exec("mktemp", &["-d"])
        .await?
        .text()?
        .trim_end()
        .to_owned();
    if !valid_root(&base) {
        return Err("Expected an absolute VM temporary directory.".into());
    }
    let state = format!("{base}/state");
    let reg = format!("{state}/opencode/service.json");
    let binary = format!("{base}/.local/lib/caelum/opencode/{VERSION}/opencode");
    let check = async {
        let (_channel, files) = access.sftp().await?;
        let existing = format!("{base}/existing");
        for (path, bytes) in [
            (existing.clone(), b"previous".as_slice()),
            (format!("{base}/release.tar.gz"), b"bad archive".as_slice()),
        ] {
            let mut file = files.create(path).await.map_err(|e| e.to_string())?;
            file.write_all(bytes).await.map_err(|e| e.to_string())?;
            file.shutdown().await.map_err(|e| e.to_string())?;
        }
        let bad = Release::linux("Linux x86_64")?
            .activate(access, &base, &existing)
            .await;
        if !bad.is_err_and(|e| e.contains("checksum mismatch")) {
            return Err("Runner did not reject the corrupt release archive.".into());
        }
        assert_eq!(files.read(&existing[..]).await.unwrap(), b"previous");
        let data = format!("{base}/.local/share");
        prepare_at(access, &base, &state, &data).await?;
        let first = files.read(&reg[..]).await.map_err(|e| e.to_string())?;
        prepare_at(access, &base, &state, &data).await?;
        let second = files.read(&reg[..]).await.map_err(|e| e.to_string())?;
        if first != second {
            return Err("Runner registration changed on reopen.".into());
        }
        Ok(())
    }
    .await;
    let installed = access.exec("test", &["-x", &binary]).await?.code == 0;
    let _ = access
        .exec(
            "env",
            &[
                &format!("XDG_STATE_HOME={state}"),
                if installed { &binary } else { "opencode" },
                "service",
                "stop",
            ],
        )
        .await;
    access.exec("rm", &["-rf", "--", &base]).await?.text()?;
    check
}
