use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, Params, Row, Transaction};
use thiserror::Error;

use crate::blocking_actor::BlockingActor;

mod branches;
mod migrations;
mod projects;
mod restore;
mod sessions;
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionBranchHistory {
    pub branch: Option<String>,
    pub branches: Vec<String>,
}

/// Thread-safe access to Caelum's app-owned workspace metadata database.
/// A dedicated worker owns the SQLite connection. Calls wait for completion.
/// Provider conversation history is deliberately never stored here.
#[derive(Clone)]
pub struct WorkspaceDatabase {
    connection: BlockingActor<Connection>,
}

impl WorkspaceDatabase {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DatabaseError> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|source| DatabaseError::CreateDirectory {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let mut connection = Connection::open(path)?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        migrations::migrate(&mut connection)?;

        Ok(Self {
            connection: BlockingActor::spawn("caelum-workspace-db", connection),
        })
    }

    fn call<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Connection) -> Result<T, DatabaseError> + Send + 'static,
    ) -> Result<T, DatabaseError> {
        self.connection
            .call(job)
            .ok_or(DatabaseError::WorkerClosed)?
    }

    fn transaction<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Transaction<'_>) -> Result<T, DatabaseError> + Send + 'static,
    ) -> Result<T, DatabaseError> {
        self.call(move |connection| {
            let tx = connection.transaction()?;
            let result = job(&tx)?;
            tx.commit()?;
            Ok(result)
        })
    }
}

fn execute_cached(
    connection: &Connection,
    sql: &'static str,
    params: impl Params,
) -> rusqlite::Result<usize> {
    connection.prepare_cached(sql)?.execute(params)
}

fn text<'a>(row: &'a Row<'_>, column: usize) -> rusqlite::Result<&'a str> {
    Ok(row.get_ref(column)?.as_str()?)
}

fn require_project(connection: &Connection, path: &str) -> Result<(), DatabaseError> {
    let exists = connection
        .prepare_cached("SELECT 1 FROM projects WHERE path = ?1")?
        .exists([path])?;
    if !exists {
        return Err(DatabaseError::UnknownProject(path.to_owned()));
    }
    Ok(())
}

fn validate_provider(provider: &str) -> Result<&'static str, DatabaseError> {
    match provider {
        "codex" => Ok("codex"),
        "opencode" => Ok("opencode"),
        _ => Err(DatabaseError::UnsupportedProvider(provider.to_owned())),
    }
}

fn validate_nonempty(field: &'static str, value: &str) -> Result<(), DatabaseError> {
    if value.trim().is_empty() {
        Err(DatabaseError::InvalidValue(field))
    } else {
        Ok(())
    }
}

fn unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .min(i64::MAX as u64) as i64
}

#[derive(Debug, Error)]
pub enum DatabaseError {
    #[error("could not create app data directory '{path}': {source}")]
    CreateDirectory {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("workspace database worker has stopped")]
    WorkerClosed,
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error("workspace database schema version {0} is newer than this application supports")]
    UnsupportedSchema(i64),
    #[error("workspace database contains an unsupported provider '{0}'")]
    UnsupportedProvider(String),
    #[error("project is not present in the workspace database: {0}")]
    UnknownProject(String),
    #[error("invalid workspace database value: {0}")]
    InvalidValue(&'static str),
}
