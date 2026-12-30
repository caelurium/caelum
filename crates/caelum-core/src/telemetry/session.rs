use super::{turns::session_identity, Store};
use crate::application::SessionKey;
use rusqlite::Connection;
use std::sync::{mpsc, Arc};

/// Completed turns observed by this installation, across all models in the session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SessionSpend {
    pub turns: u64,
    pub priced: u64,
    pub estimated: u64,
    pub usd: Option<f64>,
}

impl Store {
    /// Run behind accepted writes. Re-reading a session replaces its previous snapshot.
    pub(crate) fn session_spend(
        &self,
        key: SessionKey,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> mpsc::Receiver<SessionSpend> {
        let (send, receive) = mpsc::channel();
        if let Some(actor) = self.jobs.get() {
            actor.try_post(move |db| {
                // Only a successful query can establish that a session is empty.
                // Disconnect before waking the UI so it can retry a failed read.
                if let Some(spend) = db.as_ref().ok().and_then(|db| read(db, &key).ok()) {
                    if send.send(spend).is_err() {
                        return;
                    }
                } else {
                    drop(send);
                }
                wake();
            });
        }
        receive
    }
}

fn read(db: &Connection, key: &SessionKey) -> rusqlite::Result<SessionSpend> {
    let (provider, id) = session_identity(&key.scope, &key.id);
    // A turn without a usage report or visible text has no basis for a price, even
    // if the fallback text estimator stored a zero for a model with known rates.
    db.query_row(
        "SELECT count(*), count(cost) FILTER (WHERE unpriced_steps = 0),
                count(cost) FILTER (WHERE NOT reported_cost), sum(cost)
         FROM (SELECT reported_cost, unpriced_steps,
                 CASE WHEN estimated_tokens AND input_tokens = 0 AND output_tokens = 0
                      THEN NULL ELSE estimated_cost_usd END AS cost
               FROM turns WHERE project_path = ?1 AND provider = ?2 AND session_id = ?3)",
        (&key.scope.project, provider.name(), id),
        |r| {
            Ok(SessionSpend {
                turns: r.get(0)?,
                priced: r.get(1)?,
                estimated: r.get(2)?,
                usd: r.get(3)?,
            })
        },
    )
}
