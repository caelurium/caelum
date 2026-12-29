//! Best-effort, bounded disk cache. All callers run on service workers.
use super::{
    review::{LAST_PAGE, PAGE_SIZE},
    validate_head, PullRequestUrl,
};
use caelum_protocol::{GitHubPullRequestDetails, GitHubPullRequestFiles};
use rusqlite::{params, Connection, Transaction};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_ENTRIES: usize = 128;
const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_ENTRY_BYTES: usize = 4 * 1024 * 1024;
const MAX_AGE: i64 = 7 * 24 * 60 * 60 * 1_000_000_000;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CachedReview {
    pub details: GitHubPullRequestDetails,
    /// A contiguous prefix, stopping at the first uncached page.
    pub files: Option<GitHubPullRequestFiles>,
}

#[derive(Clone)]
pub(crate) struct Cache(PathBuf);

impl Cache {
    pub(crate) fn for_store(path: &Path) -> Self {
        let mut path = path.as_os_str().to_owned();
        path.push(".pr-cache-v1.sqlite3");
        Self(path.into())
    }

    pub(crate) fn load(&self, url: &str) -> Option<CachedReview> {
        PullRequestUrl::parse(url).ok()?;
        self.read(|tx| {
            let details: GitHubPullRequestDetails = get(tx, &key(url, "", "", 0))?;
            if details.pull_request.url != url {
                return None;
            }
            validate_head(&details.head_ref_oid).ok()?;
            validate_head(&details.base_ref_oid).ok()?;
            let fetch =
                |page| read_page(tx, url, &details.head_ref_oid, &details.base_ref_oid, page);
            let mut files = fetch(1);
            if let Some(files) = &mut files {
                while let Some(next) = files.next_page.and_then(fetch) {
                    files.files.extend(next.files);
                    files.next_page = next.next_page;
                }
            }
            Some(CachedReview { details, files })
        })
    }

    pub(crate) fn page(
        &self,
        url: &str,
        head: &str,
        base: &str,
        page: u32,
    ) -> Option<GitHubPullRequestFiles> {
        validate_head(head).ok()?;
        validate_head(base).ok()?;
        if !(1..=LAST_PAGE).contains(&page) {
            return None;
        }
        self.read(|tx| read_page(tx, url, head, base, page))
    }

    fn read<T>(&self, lookup: impl FnOnce(&Transaction<'_>) -> Option<T>) -> Option<T> {
        let mut db = self.open(false)?;
        let tx = db.transaction().ok()?;
        let result = lookup(&tx)?;
        tx.commit().ok()?;
        Some(result)
    }

    pub(crate) fn save_details(&self, details: &GitHubPullRequestDetails, observed: i64) {
        if PullRequestUrl::parse(&details.pull_request.url).is_ok()
            && validate_head(&details.head_ref_oid).is_ok()
            && validate_head(&details.base_ref_oid).is_ok()
        {
            let _ = self.put(
                &key(&details.pull_request.url, "", "", 0),
                details,
                observed,
            );
        }
    }

    pub(crate) fn save_page(
        &self,
        url: &str,
        head: &str,
        page: u32,
        files: &GitHubPullRequestFiles,
    ) {
        if PullRequestUrl::parse(url).is_ok()
            && validate_head(head).is_ok()
            && validate_head(&files.base_oid).is_ok()
            && (1..=LAST_PAGE).contains(&page)
            && valid_page(files, page)
        {
            let _ = self.put(&key(url, head, &files.base_oid, page), files, timestamp());
        }
    }

    fn open(&self, create: bool) -> Option<Connection> {
        if create {
            if let Some(parent) = self.0.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent).ok()?;
            }
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(false);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(&self.0).ok()?;
        } else if !self.0.is_file() {
            return None;
        }
        let db = Connection::open(&self.0).ok()?;
        db.busy_timeout(Duration::from_millis(50)).ok()?;
        if create {
            db.execute_batch(
                "PRAGMA auto_vacuum = FULL;
                CREATE TABLE IF NOT EXISTS entries (
                    key TEXT PRIMARY KEY, observed INTEGER NOT NULL,
                    used INTEGER NOT NULL, payload BLOB NOT NULL
                );",
            )
            .ok()?;
        }
        Some(db)
    }

    fn put(&self, key: &str, value: &impl Serialize, observed: i64) -> Option<()> {
        let payload = serde_json::to_vec(value).ok()?;
        if payload.len() > MAX_ENTRY_BYTES {
            return None;
        }
        let mut db = self.open(true)?;
        let tx = db.transaction().ok()?;
        let now = timestamp();
        tx.execute(
            "INSERT INTO entries VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT(key) DO UPDATE SET observed=excluded.observed,
                used=excluded.used, payload=excluded.payload
            WHERE excluded.observed >= entries.observed",
            params![key, observed, now, payload],
        )
        .ok()?;
        tx.execute("DELETE FROM entries WHERE observed < ?1", [now - MAX_AGE])
            .ok()?;
        prune(&tx, MAX_ENTRIES, MAX_BYTES)?;
        tx.commit().ok()
    }
}

pub(crate) fn timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .min(i64::MAX as u128) as i64
}

fn key(url: &str, head: &str, base: &str, page: u32) -> String {
    // Preserve the v1 JSON array key without building an intermediate JSON tree.
    serde_json::to_string(&(url, head, base, page)).expect("string and integer cache key")
}

fn get<T: DeserializeOwned>(tx: &Transaction<'_>, key: &str) -> Option<T> {
    // Reuse both statements across the contiguous pages and decode directly
    // from SQLite's row buffer before advancing the statement.
    let now = timestamp();
    let (id, value) = tx
        .prepare_cached(
            "SELECT rowid, payload FROM entries WHERE key=?1 AND observed>=?2 AND length(payload)<=?3",
        )
        .ok()?
        .query_row(params![key, now - MAX_AGE, MAX_ENTRY_BYTES], |row| {
            let bytes = row.get_ref(1)?.as_blob()?;
            Ok((row.get::<_, i64>(0)?, serde_json::from_slice(bytes).ok()))
        })
        .ok()?;
    let value = value?;
    tx.prepare_cached("UPDATE entries SET used=?2 WHERE rowid=?1")
        .ok()?
        .execute(params![id, now])
        .ok()?;
    Some(value)
}

fn read_page(
    tx: &Transaction<'_>,
    url: &str,
    head: &str,
    base: &str,
    page: u32,
) -> Option<GitHubPullRequestFiles> {
    let files: GitHubPullRequestFiles = get(tx, &key(url, head, base, page))?;
    (files.base_oid == base && valid_page(&files, page)).then_some(files)
}

fn valid_page(files: &GitHubPullRequestFiles, page: u32) -> bool {
    files.files.len() <= PAGE_SIZE
        && files
            .next_page
            .is_none_or(|next| next == page + 1 && next <= LAST_PAGE)
}

fn prune(tx: &Transaction<'_>, entries: usize, bytes: usize) -> Option<()> {
    tx.execute(
        "DELETE FROM entries WHERE rowid IN (
            SELECT id FROM (
                SELECT rowid AS id, row_number() OVER recent AS position,
                    sum(length(payload)) OVER recent AS total
                FROM entries WINDOW recent AS (ORDER BY used DESC, rowid DESC)
            ) WHERE position > ?1 OR total > ?2
        )",
        params![entries, bytes],
    )
    .ok()?;
    Some(())
}

#[cfg(test)]
mod tests;
