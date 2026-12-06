use rune::Tx;

use crate::{
    Workspace,
    live::{live, live_mut},
};

use super::Screen;

pub fn open_link(s: &mut Workspace, index: usize, url: &str, tx: &mut Tx) {
    if external(url, tx) {
        return;
    }
    let project = live(s).app.sessions[index].scope.project.clone();
    open(s, &project, None, url, Some(index));
}

pub(super) fn open_file_link(s: &mut Workspace, project: &str, base: &str, url: &str, tx: &mut Tx) {
    if external(url, tx) {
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
        if let Ok(relative) = path.strip_prefix(project) {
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
            live.app.select(index);
        }
        live.panels.pending_line = line.map(|line| (project.to_owned(), path.clone(), line));
        live.app.open_file(project.to_owned(), path);
        live.panels.inspector = Screen::Files;
        live.panels.preview_page = line.unwrap_or(1).saturating_sub(1) / 200;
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
