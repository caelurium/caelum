//! Check the unmodified index before artifact capture stages intent-to-add entries.

use super::{changed_paths, quote, valid_oid, Checkout, Policy, MAX_STATUS_BYTES};
use std::time::Duration;

pub(super) fn verify(
    session: &impl Checkout,
    root: &str,
    pin: &str,
    policy: Policy,
) -> Result<(), String> {
    if policy != Policy::ReadOnly {
        return Ok(());
    }
    let script = format!(
        "set -eu\ncd -P {root}\ntest \"$PWD\" = {root}\ngit rev-parse --verify HEAD\ngit -c color.ui=false status --porcelain=v2 -z --untracked-files=all --no-renames --ignored=matching",
        root = quote(root)
    );
    let status = session.exec_unrecorded(&script, Duration::from_secs(60), MAX_STATUS_BYTES)?;
    if status.code != 0 {
        return Err("Could not verify the read-only VM checkout.".into());
    }
    let mut output = status.stdout.splitn(2, |byte| *byte == b'\n');
    let head = output
        .next()
        .and_then(|line| std::str::from_utf8(line).ok())
        .filter(|oid| valid_oid(oid))
        .ok_or("Could not verify the automation VM checkout commit.")?;
    let paths = output
        .next()
        .ok_or("Missing automation VM checkout status.")?;
    let mut reasons = Vec::new();
    if !head.eq_ignore_ascii_case(pin) {
        reasons.push(format!("HEAD from {pin} to {head}"));
    }
    if !paths.is_empty() {
        let files = paths
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .count();
        reasons.push(format!(
            "{files} checkout path(s): {}",
            changed_paths(paths)
        ));
    }
    if reasons.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "The read-only automation changed {}",
            reasons.join("; ")
        ))
    }
}
