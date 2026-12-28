use super::Boat;
use crate::remote::{Activity, Machine, MachineId, Process, Sample};

impl Boat {
    pub(in crate::remote) async fn stats(&self, key: &MachineId) -> Result<Sample, String> {
        let sandbox = self.inspect(key).await?;
        let activity = if sandbox.monitoring == Some(false) || !Machine::ready_state(&sandbox.state)
        {
            Activity::Unavailable
        } else if let Ok(list) = self.client.processes(&key.id).await {
            let busiest = list
                .processes
                .iter()
                .filter_map(|p| {
                    let cpu = p.cpu_percent.filter(|n| n.is_finite() && *n >= 0.)?;
                    // Keep only the executable label; command-line arguments can carry tokens.
                    let name = p.command.split_whitespace().next()?.rsplit('/').next()?;
                    Some((cpu, name, p.memory_mb))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(cpu, name, memory)| {
                    let name = if name.len() <= 64
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
                    {
                        name
                    } else {
                        "process"
                    };
                    Process {
                        name: name.into(),
                        cpu_percent: cpu,
                        memory_mb: memory.filter(|n| n.is_finite() && *n >= 0.),
                    }
                });
            if list.live {
                Activity::Live(busiest)
            } else {
                Activity::LastSample(busiest)
            }
        } else {
            Activity::Unavailable
        };
        Ok(Sample {
            vcpu: sandbox.vcpu,
            memory_gb: sandbox.memory_gb,
            machine: self.machine(sandbox),
            activity,
        })
    }
}
