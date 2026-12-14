//! Pure selection policy; automatic candidates require explicit opt-in.
use crate::model::{Config, Mode, Quality};
use std::collections::HashMap;
use uuid::Uuid;
pub fn choose(
    c: &Config,
    q: &HashMap<Uuid, Quality>,
    current: Option<Uuid>,
    last: Option<u64>,
    now: u64,
) -> Option<Uuid> {
    if c.mode == Mode::Manual {
        return c
            .primary
            .filter(|id| c.visible_servers().any(|s| s.id == *id));
    }
    let best = || {
        c.visible_servers()
            .filter(|s| s.auto && Some(s.id) != current)
            .filter_map(|s| {
                q.get(&s.id)
                    .filter(|v| v.eligible(now, &c.settings))
                    .map(|v| (s.id, v.score()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|v| v.0)
    };
    let Some(id) = current else {
        if c.mode == Mode::Backup {
            if let Some(id) = c
                .primary
                .filter(|id| c.visible_servers().any(|s| s.id == *id && s.auto))
            {
                if q.get(&id).is_none_or(|v| v.eligible(now, &c.settings)) {
                    return Some(id);
                }
            }
        }
        return best();
    };
    if !c.visible_servers().any(|s| s.id == id && s.auto) {
        return best();
    }
    let Some(v) = q.get(&id) else {
        return Some(id);
    };
    if v.failure_streak >= c.settings.bad_checks {
        return best();
    }
    if c.mode == Mode::Backup
        || v.bad_streak < c.settings.bad_checks
        || last.is_some_and(|t| now.saturating_sub(t) < c.settings.min_switch_secs)
    {
        return Some(id);
    }
    let Some(next) = best() else {
        return Some(id);
    };
    let b = &q[&next];
    if b.score() < v.score()
        && b.ewma_ms.unwrap_or(f64::INFINITY)
            <= v.ewma_ms.unwrap_or(0.0) * (1.0 - c.settings.improvement_percent as f64 / 100.0)
    {
        Some(next)
    } else {
        Some(id)
    }
}
