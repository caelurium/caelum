use crate::application::swarm::MAX_WORKERS;

pub(in crate::remote::native) fn valid_run(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn valid_suffix(s: &str) -> bool {
    let Some((run, worker)) = s.split_once('/') else {
        return false;
    };
    valid_run(run)
        && (worker == "explore"
            || worker
                .strip_prefix("worker-")
                .and_then(|n| n.parse::<usize>().ok())
                .is_some_and(|n| {
                    (1..=MAX_WORKERS).contains(&n) && worker == format!("worker-{n:02}")
                }))
}

pub(crate) fn worker_suffix<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    let suffix = path.strip_prefix(root)?.strip_prefix(".caelum-swarms/")?;
    valid_suffix(suffix).then_some(suffix)
}

pub(crate) fn worker_path(root: &str, suffix: &str) -> Result<String, String> {
    valid_suffix(suffix)
        .then(|| format!("{root}.caelum-swarms/{suffix}"))
        .ok_or_else(|| "Invalid VM swarm worktree.".into())
}

pub(in crate::remote::native) fn assigned(
    root: &str,
    child: &crate::application::SessionKey,
) -> Option<crate::application::swarm::Role> {
    use crate::application::{swarm::Role, Provider};
    if child.scope.provider != Provider::OpenCode {
        return None;
    }
    let (id, leaf) = worker_suffix(root, &child.scope.project)?.split_once('/')?;
    let slot = child
        .id
        .strip_prefix("ses_swarm")?
        .strip_prefix(id)?
        .strip_prefix('w')?
        .parse::<usize>()
        .ok()?;
    if slot >= MAX_WORKERS || child.id != format!("ses_swarm{id}w{slot}") {
        return None;
    }
    match leaf {
        "explore" => Some(Role::Explore),
        name if name == format!("worker-{:02}", slot + 1) => Some(Role::Write),
        _ => None,
    }
}
