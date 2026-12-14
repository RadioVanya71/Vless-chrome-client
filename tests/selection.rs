use std::collections::HashMap;
use uuid::Uuid;
use vless_chrome_client::{
    model::{Config, Mode, Quality, Settings},
    selection::choose,
    subscription::parse_link,
};
fn fixture() -> (Config, HashMap<Uuid, Quality>) {
    let mut c = Config {
        mode: Mode::Automatic,
        ..Default::default()
    };
    for i in 0..3 {
        let mut s = parse_link(&format!(
            "vless://00000000-0000-0000-0000-000000000001@s{i}.example:443?security=tls"
        ))
        .unwrap();
        s.auto = i != 2;
        c.servers.push(s);
    }
    c.primary = Some(c.servers[0].id);
    let mut q = HashMap::new();
    for (s, ms) in c.servers.iter().zip([400.0, 100.0, 40.0]) {
        let mut v = Quality::default();
        for t in 97..=100 {
            v.record(Some(ms), t, &c.settings);
        }
        q.insert(s.id, v);
    }
    (c, q)
}
#[test]
fn auto_never_uses_unmarked() {
    let (c, q) = fixture();
    assert_eq!(choose(&c, &q, None, None, 100), Some(c.servers[1].id));
}
#[test]
fn repeated_high_ping_switches() {
    let (c, q) = fixture();
    assert_eq!(
        choose(&c, &q, c.primary, Some(0), 100),
        Some(c.servers[1].id)
    );
}
#[test]
fn single_spike_does_not_switch() {
    let (c, mut q) = fixture();
    q.get_mut(&c.primary.unwrap()).unwrap().bad_streak = 1;
    assert_eq!(choose(&c, &q, c.primary, Some(0), 100), c.primary);
}
#[test]
fn dwell_prevents_flapping() {
    let (c, q) = fixture();
    assert_eq!(choose(&c, &q, c.primary, Some(90), 100), c.primary);
}
#[test]
fn outage_bypasses_dwell() {
    let (c, mut q) = fixture();
    for t in 98..=100 {
        q.get_mut(&c.primary.unwrap())
            .unwrap()
            .record(None, t, &c.settings);
    }
    assert_eq!(
        choose(&c, &q, c.primary, Some(99), 100),
        Some(c.servers[1].id)
    );
}
#[test]
fn backup_ignores_latency() {
    let (mut c, q) = fixture();
    c.mode = Mode::Backup;
    assert_eq!(choose(&c, &q, c.primary, None, 100), c.primary);
}
#[test]
fn backup_prefers_primary() {
    let (mut c, q) = fixture();
    c.mode = Mode::Backup;
    assert_eq!(choose(&c, &q, None, None, 100), c.primary);
}
#[test]
fn manual_no_alternative() {
    let (mut c, q) = fixture();
    c.mode = Mode::Manual;
    assert_eq!(choose(&c, &q, c.primary, None, 100), c.primary);
}
#[test]
fn cooldown_excludes_best() {
    let (c, mut q) = fixture();
    q.get_mut(&c.servers[1].id).unwrap().cooldown_until = 150;
    assert_eq!(choose(&c, &q, None, None, 100), c.primary);
}
#[test]
fn recovery_after_cooldown() {
    let (c, mut q) = fixture();
    let v = q.get_mut(&c.servers[1].id).unwrap();
    v.cooldown_until = 150;
    v.record(Some(80.0), 151, &c.settings);
    assert_eq!(choose(&c, &q, None, None, 151), Some(c.servers[1].id));
}
#[test]
fn stale_results_excluded() {
    let (c, q) = fixture();
    assert_eq!(choose(&c, &q, None, None, 500), None);
}
#[test]
fn all_fail_no_direct() {
    let (c, mut q) = fixture();
    for v in q.values_mut() {
        for t in 98..=100 {
            v.record(None, t, &c.settings);
        }
    }
    assert_eq!(choose(&c, &q, c.primary, None, 100), None);
}
#[test]
fn unchecking_current_revokes_it() {
    let (mut c, q) = fixture();
    c.servers[0].auto = false;
    assert_eq!(
        choose(&c, &q, c.primary, Some(99), 100),
        Some(c.servers[1].id)
    );
}
#[test]
fn no_candidate_preserves_slow_connection() {
    let (mut c, q) = fixture();
    c.servers[1].auto = false;
    assert_eq!(choose(&c, &q, c.primary, None, 100), c.primary);
}
#[test]
fn improvement_requires_thirty_percent() {
    let (c, mut q) = fixture();
    q.get_mut(&c.servers[1].id).unwrap().ewma_ms = Some(290.0);
    assert_eq!(choose(&c, &q, c.primary, None, 100), c.primary);
}
#[test]
fn error_rate_penalizes_score() {
    let mut a = Quality::default();
    let mut b = Quality::default();
    let s = Settings::default();
    for t in 0..10 {
        a.record(Some(80.0), t, &s);
        b.record(if t % 2 == 0 { None } else { Some(80.0) }, t, &s);
    }
    assert!(b.score() > a.score());
}
#[test]
fn ewma_and_bounded_window() {
    let mut q = Quality::default();
    let s = Settings::default();
    q.record(Some(100.0), 0, &s);
    q.record(Some(500.0), 1, &s);
    assert_eq!(q.ewma_ms, Some(220.0));
    for t in 2..40 {
        q.record(Some(100.0), t, &s);
    }
    assert_eq!(q.samples.len(), 20);
}
#[test]
fn failed_switch_penalty() {
    let (c, mut q) = fixture();
    q.get_mut(&c.servers[1].id).unwrap().failed_switches = 8;
    assert_eq!(choose(&c, &q, c.primary, None, 100), c.primary);
}
#[test]
fn every_opt_in_subset_is_enforced() {
    let (mut c, q) = fixture();
    for mask in 0..8 {
        for (i, s) in c.servers.iter_mut().enumerate() {
            s.auto = mask & (1 << i) != 0;
        }
        for current in [
            None,
            Some(c.servers[0].id),
            Some(c.servers[1].id),
            Some(c.servers[2].id),
        ] {
            if let Some(id) = choose(&c, &q, current, None, 100) {
                assert!(c.servers.iter().any(|s| s.id == id && s.auto));
            }
        }
    }
}

#[test]
fn hidden_lte_is_never_chosen_even_as_an_active_or_backup_primary() {
    let (mut cfg, quality) = fixture();
    let fast = cfg.servers[1].id;
    let other = cfg.servers[0].id;
    cfg.primary = Some(fast);
    cfg.servers[1].name = "#23 LTE Универсальный".into();
    cfg.servers[1].custom_name = Some("Germany".into());
    assert_eq!(choose(&cfg, &quality, None, None, 100), Some(fast));
    cfg.settings.hide_lte = true;
    for mode in [Mode::Automatic, Mode::Backup] {
        cfg.mode = mode;
        assert_eq!(choose(&cfg, &quality, None, None, 100), Some(other));
        assert_eq!(
            choose(&cfg, &quality, Some(fast), Some(99), 100),
            Some(other)
        );
    }
    cfg.mode = Mode::Manual;
    assert_eq!(choose(&cfg, &quality, None, None, 100), None);
    cfg.servers[0].custom_name = Some("test-lTe+".into());
    cfg.mode = Mode::Automatic;
    assert_eq!(choose(&cfg, &quality, None, None, 100), None);
    cfg.settings.hide_lte = false;
    assert_eq!(choose(&cfg, &quality, None, None, 100), Some(fast));
}
