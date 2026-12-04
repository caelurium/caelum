use std::collections::BTreeMap;

use super::Occurrence;

const POLL_BACKOFF_MAX_MS: i64 = 15 * 60_000;

pub(super) fn bounded_replay(
    occurrences: Vec<Occurrence>,
    limit: usize,
) -> Result<Vec<Occurrence>, String> {
    let mut by_key: BTreeMap<String, Occurrence> = BTreeMap::new();
    for occurrence in occurrences {
        by_key.insert(occurrence.key.clone(), occurrence);
    }
    let mut occurrences: Vec<_> = by_key.into_values().collect();
    occurrences.sort_by_key(|occurrence| occurrence.at_ms);
    if occurrences.len() > limit {
        return Err(format!(
            "GitHub returned {} automation events, exceeding the {limit}-event replay limit; no events were consumed",
            occurrences.len()
        ));
    }
    Ok(occurrences)
}

pub(super) fn poll_backoff_ms(failures: u32, interval_ms: i64) -> i64 {
    let interval = interval_ms.max(1);
    let shift = failures.saturating_sub(1).min(6);
    interval
        .saturating_mul(1_i64 << shift)
        .min(POLL_BACKOFF_MAX_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn occurrence(key: &str, at_ms: i64) -> Occurrence {
        Occurrence {
            key: key.into(),
            at_ms,
            context: String::new(),
            repository: None,
            pull_request: None,
            base_oid: None,
        }
    }

    #[test]
    fn poll_backoff_grows_but_stays_bounded() {
        assert_eq!(poll_backoff_ms(1, 60_000), 60_000);
        assert_eq!(poll_backoff_ms(2, 60_000), 120_000);
        assert_eq!(poll_backoff_ms(3, 60_000), 240_000);
        assert_eq!(poll_backoff_ms(u32::MAX, 60_000), 15 * 60_000);
        assert_eq!(poll_backoff_ms(1, 0), 1);
    }

    #[test]
    fn replay_deduplicates_and_rejects_instead_of_truncating() {
        let replay = bounded_replay(
            vec![
                occurrence("b", 20),
                occurrence("a", 10),
                occurrence("b", 30),
            ],
            2,
        )
        .unwrap();
        assert_eq!(replay, vec![occurrence("a", 10), occurrence("b", 30)]);

        let error = bounded_replay(
            vec![
                occurrence("a", 10),
                occurrence("b", 20),
                occurrence("c", 30),
            ],
            2,
        )
        .unwrap_err();
        assert!(error.contains("replay limit"));
    }
}
