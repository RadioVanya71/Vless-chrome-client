//! Pure selection policy; automatic candidates require explicit opt-in.
use crate::{
    geography::Strategy,
    model::{Config, Mode, Quality},
};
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
    let options = c.settings.auto_options;
    let automatic = c.mode == Mode::Automatic;
    let speed = automatic && options.strategy == Strategy::Speed;
    let allowed = |id| c.visible_servers().any(|s| s.id == id && s.auto);
    let best = |improve: Option<&Quality>| {
        c.visible_servers()
            .filter(|s| s.auto && Some(s.id) != current)
            .filter_map(|s| {
                let v = q.get(&s.id).filter(|v| v.eligible(now, &c.settings))?;
                let geo = v.location.as_ref();
                // Unknown candidates may be tested. The live core is checked
                // again immediately before publication to the browser gateway.
                if automatic
                    && v.located_at.is_some_and(|t| now.saturating_sub(t) < 60)
                    && !c.auto_memory.permits(options, s.id, geo)
                {
                    return None;
                }
                let ms = v.ewma_ms?;
                if let Some(old) = improve {
                    let threshold = if speed {
                        0.9
                    } else {
                        1.0 - c.settings.improvement_percent as f64 / 100.0
                    };
                    if ms >= old.ewma_ms?
                        || ms > old.ewma_ms? * threshold
                        || (!speed && v.score() >= old.score())
                    {
                        return None;
                    }
                }
                let rank = if automatic {
                    c.auto_memory.rank(options, geo)
                } else {
                    0
                };
                Some((s.id, rank, if speed { ms } else { v.score() }))
            })
            .min_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
            .map(|v| v.0)
    };
    let Some(id) = current else {
        if c.mode == Mode::Backup {
            if let Some(id) = c.primary.filter(|id| allowed(*id)) {
                if q.get(&id).is_none_or(|v| v.eligible(now, &c.settings)) {
                    return Some(id);
                }
            }
        } else if !speed {
            // An unmeasured/stale remembered profile gets one live HTTPS
            // connection attempt. A failed attempt puts it on cooldown.
            if let Some(id) = c.auto_memory.last.filter(|id| allowed(*id)) {
                if q.get(&id).is_none_or(|v| {
                    v.cooldown_until <= now
                        && (v.current_ms.is_some()
                            || v.last_check
                                .is_none_or(|t| now.saturating_sub(t) > c.settings.interval_secs))
                }) {
                    return Some(id);
                }
            }
        }
        return best(None);
    };
    if !allowed(id) {
        return best(None);
    }
    let Some(v) = q.get(&id) else {
        return Some(id);
    };
    if v.failure_streak >= c.settings.bad_checks {
        return best(None);
    }
    if !automatic
        || options.strategy == Strategy::Stable
        || (!speed && v.bad_streak < c.settings.bad_checks)
        || last.is_some_and(|t| now.saturating_sub(t) < c.settings.min_switch_secs)
    {
        return Some(id);
    }
    best(Some(v)).or(Some(id))
}

/// Give slower local candidates in the same probe batch a short chance.
/// Never delay the saved exit, the best possible match or the first connection.
pub fn wait_for_closer(
    c: &Config,
    quality: &HashMap<Uuid, Quality>,
    pending: &std::collections::HashSet<Uuid>,
    candidate: Uuid,
    elapsed: std::time::Duration,
) -> bool {
    let opts = c.settings.auto_options;
    c.mode == Mode::Automatic
        && opts.strategy != Strategy::Speed
        && c.auto_memory.anchor.is_some()
        && c.auto_memory.last != Some(candidate)
        && elapsed < std::time::Duration::from_secs(3)
        && !pending.is_empty()
        && c.auto_memory.rank(
            opts,
            quality.get(&candidate).and_then(|v| v.location.as_ref()),
        ) > 0
        && c.visible_servers()
            .any(|s| s.auto && s.id != candidate && pending.contains(&s.id))
}
