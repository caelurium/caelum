use super::{ssh, NativeTarget};
use crate::remote::boat::Boat;
use std::time::Duration;

pub(in crate::remote) async fn prepare_runner(
    boat: &Boat,
    target: NativeTarget,
) -> Result<(), String> {
    let tunnel =
        ssh::runner_tunnel(boat, &target, crate::application::Store::default_path()).await?;
    tunnel
        .access
        .run_with_input(
            "cd \"$HOME\" && exec python3 -I -",
            0,
            &[0],
            Some(include_bytes!("runner.py")),
            Duration::from_secs(180),
        )
        .await
        .map_err(|error| {
            format!("OpenCode runner setup: {error} Choose Refresh checkout to retry on this VM.")
        })?;
    Ok(())
}
