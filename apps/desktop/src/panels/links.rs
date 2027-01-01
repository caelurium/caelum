use caelum_core::application::FeedSession;
use rune::Tx;

use crate::{
    Workspace,
    live::{live, live_mut},
};

use super::Screen;

pub fn open_link(s: &mut Workspace, index: usize, url: &str, tx: &mut Tx) {
    open_chat_link(s, &FeedSession::Local(index), url, tx)
}

pub(crate) fn open_chat_link(s: &mut Workspace, owner: &FeedSession, url: &str, tx: &mut Tx) {
    if external(url, tx) {
        return;
    }
    let l = live(s);
    let (project, index) = match owner {
        FeedSession::Local(index) => {
            let Some(session) = l.app.sessions.get(*index) else {
                return;
            };
            (session.scope.project.clone(), Some(*index))
        }
        FeedSession::Vm(link) => {
            if !l.managed_thread()
                || l.app.selected_feed_session().as_ref() != Some(owner)
                || !l.app.can_open_vm_session(&link.checkout)
            {
                return;
            }
            (
                caelum_core::remote::native::project_key(&link.checkout),
                None,
            )
        }
    };
    open(s, &project, None, url, index);
}

pub(super) fn open_file_link(s: &mut Workspace, project: &str, base: &str, url: &str, tx: &mut Tx) {
    if external(url, tx)
        || !super::files::sync_document(live_mut(s)).is_some_and(|(p, f)| p == project && f == base)
    {
        return;
    }
    open(s, project, Some(base), url, None);
}

fn external(url: &str, tx: &mut Tx) -> bool {
    if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
        let _ = tx.open_url(url);
        true
    } else {
        false
    }
}

fn open(s: &mut Workspace, project: &str, base: Option<&str>, url: &str, index: Option<usize>) {
    let (path, line) = target(url);
    let decoded = if path.is_empty() {
        if line.is_some() {
            base.map(str::to_owned)
        } else {
            None
        }
    } else {
        let decoded = decode_path(path);
        if has_scheme(&decoded) {
            None
        } else {
            match base {
                Some(base) => resolve(base, &decoded),
                None => Some(decoded),
            }
        }
    };
    let Some(decoded) = decoded else {
        return;
    };
    let path = std::path::Path::new(&decoded);
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return;
    }
    let target = if path.is_absolute() {
        let root = live(s).app.checkout_directory(project);
        if let Ok(relative) = path.strip_prefix(root.as_ref()) {
            Some(relative.to_string_lossy().into_owned())
        } else if caelum_core::remote::native::checkout_id(project).is_none() {
            Some(decoded)
        } else {
            None
        }
    } else {
        Some(decoded)
    };
    if let Some(path) = target {
        let live = live_mut(s);
        live.panels.clear_routes();
        if let Some(index) = index {
            if live.shows_split(live.window_width.get()) {
                crate::split::choose_session(live, index);
            } else {
                live.app.select(index);
            }
        }
        super::files::open(live, project, &path, line);
        live.panels.inspector = Screen::Files;
        s.inspector.set_open(true);
    }
}

fn target(url: &str) -> (&str, Option<usize>) {
    let (path, fragment) = url
        .split_once('#')
        .map_or((url, None), |(path, fragment)| (path, Some(fragment)));
    let line = fragment.and_then(line_fragment);
    if line.is_none()
        && let Some((path, line)) = path.rsplit_once(':')
        && line.parse::<usize>().is_ok()
    {
        return (path, line.parse().ok());
    }
    (path, line)
}

fn line_fragment(fragment: &str) -> Option<usize> {
    fragment
        .strip_prefix('L')?
        .split('-')
        .next()?
        .parse::<usize>()
        .ok()
}

fn decode_path(path: &str) -> String {
    let path = if let Some(rest) = path.strip_prefix("file://") {
        rest.strip_prefix("localhost")
            .filter(|path| path.starts_with('/'))
            .unwrap_or(rest)
    } else {
        path
    };
    percent_decode(path)
}

fn has_scheme(path: &str) -> bool {
    let Some((scheme, _)) = path.split_once(':') else {
        return false;
    };
    let mut characters = scheme.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn resolve(base: &str, target: &str) -> Option<String> {
    let target = std::path::Path::new(target);
    if target.is_absolute() {
        return Some(target.to_string_lossy().into_owned());
    }
    let joined = std::path::Path::new(base)
        .parent()
        .unwrap_or_else(|| std::path::Path::new(""))
        .join(target);
    normalize(&joined)
}

fn normalize(path: &std::path::Path) -> Option<String> {
    let mut out = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Prefix(_) | std::path::Component::RootDir => {
                out.push(component.as_os_str())
            }
            std::path::Component::Normal(part) => out.push(part),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
        }
    }
    Some(out.to_string_lossy().into_owned())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_owned())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{chat_preview, inspector_project};
    use caelum_core::application::{Command, Provider, Scope, Task};

    fn general() -> Workspace {
        let mut s = Workspace::live(None);
        let app = &mut live_mut(&mut s).app;
        let index = app.new_session(Scope {
            project: "/scratch".into(),
            provider: Provider::OpenCode,
        });
        app.sessions[index].unbound = true;
        app.select(index);
        s
    }

    #[test]
    fn general_links_read_only_the_requested_file_and_keep_the_first_line() {
        for suffix in ["#L10", "#L10-L20", ":10"] {
            let mut s = general();
            let url = format!("file://localhost/tmp/plan%20A.md{suffix}");
            open_link(&mut s, 0, &url, &mut Tx::default());
            let l = live_mut(&mut s);
            assert_eq!(inspector_project(l), None);
            assert_eq!(
                l.panels.pending_line,
                Some(("/scratch".into(), "/tmp/plan A.md".into(), 10))
            );
            let tasks = l
                .app
                .commands()
                .into_iter()
                .filter_map(|(_, command)| match command {
                    Command::Task(task) => Some(task),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert!(matches!(&tasks[..], [Task::File { project, path }]
                if project == "/scratch" && path == "/tmp/plan A.md"));
            let checkout = &l.app.services.checkouts["/scratch"];
            assert!(checkout.tabs.is_empty() && checkout.selected_file.is_none());
        }
    }

    #[test]
    fn general_links_preserve_traversal_and_remote_checkout_boundaries() {
        let mut s = general();
        let mut tx = Tx::default();
        open_link(&mut s, 0, "file:///scratch/docs/guide.md", &mut tx);
        for url in ["file:///tmp/%2E%2E/secret", "../secret", "ftp://host/file"] {
            open_link(&mut s, 0, url, &mut tx);
        }
        open_file_link(&mut s, "/scratch", "docs/guide.md", "../../secret", &mut tx);
        assert_eq!(
            chat_preview(live(&s)),
            Some(&("/scratch".into(), "docs/guide.md".into()))
        );
        let l = live_mut(&mut s);
        l.app.sessions[0].scope.project = caelum_core::remote::native::project_key("remote");
        l.sync_panels();
        l.app.commands();
        open_link(&mut s, 0, "file:///tmp/local.md", &mut tx);
        assert!(chat_preview(live(&s)).is_none());
        assert!(live_mut(&mut s).app.commands().is_empty());
    }

    #[test]
    fn a_preview_belongs_to_the_focused_chat_even_when_sessions_share_a_directory() {
        let mut s = general();
        let l = live_mut(&mut s);
        let other = l
            .app
            .new_background_session(l.app.sessions[0].scope.clone());
        l.app.sessions[other].unbound = true;
        l.app.open_file("/scratch".into(), "existing.rs".into());
        open_link(&mut s, 0, "file:///tmp/notes.md#L12", &mut Tx::default());
        let l = live_mut(&mut s);
        l.sync_panels();
        assert_eq!(l.panels.active_document.as_ref(), chat_preview(l));
        l.app.select(other);
        l.sync_panels();
        assert!(l.panels.active_document.is_none());
        assert!(l.panels.pending_line.is_none());
        l.app.sessions[other].unbound = false;
        l.sync_panels();
        open_file_link(
            &mut s,
            "/scratch",
            "/tmp/notes.md",
            "stale.rs",
            &mut Tx::default(),
        );
        let l = live(&s);
        assert_eq!(
            l.panels.active_document,
            Some(("/scratch".into(), "existing.rs".into()))
        );
        assert_eq!(l.app.services.checkouts["/scratch"].tabs, ["existing.rs"]);
    }
}
