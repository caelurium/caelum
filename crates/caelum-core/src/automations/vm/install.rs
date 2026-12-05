//! Pinned provider installers for automation-owned VMs. A run may use a CLI
//! already present in the environment, but never downloads an unverified
//! release.

use super::super::super::remote::native::{automation_diagnostic, AutomationSession};
use super::quote;
use std::time::Duration;

const CODEX_VERSION: &str = "0.174.0";
const OPENCODE_VERSION: &str = "2.4.2";
const ANTIGRAVITY_VERSION: &str = "1.5.24";
const INSTALL_TIMEOUT: Duration = Duration::from_secs(8 * 60);

fn pinned_version(version: &str) -> semver::Version {
    semver::Version::parse(version).expect("pinned provider versions are valid semver")
}

pub(super) struct Installed {
    pub binary: String,
    pub path_prefix: Option<String>,
}

pub(super) fn codex(session: &AutomationSession) -> Result<Installed, String> {
    let found = session.exec(
        "if command -v codex >/dev/null 2>&1; then command -v codex; fi",
        Duration::from_secs(20),
        4 * 1024,
    )?;
    if found.code == 0 && !found.stdout.is_empty() {
        let binary = single_line(&found.stdout)?;
        check_version(session, &binary, "Codex", CODEX_VERSION)?;
        check_codex_login(session, &binary)?;
        return Ok(Installed {
            binary,
            path_prefix: None,
        });
    }
    let arch = architecture(session)?;
    let (asset, digest) = match arch.as_str() {
        "x86_64" => (
            "codex-x86_64-unknown-linux-musl.tar.gz",
            "f724403204e9c42ce4d4f7d4a3de15b1d7aadb267cd0dd86e1f8d6e6da54aca1",
        ),
        "aarch64" => (
            "codex-aarch64-unknown-linux-musl.tar.gz",
            "0e9d1672dababe7ff0acdb78126d44faefaba7481805e7f1adad6f96e371275f",
        ),
        other => return Err(format!("Codex does not ship a Linux build for {other}.")),
    };
    let (bwrap_asset, bwrap_digest) = match arch.as_str() {
        "x86_64" => (
            "bwrap-x86_64-unknown-linux-musl.tar.gz",
            "591ef15bf2128f258d924d09082bb7028d8e60e6b4476a8066f73dffdbd93e1b",
        ),
        "aarch64" => (
            "bwrap-aarch64-unknown-linux-musl.tar.gz",
            "b6f68d7ec9a7dc203a2780240fc39535a9cd4c0604c5a9c255140b667879b6ff",
        ),
        other => return Err(format!("Codex sandbox does not support {other}.")),
    };
    let directory = format!("$HOME/.local/lib/caelum/codex/{CODEX_VERSION}");
    let script = format!(
        r#"set -eu
dir="{directory}"
bin="$dir/codex"
mkdir -p "$dir"
chmod 700 "$dir"
if [ ! -x "$bin" ]; then
  stage=$(mktemp -d "$dir/stage.XXXXXX")
  trap 'rm -rf "$stage"' EXIT HUP INT TERM
  archive="$stage/codex.tar.gz"
  curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --max-time 180 --max-filesize 200000000 --output "$archive" "https://github.com/openai/codex/releases/download/rust-v{CODEX_VERSION}/{asset}"
  printf '%s  %s\n' {digest} "$archive" | sha256sum -c -
  mkdir "$stage/unpack"
  tar -xzf "$archive" -C "$stage/unpack" --no-same-owner --no-same-permissions
  found=$(find "$stage/unpack" -maxdepth 2 -type f -name 'codex*' ! -name '*.tar.gz' | head -n 1)
  [ -n "$found" ] || {{ echo 'Codex release did not contain a binary.' >&2; exit 1; }}
  install -m 700 "$found" "$bin"
  rm -rf "$stage"
  trap - EXIT HUP INT TERM
fi
bwrap="$dir/bwrap"
if [ ! -x "$bwrap" ] && ! command -v bwrap >/dev/null 2>&1; then
  stage=$(mktemp -d "$dir/stage.XXXXXX")
  trap 'rm -rf "$stage"' EXIT HUP INT TERM
  archive="$stage/bwrap.tar.gz"
  curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --max-time 120 --max-filesize 30000000 --output "$archive" "https://github.com/openai/codex/releases/download/rust-v{CODEX_VERSION}/{bwrap_asset}"
  printf '%s  %s\n' {bwrap_digest} "$archive" | sha256sum -c -
  mkdir "$stage/unpack"
  tar -xzf "$archive" -C "$stage/unpack" --no-same-owner --no-same-permissions
  found=$(find "$stage/unpack" -maxdepth 2 -type f -name 'bwrap*' ! -name '*.tar.gz' | head -n 1)
  [ -n "$found" ] || {{ echo 'bwrap release did not contain a binary.' >&2; exit 1; }}
  install -m 700 "$found" "$bwrap"
  rm -rf "$stage"
  trap - EXIT HUP INT TERM
fi
printf '%s\n' "$bin"
"#
    );
    let output = session.exec(&script, INSTALL_TIMEOUT, 16 * 1024)?;
    if output.code != 0 {
        return Err(format!(
            "Could not install Codex on the automation VM: {}",
            automation_diagnostic(&output.stderr)
        ));
    }
    let binary = single_line(&output.stdout)?;
    check_version(session, &binary, "Codex", CODEX_VERSION)?;
    check_codex_login(session, &binary)?;
    let path_prefix = binary
        .rsplit_once('/')
        .map(|(directory, _)| directory.to_owned());
    Ok(Installed {
        binary,
        path_prefix,
    })
}

pub(super) fn opencode(session: &AutomationSession) -> Result<Installed, String> {
    let found = session.exec(
        "if command -v opencode >/dev/null 2>&1; then command -v opencode; fi",
        Duration::from_secs(20),
        4 * 1024,
    )?;
    if found.code == 0 && !found.stdout.is_empty() {
        return Ok(Installed {
            binary: single_line(&found.stdout)?,
            path_prefix: None,
        });
    }
    let arch = architecture(session)?;
    let (asset, digest) = match arch.as_str() {
        "x86_64" => (
            "opencode-linux-x64.tar.gz",
            "452912288f934d1771bd5bd0d8611ba3a6adc3db3ac3333c37facf373770ba66",
        ),
        "aarch64" => (
            "opencode-linux-arm64.tar.gz",
            "bf8d18dde87224629341ff398e76c7c17216b9b406affc728b6c1a5c136abf93",
        ),
        other => return Err(format!("OpenCode does not ship a Linux build for {other}.")),
    };
    let directory = format!("$HOME/.local/lib/caelum/opencode/{OPENCODE_VERSION}");
    let script = format!(
        r#"set -eu
dir="{directory}"
bin="$dir/opencode"
mkdir -p "$dir"
chmod 700 "$dir"
if [ ! -x "$bin" ]; then
  stage=$(mktemp -d "$dir/stage.XXXXXX")
  trap 'rm -rf "$stage"' EXIT HUP INT TERM
  archive="$stage/opencode.tar.gz"
  curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --max-time 180 --max-filesize 200000000 --output "$archive" "https://github.com/anomalyco/opencode/releases/download/v{OPENCODE_VERSION}/{asset}"
  printf '%s  %s\n' {digest} "$archive" | sha256sum -c -
  tar -xzf "$archive" -C "$stage" --no-same-owner --no-same-permissions -- opencode
  install -m 700 "$stage/opencode" "$bin"
  rm -rf "$stage"
  trap - EXIT HUP INT TERM
fi
printf '%s\n' "$bin"
"#
    );
    let output = session.exec(&script, INSTALL_TIMEOUT, 16 * 1024)?;
    if output.code != 0 {
        return Err(format!(
            "Could not install OpenCode on the automation VM: {}",
            automation_diagnostic(&output.stderr)
        ));
    }
    let binary = single_line(&output.stdout)?;
    let path_prefix = binary
        .rsplit_once('/')
        .map(|(directory, _)| directory.to_owned());
    Ok(Installed {
        binary,
        path_prefix,
    })
}

pub(super) fn antigravity(session: &AutomationSession) -> Result<Installed, String> {
    let found = session.exec(
        "if command -v agy >/dev/null 2>&1; then command -v agy; fi",
        Duration::from_secs(20),
        4 * 1024,
    )?;
    if found.code == 0 && !found.stdout.is_empty() {
        let binary = single_line(&found.stdout)?;
        check_version(session, &binary, "Antigravity", ANTIGRAVITY_VERSION)?;
        return Ok(Installed {
            binary,
            path_prefix: None,
        });
    }
    let arch = architecture(session)?;
    let (asset, digest) = match arch.as_str() {
        "x86_64" => (
            "agy_cli_linux_x64.tar.gz",
            "65bbc9ed7e880eece4a7ff8a81c16fd7f469010384080708a531cf3f1fe1520e",
        ),
        "aarch64" => (
            "agy_cli_linux_arm64.tar.gz",
            "f52384af98841b81c8ed47748301688a3df011e47da67c5f0592c525a64f2a36",
        ),
        other => {
            return Err(format!(
                "Antigravity does not ship a Linux build for {other}."
            ))
        }
    };
    let directory = format!("$HOME/.local/lib/caelum/antigravity/{ANTIGRAVITY_VERSION}");
    let script = format!(
        r#"set -eu
dir="{directory}"
bin="$dir/agy"
mkdir -p "$dir"
chmod 700 "$dir"
if [ ! -x "$bin" ]; then
  stage=$(mktemp -d "$dir/stage.XXXXXX")
  trap 'rm -rf "$stage"' EXIT HUP INT TERM
  archive="$stage/agy.tar.gz"
  curl --disable --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --max-time 240 --max-filesize 200000000 --output "$archive" "https://github.com/google-antigravity/antigravity-cli/releases/download/{ANTIGRAVITY_VERSION}/{asset}"
  printf '%s  %s\n' {digest} "$archive" | sha256sum -c -
  mkdir "$stage/unpack"
  tar -xzf "$archive" -C "$stage/unpack" --no-same-owner --no-same-permissions
  found=$(find "$stage/unpack" -maxdepth 3 -type f \( -name agy -o -name antigravity \) | head -n 1)
  [ -n "$found" ] || {{ echo 'Antigravity release did not contain a CLI binary.' >&2; exit 1; }}
  install -m 700 "$found" "$bin"
  rm -rf "$stage"
  trap - EXIT HUP INT TERM
fi
printf '%s\n' "$bin"
"#
    );
    let output = session.exec(&script, INSTALL_TIMEOUT, 16 * 1024)?;
    if output.code != 0 {
        return Err(format!(
            "Could not install Antigravity on the automation VM: {}",
            automation_diagnostic(&output.stderr)
        ));
    }
    let binary = single_line(&output.stdout)?;
    check_version(session, &binary, "Antigravity", ANTIGRAVITY_VERSION)?;
    let path_prefix = binary
        .rsplit_once('/')
        .map(|(directory, _)| directory.to_owned());
    Ok(Installed {
        binary,
        path_prefix,
    })
}

fn check_version(
    session: &AutomationSession,
    binary: &str,
    label: &str,
    minimum: &str,
) -> Result<(), String> {
    let output = session.exec(
        &format!("{} --version", quote(binary)),
        Duration::from_secs(30),
        8 * 1024,
    )?;
    if output.code != 0 {
        return Err(format!(
            "Could not read the {label} version on the automation VM."
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().find_map(|token| {
        let token = token.trim_start_matches('v');
        token
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_digit())
            .then(|| semver::Version::parse(token).ok())
            .flatten()
    });
    let minimum = pinned_version(minimum);
    match version {
        Some(version) if version >= minimum => Ok(()),
        Some(version) => Err(format!(
            "{label} {version} is not supported by this automation; {minimum} or newer is required."
        )),
        None => Err(format!(
            "{label} did not report a version on the automation VM."
        )),
    }
}

fn architecture(session: &AutomationSession) -> Result<String, String> {
    let output = session.exec("uname -m", Duration::from_secs(20), 1024)?;
    if output.code != 0 {
        return Err("Could not read the automation VM architecture.".into());
    }
    let arch = single_line(&output.stdout)?;
    if matches!(arch.as_str(), "x86_64" | "aarch64") {
        Ok(arch)
    } else {
        Err(format!("Unsupported automation VM architecture: {arch}"))
    }
}

fn check_codex_login(session: &AutomationSession, binary: &str) -> Result<(), String> {
    let script = format!(
        "if {} login status >/dev/null 2>&1 || [ -n \"${{CODEX_API_KEY:-}}\" ] || [ -n \"${{OPENAI_API_KEY:-}}\" ]; then exit 0; fi; {} login status",
        quote(binary),
        quote(binary)
    );
    let output = session.exec(&script, Duration::from_secs(45), 8 * 1024)?;
    if output.code == 0 {
        return Ok(());
    }
    let detail = automation_diagnostic(&output.stderr);
    Err(if detail.is_empty() {
        "Codex CLI is not signed in on the automation VM. Boat must pass agent credentials before an unattended run can use Codex.".into()
    } else {
        format!(
            "Codex CLI is not signed in on the automation VM: {detail}. Boat must pass agent credentials before an unattended run can use Codex."
        )
    })
}

fn single_line(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Automation VM returned invalid UTF-8.")?
        .trim();
    if text.is_empty() || text.contains(['\r', '\n', '\0']) {
        return Err("Automation VM returned an invalid executable path.".into());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_paths_are_single_nonempty_lines() {
        assert_eq!(single_line(b"/usr/bin/codex\n").unwrap(), "/usr/bin/codex");
        assert!(single_line(b"\n").is_err());
        assert!(single_line(b"/a\n/b\n").is_err());
    }
}
