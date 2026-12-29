use super::{pricing::estimate, Prices};
use caelum_protocol::*;
use rusqlite::{Connection, ToSql};
use std::collections::BTreeMap;

pub(super) fn read(
    db: &Connection,
    filter: &OpenCodeStatsFilter,
    server: bool,
    prices: &Prices,
) -> rusqlite::Result<OpenCodeStats> {
    // Omit unused predicates so SQLite can seek by project or (provider, timestamp).
    let mut pred = String::from("FROM turns WHERE timestamp>=? AND timestamp<?");
    let from = filter.from.unwrap_or(0);
    let to = filter.to.unwrap_or(i64::MAX as u64);
    let mut bind: Vec<&dyn ToSql> = vec![&from, &to];
    let checkouts;
    if let Some(project) = &filter.project {
        bind.push(project);
        if filter.checkouts.is_empty() {
            pred.push_str(" AND project_path=?");
        } else {
            pred.push_str(
                " AND project_path IN (SELECT ? UNION ALL SELECT value FROM json_each(?))",
            );
            checkouts = serde_json::to_string(&filter.checkouts).expect("checkout paths");
            bind.push(&checkouts);
        }
    }
    let provider = filter.provider.map(StatsProvider::name);
    if provider.is_some() {
        pred.push_str(" AND provider=?");
        bind.push(&provider);
    }
    let bind = bind.as_slice();

    // Duration always comes from local turns, even when the server owns
    // OpenCode's range, sessions and token totals.
    let bounds = if server {
        "FILTER (WHERE provider!='OpenCode')"
    } else {
        ""
    };
    let (first, last, duration_ms) = db
        .prepare_cached(&format!(
            "SELECT min(timestamp) {bounds}, max(timestamp) {bounds},
                    coalesce(sum(duration_ms),0) {pred}"
        ))?
        .query_row(bind, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut stats = OpenCodeStats {
        duration_ms,
        range: StatsRange {
            from: filter.from.or(first).unwrap_or_default() as f64,
            to: filter.to.or(last).unwrap_or_default() as f64,
        },
        ..Default::default()
    };
    if server {
        pred.push_str(" AND provider!='OpenCode'");
    }
    // Session IDs are scoped to both a checkout and a provider. A session can
    // span multiple models and days, so count it before either grouping.
    let mut sessions = db.prepare_cached(&format!(
        "SELECT provider, count(*) FROM (
             SELECT DISTINCT provider,project_path,session_id {pred}
         ) GROUP BY provider"
    ))?;
    let mut rows = sessions.query(bind)?;
    while let Some(row) = rows.next()? {
        let name = row.get_ref(0)?.as_str()?;
        let Some(provider) = StatsProvider::ALL.into_iter().find(|p| p.name() == name) else {
            continue;
        };
        let sessions = row.get(1)?;
        stats.sessions += sessions;
        stats.providers.push(StatsProviderUsage {
            provider,
            sessions,
            tokens: 0.,
            cost: 0.,
            unpriced: false,
        });
    }
    // Base rates are linear. Keep NULL amounts in a separate group so we
    // can price their tokens once, without touching reported amounts (even
    // zero), prior estimates or partially priced multi-step turns.
    let mut groups = db.prepare_cached(&format!(
        "SELECT provider, model, sum(steps), sum(input_tokens), sum(output_tokens),
                sum(reasoning_tokens), sum(cached_tokens), sum(cache_write_tokens),
                sum(estimated_cost_usd), sum(unpriced_steps > 0), sum(estimated_tokens),
                count(*), sum(unpriced_steps), date(timestamp/1000,'unixepoch') AS day
         {pred} GROUP BY provider,model,day,estimated_cost_usd IS NULL
                ORDER BY provider,model,day,estimated_cost_usd IS NULL"
    ))?;
    let mut rows = groups.query(bind)?;
    let mut days = BTreeMap::<String, StatsActivity>::new();
    while let Some(r) = rows.next()? {
        // All days of one model are adjacent; resolve its rates only once.
        let provider = r.get_ref(0)?.as_str()?;
        let id = r.get_ref(1)?.as_str()?;
        if stats
            .models
            .last()
            .is_none_or(|m| m.model.provider_id != provider || m.model.id != id)
        {
            let model = StatsModelRef {
                provider_id: provider.into(),
                id: id.into(),
                variant: None,
            };
            stats.models.push(StatsModelUsage {
                rates: prices.resolve(&model),
                model,
                steps: 0,
                tokens: StatsTokens::default(),
                cost: 0.,
                unpriced: 0,
            });
        }
        let m = stats.models.last_mut().unwrap();
        let steps: u64 = r.get(2)?;
        let tokens = StatsTokens {
            input: r.get(3)?,
            output: r.get(4)?,
            reasoning: r.get(5)?,
            cache: StatsCacheTokens {
                read: r.get(6)?,
                write: r.get(7)?,
            },
        };
        let turns: u64 = r.get(11)?;
        let (cost, unpriced_turns, unpriced_steps): (f64, u64, u64) = match r.get(8)? {
            Some(usd) => (usd, r.get(9)?, r.get(12)?),
            None => match m.rates {
                Some(rates) => (estimate(tokens.by_type(), rates), 0, 0),
                None => (0., turns, steps),
            },
        };
        stats.prompts += turns;
        stats.steps += steps;
        stats.cost += cost;
        stats.unpriced += unpriced_turns;
        stats.estimated_turns += r.get::<_, u64>(10)?;
        add_tokens(&mut stats.tokens, &tokens);
        m.steps += steps;
        m.cost += cost;
        m.unpriced += unpriced_steps;
        add_tokens(&mut m.tokens, &tokens);
        let total = tokens.total();
        let day = days.entry(r.get(13)?).or_default();
        day.steps += steps;
        day.tokens += total;
        day.cost += cost;
        day.unpriced |= unpriced_turns > 0;
        if let Some(p) = stats
            .providers
            .iter_mut()
            .find(|p| p.provider.name() == provider)
        {
            p.tokens += total;
            p.cost += cost;
            p.unpriced |= unpriced_turns > 0;
        }
    }
    stats.models.sort_by_key(|m| std::cmp::Reverse(m.steps));
    stats.activity = days
        .into_iter()
        .map(|(date, day)| StatsActivity { date, ..day })
        .collect();
    activity(&mut stats);
    Ok(stats)
}

fn add_tokens(a: &mut StatsTokens, b: &StatsTokens) {
    a.input += b.input;
    a.output += b.output;
    a.reasoning += b.reasoning;
    a.cache.read += b.cache.read;
    a.cache.write += b.cache.write;
}

/// OpenCode reports zero for subscription models with an empty price list.
/// Resolve those before merging, while its daily weights are still isolated
/// from the measured costs of other providers.
pub(super) fn price_history(stats: &mut OpenCodeStats, prices: &Prices) {
    let mut reported = 0.;
    let mut estimates = Vec::new();
    for model in &mut stats.models {
        model.rates = prices.resolve(&model.model);
        reported += model.cost;
        if model.cost == 0. && model.tokens.total() > 0. {
            if let Some(rates) = model.rates {
                let usd = estimate(model.tokens.by_type(), rates);
                estimates.push((model, usd));
            } else {
                model.unpriced = model.steps.max(1);
            }
        }
    }
    // A total without per-model amounts is already accounted for. Distribute
    // its balance by rate weights rather than adding the same usage twice.
    let estimated: f64 = estimates.iter().map(|(_, usd)| usd).sum();
    let balance = stats.cost - reported;
    let scale = if estimated > 0. && balance > stats.cost * 1e-9 {
        balance / estimated
    } else {
        1.
    };
    for (model, usd) in estimates {
        model.cost = usd * scale;
        model.unpriced = 0;
    }
    stats.cost = stats.cost.max(reported + estimated * scale);
    if stats.activity.iter().any(|d| d.cost > 0.) {
        return;
    }
    if stats.cost == 0. && stats.tokens.total() > 0. && stats.models.iter().all(|m| m.unpriced > 0)
    {
        stats.unpriced = stats.prompts;
    }
    // v2 activity can be steps-only. Use a single unit across all days and
    // never overwrite a genuine zero alongside measured costs.
    let by_tokens = stats.activity.iter().all(|d| d.steps == 0 || d.tokens > 0.);
    let weight = |d: &StatsActivity| if by_tokens { d.tokens } else { d.steps as f64 };
    let total: f64 = stats.activity.iter().map(weight).sum();
    let unpriced = stats.has_unpriced_usage();
    for day in &mut stats.activity {
        day.unpriced |= unpriced && (day.steps > 0 || day.tokens > 0.);
        if total > 0. && stats.cost > 0. {
            day.cost = stats.cost * weight(day) / total;
            day.estimated_cost = true;
        }
    }
}

pub(super) fn merge(local: &mut OpenCodeStats, mut server: OpenCodeStats) {
    // The server owns OpenCode history; its model provider IDs are upstream
    // brands, not separate Caelum sessions.
    if server.sessions > 0 || server.steps > 0 || server.tokens.total() > 0. || server.cost > 0. {
        server.providers = vec![StatsProviderUsage {
            provider: StatsProvider::OpenCode,
            sessions: server.sessions,
            tokens: server.tokens.total(),
            cost: server.cost,
            unpriced: server.has_unpriced_usage(),
        }];
    }
    if local.prompts == 0 {
        let (duration, dropped) = (local.duration_ms, local.dropped);
        *local = server;
        local.duration_ms = duration;
        local.dropped = dropped;
        return;
    } else if server.steps > 0 {
        local.range.from = local.range.from.min(server.range.from);
        local.range.to = local.range.to.max(server.range.to);
    }
    local.prompts += server.prompts;
    local.steps += server.steps;
    local.sessions += server.sessions;
    local.subagents += server.subagents;
    local.estimated_turns += server.estimated_turns;
    local.unpriced += server.unpriced;
    local.cost += server.cost;
    add_tokens(&mut local.tokens, &server.tokens);
    local.providers.extend(server.providers);
    local.models.extend(server.models);
    local.models.sort_by_key(|m| std::cmp::Reverse(m.steps));
    local.activity.extend(server.activity);
    local.activity.sort_by(|a, b| a.date.cmp(&b.date));
    local.activity.dedup_by(|d, day| {
        if d.date != day.date {
            return false;
        }
        day.steps += d.steps;
        day.tokens += d.tokens;
        day.cost += d.cost;
        day.estimated_cost |= d.estimated_cost;
        day.unpriced |= d.unpriced;
        true
    });
    activity(local);
}

fn activity(stats: &mut OpenCodeStats) {
    let mut last = None;
    stats.streak = 0;
    stats.active_days = 0;
    for d in stats.activity.iter().filter(|d| d.steps > 0) {
        stats.active_days += 1;
        let date = time::Date::parse(
            &d.date,
            &time::format_description::well_known::Iso8601::DATE,
        )
        .ok();
        stats.streak = if last.is_some() && date.and_then(|d| d.previous_day()) == last {
            stats.streak + 1
        } else {
            1
        };
        last = date;
    }
}
