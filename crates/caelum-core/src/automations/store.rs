//! Durable SQLite state for automation definitions, event cursors, ledgers and runs.
//!
//! One exclusive lock file makes the store single-owner across processes. All
//! writes use transactions so a crash cannot advance a cursor without its
//! occurrences, or claim a run without recording it.

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::Connection;

mod checkouts;
mod definitions;
mod events;
mod inbox;
mod records;
mod runs;

pub(crate) struct Store {
    connection: Connection,
    lock: File,
}

impl Drop for Store {
    fn drop(&mut self) {
        // A concurrent fork can briefly retain the descriptor after close.
        let _ = self.lock.unlock();
    }
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|error| {
                format!("Could not create automation storage directory: {error}")
            })?;
        }
        let lock = lock_storage(&path.with_extension("lock"))?;
        let mut connection = Connection::open(path)
            .map_err(|error| format!("Could not open automation storage: {error}"))?;
        #[cfg(unix)]
        restrict(path)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .and_then(|()| connection.pragma_update(None, "journal_mode", "WAL"))
            .and_then(|()| connection.pragma_update(None, "synchronous", "FULL"))
            .and_then(|()| connection.pragma_update(None, "foreign_keys", "ON"))
            .map_err(|error| format!("Could not configure automation storage: {error}"))?;
        let migration = connection.transaction().map_err(|e| e.to_string())?;
        records::migrate(&migration)?;
        migration.commit().map_err(|e| e.to_string())?;
        #[cfg(unix)]
        for suffix in ["-wal", "-shm", "-journal"] {
            let mut sidecar = path.as_os_str().to_os_string();
            sidecar.push(suffix);
            let sidecar = Path::new(&sidecar);
            if sidecar.exists() {
                restrict(sidecar)?;
            }
        }
        Ok(Self { connection, lock })
    }
}

fn lock_storage(path: &Path) -> Result<File, String> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options.open(path).map_err(|error| {
        format!(
            "Could not open automation storage lock '{}': {error}",
            path.display()
        )
    })?;
    lock.try_lock()
        .map_err(|_| "Another Caelum instance is already running automations.".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        lock.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| {
                format!(
                    "Could not secure automation storage lock '{}': {error}",
                    path.display()
                )
            })?;
    }
    Ok(lock)
}

#[cfg(unix)]
fn restrict(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|error| {
        format!(
            "Could not secure automation storage '{}': {error}",
            path.display()
        )
    })
}

pub(crate) fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("CAELUM_AUTOMATIONS_STATE") {
        return PathBuf::from(path);
    }
    if let Some(path) = std::env::var_os("CAELUM_STATE") {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent() {
            return parent.join("automations-v1.sqlite3");
        }
    }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join(".caelum")
        .join("automations-v1.sqlite3")
}
