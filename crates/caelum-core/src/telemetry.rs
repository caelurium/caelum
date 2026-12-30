//! Local completed-turn accounting. The writer accepts bounded numeric records,
//! never conversation content. Queries run behind already accepted writes.
use caelum_protocol::{OpenCodeStats, OpenCodeStatsFilter, StatsProvider};
use rusqlite::{params, Connection, ErrorCode};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, OnceLock,
    },
    time::{Duration, Instant},
};

mod meter;
mod pricing;
mod query;
mod resonance;
mod session;
#[cfg(test)]
mod tests;
mod turns;

use meter::Meter;
pub use pricing::estimated_cost_by_type;
pub(crate) use pricing::Prices;
pub(crate) use resonance::execution_enabled;
pub use session::SessionSpend;
pub(crate) use turns::boat;
pub(crate) use turns::Tracking;
pub use turns::TurnUsage;

#[derive(Clone, Debug)]
pub struct Record {
    // Export-only context. Branches never enter usage storage or the wire format.
    pub(crate) pr: Option<u64>,
    pub(crate) pr_branch: Option<String>,
    execution: Option<Box<resonance::execution::Evidence>>,
    project: String,
    provider: StatsProvider,
    session: String,
    turn: String,
    model: String,
    timestamp: u64,
    duration: u64,
    steps: u64,
    meter: Meter,
    estimated: bool,
    outcome: Option<&'static str>,
}

impl Record {
    /// Whether this turn belongs to the exact SQL tuple read for a session.
    pub fn affects(&self, key: &crate::application::SessionKey) -> bool {
        if self.project != key.scope.project {
            return false;
        }
        let (provider, session) = turns::session_identity(&key.scope, &key.id);
        self.provider == provider && self.session == session
    }

    fn valid(&self) -> bool {
        !self.project.is_empty()
            && self.project.len() <= 8192
            && [&self.session, &self.turn, &self.model]
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 512)
    }
    fn insert(&self, db: &Connection) -> rusqlite::Result<usize> {
        let m = &self.meter;
        db.execute("INSERT INTO turns (project_path,provider,session_id,turn_id,model,timestamp,duration_ms,input_tokens,output_tokens,cached_tokens,cache_write_tokens,reasoning_tokens,estimated_cost_usd,estimated_tokens,steps,reported_cost,unpriced_steps,outcome)
           VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
           ON CONFLICT(project_path,provider,session_id,turn_id) DO NOTHING",params![
            self.project,self.provider.name(),self.session,self.turn,self.model,self.timestamp,self.duration,
             m.input,m.output,m.read,m.write,m.reasoning,m.cost.or_else(|| m.price(&self.model)),self.estimated,self.steps,
             m.cost.is_some() && !m.estimated_cost,m.unpriced_steps,self.outcome
        ])
    }
}

#[derive(Clone, Default)]
pub(crate) struct Store {
    jobs: Arc<OnceLock<crate::blocking_actor::BlockingActor<Result<Connection, String>>>>,
    export: Arc<OnceLock<Option<resonance::Exporter>>>,
    dropped: Arc<AtomicU64>,
}

impl Store {
    pub(crate) fn open(&self, workspace: &Path) {
        self.jobs.get_or_init(|| {
            let actor = crate::blocking_actor::BlockingActor::spawn(
                "caelum-turn-usage",
                Err("Usage storage is unavailable.".into()),
            );
            let path = workspace.with_file_name("usage-v1.sqlite3");
            let export = self.export.clone();
            actor.try_post(move |db| {
                *db = open(&path).map_err(|e| e.to_string());
                export.get_or_init(resonance::Exporter::configured);
            });
            actor
        });
    }

    pub(crate) fn record(&self, row: Record) {
        let dropped = self.dropped.clone();
        let export = self.export.clone();
        if !row.valid()
            || !self.jobs.get().is_some_and(|actor| {
                actor.try_post(move |db| {
                    match db.as_ref().ok().and_then(|db| row.insert(db).ok()) {
                        Some(1) => {
                            if let Some(Some(exporter)) = export.get() {
                                exporter.submit(row);
                            }
                        }
                        Some(_) => {} // Duplicate event replay.
                        None => {
                            dropped.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                })
            })
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn read(
        &self,
        filter: &OpenCodeStatsFilter,
        server: bool,
        prices: Arc<Prices>,
    ) -> Result<OpenCodeStats, String> {
        let tx = self
            .jobs
            .get()
            .ok_or("Local usage storage is unavailable.")?;
        let filter = filter.clone();
        let mut stats = tx
            .call(move |db| {
                db.as_ref().map_err(Clone::clone).and_then(|db| {
                    query::read(db, &filter, server, &prices).map_err(|e| e.to_string())
                })
            })
            .ok_or("Usage storage closed.")??;
        stats.dropped = self.dropped.load(Ordering::Relaxed);
        Ok(stats)
    }

    pub(crate) fn stats(
        &self,
        server: Option<(&crate::opencode::OpenCodeProvider, &str)>,
        filter: &OpenCodeStatsFilter,
    ) -> Result<OpenCodeStats, String> {
        if matches!((filter.from,filter.to),(Some(a),Some(b)) if a>=b) {
            return Err("Statistics end must be after start.".into());
        }
        let include = filter.provider.is_none_or(|p| p == StatsProvider::OpenCode);
        let authoritative = server.filter(|_| include).and_then(|(provider, project)| {
            let mut request = filter.clone();
            request.timezone = Some("UTC".into());
            if let Some(root) = &filter.project {
                // OpenCode indexes a repository (including its sandboxes) by ID.
                // Local turns keep the exact checkout where they were recorded.
                let projects = provider.stats_projects(project).ok()?;
                let repo = projects
                    .iter()
                    .find(|p| &p.canonical == root)
                    .or_else(|| projects.iter().find(|p| p.sandboxes.contains(root)))
                    .or_else(|| {
                        projects.iter().find(|p| {
                            filter.checkouts.contains(&p.canonical)
                                || p.sandboxes
                                    .iter()
                                    .any(|path| filter.checkouts.contains(path))
                        })
                    })?;
                request.project = Some(repo.id.clone());
            }
            provider.session_stats(project, &request).ok()
        });
        let prices = server
            .and_then(|(provider, project)| provider.stats_prices(project))
            .unwrap_or_default();
        let mut stats = self.read(filter, authoritative.is_some(), prices.clone())?;
        stats.recorded_only = include && authoritative.is_none();
        if let Some(mut history) = authoritative {
            query::price_history(&mut history, &prices);
            query::merge(&mut stats, history);
        }
        Ok(stats)
    }
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    open_with_retry(|| Connection::open(path))
}

fn open_with_retry(
    mut connect: impl FnMut() -> rusqlite::Result<Connection>,
) -> rusqlite::Result<Connection> {
    // The previous writer can still be closing its WAL after workspace recovery.
    // SQLite may return BUSY here without waiting for its normal busy timeout.
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        match connect().and_then(initialize) {
            Err(e)
                if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

fn initialize(db: Connection) -> rusqlite::Result<Connection> {
    db.execute_batch("PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS turns (
            project_path TEXT NOT NULL,provider TEXT NOT NULL,session_id TEXT NOT NULL,turn_id TEXT NOT NULL,model TEXT NOT NULL,
            timestamp INTEGER NOT NULL,duration_ms INTEGER NOT NULL,input_tokens INTEGER NOT NULL,output_tokens INTEGER NOT NULL,
            cached_tokens INTEGER NOT NULL,cache_write_tokens INTEGER NOT NULL,reasoning_tokens INTEGER NOT NULL,estimated_cost_usd REAL,
            estimated_tokens INTEGER NOT NULL,PRIMARY KEY(project_path,provider,session_id,turn_id)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS turns_by_time ON turns(timestamp);
        CREATE INDEX IF NOT EXISTS turns_by_provider ON turns(provider,timestamp);")?;
    // Older records only measured turns. Preserve their one-step-per-prompt baseline.
    if !db
        .prepare("SELECT * FROM turns LIMIT 0")?
        .column_names()
        .any(|name| name == "steps")
    {
        db.execute(
            "ALTER TABLE turns ADD COLUMN steps INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }
    // Older rows mixed provider amounts and local estimates. Treat them conservatively.
    for column in ["reported_cost", "unpriced_steps"] {
        if !db
            .prepare("SELECT * FROM turns LIMIT 0")?
            .column_names()
            .any(|name| name == column)
        {
            db.execute(
                &format!("ALTER TABLE turns ADD COLUMN {column} INTEGER NOT NULL DEFAULT 0"),
                [],
            )?;
        }
    }
    // A recorded turn is not proof of success. Older rows stay unknown.
    if !db
        .prepare("SELECT * FROM turns LIMIT 0")?
        .column_names()
        .any(|name| name == "outcome")
    {
        db.execute("ALTER TABLE turns ADD COLUMN outcome TEXT", [])?;
    }
    Ok(db)
}
