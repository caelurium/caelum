use super::{Application, age, list::Visible};
use chrono::{DateTime, Local, TimeZone};
use rune::Tx;

pub(super) enum Recency {
    Paused {
        displayed_at: u64,
    },
    Showing {
        displayed_at: u64,
        wake_at: Option<u64>,
        midnight: Option<u64>,
    },
}

impl Recency {
    pub(super) fn displayed_at(&self) -> u64 {
        match self {
            Self::Paused { displayed_at } | Self::Showing { displayed_at, .. } => *displayed_at,
        }
    }

    pub(super) fn refresh(
        &mut self,
        visible: &Visible,
        app: &Application,
        now: u64,
        tx: &mut Tx,
    ) -> bool {
        let previous = self.displayed_at();
        let mut changed = false;
        // Cache the calendar boundary independently of earlier age-label wakes.
        let midnight = if visible.calendar() {
            let boundary = match *self {
                Self::Showing {
                    midnight: Some(at), ..
                } if previous <= now => Some(at),
                _ => next_midnight(previous.min(now), &Local),
            };
            if boundary.is_some_and(|at| at <= previous.max(now)) {
                changed = true;
                next_midnight(now, &Local)
            } else {
                boundary
            }
        } else {
            None
        };
        let mut deadline = midnight;
        for at in visible.rows().filter_map(|row| row.last_activity(app)) {
            let (label, next) = age(Some(at), now);
            changed = changed || label != age(Some(at), previous).0;
            if let Some(next) = next {
                deadline = Some(deadline.map_or(next, |at| at.min(next)));
            }
        }
        if let Some(at) = deadline
            && !matches!(*self, Self::Showing { wake_at: Some(wake), .. } if wake == at && now < wake)
        {
            tx.wake_after(std::time::Duration::from_millis(
                at.saturating_sub(now).max(1),
            ));
        }
        *self = Self::Showing {
            displayed_at: now,
            wake_at: deadline,
            midnight,
        };
        changed
    }
}

fn next_midnight(now: u64, zone: &impl TimeZone) -> Option<u64> {
    let today = DateTime::from_timestamp_millis(now.try_into().ok()?)?.with_timezone(zone);
    let midnight = today.date_naive().succ_opt()?.and_hms_opt(0, 0, 0)?;
    // Some zones repeat midnight or jump over it (occasionally an entire date).
    (0..=1440).find_map(|minute| {
        let time = midnight.checked_add_signed(chrono::Duration::minutes(minute))?;
        zone.from_local_datetime(&time)
            .earliest()?
            .timestamp_millis()
            .try_into()
            .ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use caelum_core::application::{FeedSession, Provider, Scope};

    #[test]
    fn midnight_deadline_follows_the_zone_not_utc() {
        let hour = 3_600_000;
        let east = chrono::FixedOffset::east_opt(10 * 3600).unwrap();
        let west = chrono::FixedOffset::west_opt(8 * 3600).unwrap();
        assert_eq!(next_midnight(13 * hour, &east), Some(14 * hour));
        assert_eq!(next_midnight(23 * hour, &west), Some(32 * hour));
    }

    #[test]
    fn local_midnight_preempts_the_next_hour_label_and_invalidates_once() {
        let midnight = Local
            .with_ymd_and_hms(2025, 1, 15, 0, 0, 0)
            .unwrap()
            .timestamp_millis() as u64;
        let mut app = Application::default();
        let index = app.new_session(Scope {
            project: "/project".into(),
            provider: Provider::Codex,
        });
        app.sessions[index].last_activity = Some(midnight - 150 * 60_000);
        let mut visible = Visible::default();
        visible.update(None, vec![FeedSession::Local(index)], true);
        let mut clock = Recency::Paused {
            displayed_at: midnight - 1,
        };
        let mut tx = Tx::default();
        assert!(!clock.refresh(&visible, &app, midnight - 1, &mut tx));
        assert!(matches!(clock, Recency::Showing { wake_at: Some(at), .. } if at == midnight));
        assert!(clock.refresh(&visible, &app, midnight, &mut tx));
        assert!(!clock.refresh(&visible, &app, midnight + 1, &mut tx));
        assert!(
            matches!(clock, Recency::Showing { wake_at: Some(at), .. } if at == midnight + 30 * 60_000)
        );
    }
}
