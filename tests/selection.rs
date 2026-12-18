use std::collections::HashMap;
use uuid::Uuid;
use vless_chrome_client::{
    geography::{Location, Strategy},
    model::{Config, Mode, Quality, Settings},
    selection::choose,
    subscription::parse_link,
};
fn fixture() -> (Config, HashMap<Uuid, Quality>) {
    let mut c = Config {
        mode: Mode::Automatic,
        ..Default::default()
    };
    c.settings.auto_options.strategy = Strategy::Balanced;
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

fn location(country: &str, city: &str, asn: u32) -> Location {
    Location {
        coordinates: None,
        country: country.into(),
        city: Some(city.into()),
        asn: Some(asn),
    }
}

#[test]
fn old_settings_default_to_stable_and_only_switch_on_outage() {
    let (mut c, mut q) = fixture();
    c.settings = serde_json::from_str("{}").unwrap();
    assert_eq!(c.settings.auto_options.strategy, Strategy::Stable);
    assert_eq!(choose(&c, &q, c.primary, Some(0), 100), c.primary);
    for _ in 0..2 {
        q.get_mut(&c.primary.unwrap())
            .unwrap()
            .record(None, 100, &c.settings);
        assert_eq!(choose(&c, &q, c.primary, Some(0), 100), c.primary);
    }
    q.get_mut(&c.primary.unwrap())
        .unwrap()
        .record(None, 100, &c.settings);
    assert_eq!(
        choose(&c, &q, c.primary, Some(99), 100),
        Some(c.servers[1].id)
    );
}

#[test]
fn reconnect_tries_last_visible_authorized_profile_without_waiting_for_a_batch() {
    let (mut c, mut q) = fixture();
    let id = c.servers[0].id;
    c.auto_memory.remember(
        c.settings.auto_options,
        id,
        Some(location("DE", "Berlin", 12)),
    );
    let mut c: Config = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
    q.remove(&id);
    assert_eq!(choose(&c, &q, None, None, 100), Some(id));
    q.entry(id).or_default().cooldown_until = 120;
    assert_eq!(choose(&c, &q, None, None, 100), Some(c.servers[1].id));
    c.servers[0].auto = false;
    assert_eq!(choose(&c, &q, None, None, 500), None);
}

#[test]
fn prefer_same_city_and_asn_then_city_country_and_border() {
    let (mut c, mut q) = fixture();
    let home = location("DE", "Berlin", 12);
    c.auto_memory.anchor = Some(home.clone());
    let first = c.servers[0].id;
    let second = c.servers[1].id;
    let ordered = [
        home,
        location("DE", "Berlin", 13),
        location("DE", "Hamburg", 12),
        location("NL", "Amsterdam", 11),
        location("JP", "Tokyo", 14),
    ];
    for pair in ordered.windows(2) {
        for (id, loc) in [(first, &pair[0]), (second, &pair[1])] {
            let v = q.get_mut(&id).unwrap();
            v.location = Some(loc.clone());
            v.located_at = Some(100);
        }
        assert_eq!(choose(&c, &q, None, None, 100), Some(first));
    }
    c.servers[0].auto = false;
    assert_eq!(choose(&c, &q, None, None, 100), None);
    c.settings.auto_options.allow_distant = true;
    assert_eq!(choose(&c, &q, None, None, 100), Some(second));
}

#[test]
fn country_lock_applies_even_at_maximum_speed_and_requires_live_proof() {
    let (mut c, mut q) = fixture();
    let id = c.servers[1].id;
    c.settings.auto_options.strategy = Strategy::Speed;
    let here = location("DE", "Berlin", 12);
    let neighbour = location("NL", "Amsterdam", 11);
    c.auto_memory.anchor = Some(here.clone());
    q.get_mut(&c.primary.unwrap()).unwrap().bad_streak = 0;
    assert_eq!(choose(&c, &q, c.primary, Some(0), 100), Some(id));
    c.settings.auto_options.lock_country = true;
    c.settings.auto_options.allow_distant = true;
    let opts = c.settings.auto_options;
    assert!(!c.auto_memory.permits(opts, id, None));
    assert!(!c.auto_memory.permits(opts, id, Some(&neighbour)));
    assert!(c.auto_memory.permits(opts, id, Some(&here)));
    c.auto_memory.anchor = None;
    assert!(!c.auto_memory.permits(opts, id, None));
    assert!(c.auto_memory.permits(opts, id, Some(&here)));
}

#[test]
fn adjacent_failover_does_not_move_the_home_country() {
    let (mut c, _) = fixture();
    let opts = c.settings.auto_options;
    let id = c.servers[0].id;
    c.auto_memory
        .remember(opts, id, Some(location("DE", "Berlin", 10)));
    let france = location("FR", "Paris", 22);
    assert!(c.auto_memory.permits(opts, id, Some(&france)));
    c.auto_memory.remember(opts, id, Some(france));
    assert!(!c
        .auto_memory
        .permits(opts, id, Some(&location("ES", "Madrid", 12))));
    assert!(!c.auto_memory.permits(opts, id, None));
}

#[test]
fn faster_neighbour_gives_pending_local_candidate_a_bounded_chance() {
    use std::time::Duration;
    use vless_chrome_client::selection::wait_for_closer;
    let (mut c, mut q) = fixture();
    let local = c.servers[0].id;
    let neighbour = c.servers[1].id;
    let home = location("DE", "Berlin", 12);
    c.auto_memory.anchor = Some(home.clone());
    q.remove(&local);
    q.get_mut(&neighbour).unwrap().location = Some(location("NL", "Amsterdam", 14));
    let pending = [local].into_iter().collect();
    assert_eq!(choose(&c, &q, None, None, 100), Some(neighbour));
    assert!(wait_for_closer(&c, &q, &pending, neighbour, Duration::ZERO));
    assert!(!wait_for_closer(
        &c,
        &q,
        &pending,
        neighbour,
        Duration::from_secs(3)
    ));
    let mut result = q[&neighbour].clone();
    result.location = Some(home);
    q.insert(local, result);
    assert_eq!(choose(&c, &q, None, None, 100), Some(local));
    assert!(!wait_for_closer(&c, &q, &pending, local, Duration::ZERO));
}
