//! Read-only folder discovery for a personal SSH host. Browsing starts its
//! own verified OpenSSH master and never opens a checkout or Git repository.

use super::{request::SshRequest, start_master, Access, Login};
use crate::remote::{valid_root, SshMachine};
use russh_sftp::{
    client::{error::Error as SftpError, RawSftpSession},
    protocol::{Name, StatusCode},
};
use std::time::Duration;

const MAX_FOLDERS: usize = 500;
const MAX_ENTRIES: usize = 4096;
const MAX_PAGES: usize = 64;
const MAX_LIST_BYTES: usize = 1024 * 1024;
const BROWSE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshDirectory {
    pub path: String,
    /// Child basenames only, sorted and capped at 500.
    pub folders: Vec<String>,
    pub truncated: bool,
}

pub type SshDirectoryRequest = SshRequest<SshDirectory>;

/// Browse one remote directory through the user's own OpenSSH configuration.
/// `None` starts at the server-side home; `Some` must be an absolute remote path.
pub fn browse_ssh_directory(
    machine: SshMachine,
    directory: Option<String>,
    wake: impl Fn() + Send + 'static,
) -> Result<SshDirectoryRequest, String> {
    machine.validate()?;
    if let Some(path) = directory.as_deref() {
        if !path.starts_with('/') {
            return Err("Enter the remote folder’s absolute path, starting with /.".into());
        }
        if !valid_browse_root(path) {
            return Err("The remote folder path is not supported.".into());
        }
    }
    SshRequest::start(
        "caelum-ssh-browse",
        async move {
            let tunnel = start_master(Login::Personal(&machine), "").await?;
            browse_directory(&tunnel.access, directory.as_deref()).await
        },
        wake,
    )
}

async fn browse_directory(
    access: &Access,
    directory: Option<&str>,
) -> Result<SshDirectory, String> {
    access
        .bounded(BROWSE_TIMEOUT, async {
            let requested = match directory {
                Some(path) => path.to_owned(),
                None => remote_home(access).await?,
            };
            let (_channel, stream) = access.sftp_stream().await?;
            let session = RawSftpSession::new(stream);
            session
                .init()
                .await
                .map_err(|e| format!("Could not start SFTP folder browsing: {e}"))?;
            let path = session
                .realpath(requested)
                .await
                .map_err(|e| format!("Could not resolve the remote folder: {e}"))?
                .files
                .into_iter()
                .next()
                .map(|file| file.filename)
                .filter(|path| valid_browse_root(path))
                .ok_or("The SSH server returned an unsupported folder path.")?;
            let metadata = session
                .lstat(path.as_str())
                .await
                .map_err(|e| format!("Could not inspect the remote folder: {e}"))?;
            if !metadata.attrs.is_dir() {
                return Err("The remote path is not a folder.".into());
            }
            let handle = session
                .opendir(path.as_str())
                .await
                .map_err(|e| format!("Could not open the remote folder: {e}"))?;
            let listing = collect(&session, handle.handle.as_str(), &path).await;
            let _ = session.close(handle.handle).await;
            let (folders, truncated) = listing?;
            Ok(SshDirectory {
                path,
                folders,
                truncated,
            })
        })
        .await
}

async fn remote_home(access: &Access) -> Result<String, String> {
    let output = access
        .exec("printenv", &["HOME"])
        .await
        .map_err(|e| format!("Could not find the SSH home folder: {e}"))?;
    let text = output
        .text()
        .map_err(|e| format!("Could not find the SSH home folder: {e}"))?;
    let path = text.strip_suffix('\n').unwrap_or(text);
    if !valid_browse_root(path) {
        return Err("The SSH server did not return a supported home folder.".into());
    }
    Ok(path.to_owned())
}

async fn collect(
    session: &RawSftpSession,
    handle: &str,
    directory: &str,
) -> Result<(Vec<String>, bool), String> {
    let mut listing = Listing::default();
    loop {
        if listing.pages >= MAX_PAGES {
            listing.truncated = true;
            break;
        }
        match session.readdir(handle).await {
            Ok(page) => {
                if listing.page(page, directory) {
                    break;
                }
            }
            Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => break,
            Err(error) => return Err(format!("Could not list the remote folder: {error}")),
        }
    }
    Ok(listing.finish())
}

#[derive(Default)]
struct Listing {
    folders: Vec<String>,
    entries: usize,
    bytes: usize,
    pages: usize,
    truncated: bool,
}

impl Listing {
    /// Returns true when a bound ended the scan before the directory did.
    fn page(&mut self, page: Name, directory: &str) -> bool {
        self.pages += 1;
        for file in page.files {
            self.entries += 1;
            self.bytes = self
                .bytes
                .saturating_add(file.filename.len())
                .saturating_add(file.longname.len());
            if file.attrs.is_dir() && valid_child(directory, &file.filename) {
                self.folders.push(file.filename);
            }
            if self.entries >= MAX_ENTRIES
                || self.bytes >= MAX_LIST_BYTES
                || self.folders.len() > MAX_FOLDERS
            {
                self.truncated = true;
                return true;
            }
        }
        false
    }

    fn finish(mut self) -> (Vec<String>, bool) {
        self.folders.sort_unstable();
        if self.folders.len() > MAX_FOLDERS {
            self.truncated = true;
            self.folders.truncate(MAX_FOLDERS);
        }
        (self.folders, self.truncated)
    }
}

fn valid_browse_root(path: &str) -> bool {
    path == "/" || valid_root(path)
}

fn valid_child(directory: &str, name: &str) -> bool {
    if name.is_empty() || name.contains('/') {
        return false;
    }
    let path = if directory == "/" {
        format!("/{name}")
    } else {
        format!("{directory}/{name}")
    };
    valid_root(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh_sftp::protocol::{File, FileAttributes};

    fn file(name: impl Into<String>, directory: bool) -> File {
        File {
            filename: name.into(),
            longname: String::new(),
            attrs: if directory {
                FileAttributes::dummy()
            } else {
                FileAttributes::default()
            },
        }
    }

    fn page(files: Vec<File>) -> Name {
        Name { id: 0, files }
    }

    #[test]
    fn listing_stops_after_the_entry_limit_for_tiny_files() {
        let mut listing = Listing::default();
        let files = (0..MAX_ENTRIES + 10)
            .map(|index| file(format!("f{index}"), false))
            .collect();
        assert!(listing.page(page(files), "/home"));
        assert_eq!(listing.entries, MAX_ENTRIES);
        let entries = listing.entries;
        let (folders, truncated) = listing.finish();
        assert!(folders.is_empty());
        assert!(truncated);
        assert_eq!(entries, MAX_ENTRIES);
    }

    #[test]
    fn listing_stops_at_the_folder_limit_and_returns_a_sorted_subset() {
        let mut listing = Listing::default();
        let files = (0..MAX_FOLDERS + 10)
            .rev()
            .map(|index| file(format!("dir {index:04}"), true))
            .collect();
        assert!(listing.page(page(files), "/"));
        assert_eq!(listing.folders.len(), MAX_FOLDERS + 1);
        let (folders, truncated) = listing.finish();
        assert!(truncated);
        assert_eq!(folders.len(), MAX_FOLDERS);
        assert!(folders.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn paths_use_git_root_rules_but_allow_the_browsing_root() {
        assert!(valid_browse_root("/"));
        assert!(valid_browse_root("/home/Boat's checkout"));
        assert!(!valid_browse_root("relative"));
        assert!(!valid_browse_root("/home/../etc"));
        assert!(!valid_browse_root("/home\n"));
        assert!(!valid_browse_root(&format!("/{}", "a".repeat(4096))));
        assert!(valid_child("/", "Boat's checkout"));
        assert!(valid_child("/home", "quoted \" name"));
        assert!(!valid_child("/", ""));
        assert!(!valid_child("/", ".."));
        assert!(!valid_child("/home", "line\nbreak"));
    }

    #[test]
    fn requests_reject_relative_control_and_oversized_remote_paths() {
        let machine = SshMachine {
            name: "Fixture".into(),
            destination: "dev-box".into(),
            port: None,
        };
        for path in [
            String::new(),
            "relative/path".into(),
            "~/project".into(),
            "/home/../etc".into(),
            "/line\nbreak".into(),
            "/".repeat(4097),
        ] {
            let error = browse_ssh_directory(machine.clone(), Some(path), || {}).unwrap_err();
            assert!(!error.is_empty());
        }
        let mut invalid = machine;
        invalid.destination = "-oProxyCommand=boom".into();
        assert!(browse_ssh_directory(invalid, None, || {}).is_err());
    }
}
