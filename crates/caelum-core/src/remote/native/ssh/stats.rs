//! Read aggregate host usage without opening a checkout or starting a provider.
use super::{request::SshRequest, start_master, Login};
use crate::{
    host_stats::{parse_proc_meminfo, parse_top_cpu_percent, parse_vm_stat_used_gb, HostSample},
    remote::SshMachine,
};
use std::time::Duration;

pub type SshStatsRequest = SshRequest<HostSample>;

/// The caller owns one monitor per visible machine. Dropping it closes the
/// connection, including an in-flight handshake or sample.
pub fn monitor_ssh_machine(
    machine: SshMachine,
    wake: impl Fn() + Clone + Send + 'static,
) -> Result<SshStatsRequest, String> {
    machine.validate()?;
    let notify = wake.clone();
    SshRequest::with_updates(
        "caelum-ssh-stats",
        |updates| async move {
            let tunnel = start_master(Login::Personal(&machine), "").await?;
            let mut ticks = tokio::time::interval(Duration::from_secs(5));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let bytes = tokio::time::timeout(
                    Duration::from_secs(10),
                    tunnel.access.run(include_str!("stats.sh"), 8192, &[0]),
                )
                .await
                .map_err(|_| "Reading machine stats timed out.")??;
                let sample = std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|output| parse(&machine.name, output))
                    .ok_or("Couldn’t read CPU and memory usage on this machine.")?;
                if updates.try_send(Ok(sample)).is_ok() {
                    notify();
                }
            }
        },
        wake,
    )
}

fn parse(name: &str, output: &str) -> Option<HostSample> {
    let (system, data) = output.split_once('\n')?;
    let (used_gb, total_gb, cpu_percent) = match system {
        "Linux" => {
            let (before, data) = data.split_once('\n')?;
            let (after, memory) = data.split_once('\n')?;
            let (total, idle) = ticks(before)?;
            let (end_total, end_idle) = ticks(after)?;
            let elapsed = end_total.checked_sub(total)?;
            let busy = elapsed.checked_sub(end_idle.checked_sub(idle)?)?;
            let (used, capacity) = parse_proc_meminfo(memory)?;
            (used, capacity, 100.0 * busy as f32 / elapsed as f32)
        }
        "Darwin" => {
            let (bytes, data) = data.split_once('\n')?;
            let capacity = bytes.parse::<u64>().ok()? as f32 / (1024.0 * 1024.0 * 1024.0);
            (
                parse_vm_stat_used_gb(data)?,
                capacity,
                parse_top_cpu_percent(data)?,
            )
        }
        _ => return None,
    };
    (total_gb > 0.0 && used_gb <= total_gb && cpu_percent.is_finite()).then(|| HostSample {
        name: name.to_owned(),
        used_gb,
        total_gb,
        cpu_percent,
    })
}

/// Aggregate CPU counters through steal. Guest ticks are already in user/nice.
fn ticks(line: &str) -> Option<(u64, u64)> {
    let mut fields = line.split_ascii_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let mut values = [0_u64; 8];
    for value in &mut values {
        *value = fields.next()?.parse().ok()?;
    }
    let idle = values[3].checked_add(values[4])?;
    Some((values.into_iter().try_fold(0, u64::checked_add)?, idle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_uses_recent_busy_time_and_available_memory() {
        let output = "Linux\ncpu 100 0 50 700 10 2 4 0 22 0\ncpu 120 0 60 760 20 2 4 0 35 0\n\
                      MemTotal: 8388608 kB\nMemAvailable: 3145728 kB\n";
        let sample = parse("build-box", output).unwrap();
        assert_eq!(sample.name, "build-box");
        assert_eq!(sample.cpu_percent, 30.0);
        assert_eq!((sample.used_gb, sample.total_gb), (5.0, 8.0));
        assert!(parse("host", &output.replace("cpu 100", "cpu0 100")).is_none());
        assert!(parse("host", &output.replace("cpu 100", "cpu 800")).is_none());
        assert!(parse("host", &output.replace("MemAvailable", "MemFree")).is_none());
        assert!(parse("host", &output.replace("8388608", "0")).is_none());
    }

    #[test]
    fn mac_uses_reported_page_size_and_system_wide_cpu() {
        let output =
            "Darwin\n17179869184\nMach Virtual Memory Statistics: (page size of 4096 bytes)\n\
                      Pages active: 1048576.\nPages wired down: 262144.\n\
                      Pages occupied by compressor: 262144.\n\
                      CPU usage: 12.8% user, 8.2% sys, 79.0% idle\n";
        let sample = parse("mac", output).unwrap();
        assert_eq!((sample.used_gb, sample.total_gb), (6.0, 16.0));
        assert_eq!(sample.cpu_percent, 21.0);
        assert!(parse("mac", &output.replace("12.8", "NaN")).is_none());
        assert!(parse("mac", &output.replace("CPU usage:", "")).is_none());
    }
}
