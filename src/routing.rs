use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use url::Host;

pub const MAX_RULES: usize = 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    #[default]
    Vpn,
    Direct,
    Block,
}

impl Action {
    pub const ALL: [Self; 3] = [Self::Vpn, Self::Direct, Self::Block];
    pub fn label(self) -> &'static str {
        match self {
            Self::Vpn => "VPN",
            Self::Direct => "DIRECT",
            Self::Block => "BLOCK",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Match {
    Exact,
    #[default]
    Domain,
    Wildcard,
}

impl Match {
    pub const ALL: [Self; 3] = [Self::Exact, Self::Domain, Self::Wildcard];
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "Точное совпадение",
            Self::Domain => "Домен и поддомены",
            Self::Wildcard => "Только поддомены (*)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub domain: String,
    pub matching: Match,
    pub action: Action,
    pub enabled: bool,
}

impl Rule {
    pub fn new(domain: &str, matching: Match, action: Action) -> Result<Self> {
        let domain = domain.trim();
        let (domain, matching) = domain
            .strip_prefix("*.")
            .map_or((domain, matching), |v| (v, Match::Wildcard));
        let domain = normalize_domain(domain)?;
        ensure!(
            matching == Match::Exact || domain.parse::<IpAddr>().is_err(),
            "Для IP нужен точный матч"
        );
        Ok(Self {
            domain,
            matching,
            action,
            enabled: true,
        })
    }

    fn matches(&self, host: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if self.domain == host {
            return self.matching != Match::Wildcard;
        }
        self.matching != Match::Exact
            && host
                .strip_suffix(self.domain.as_str())
                .is_some_and(|label| label.ends_with('.'))
    }
}

pub fn normalize_domain(value: &str) -> Result<String> {
    let value = value.strip_suffix('.').unwrap_or(value);
    if let Ok(ip) = value.trim_matches(['[', ']']).parse::<IpAddr>() {
        return Ok(ip.to_string());
    }
    ensure!(
        !value.is_empty()
            && value.len() <= 253
            && !value.contains(['/', ':', '@', '%', '*', '[', ']'])
            && !value.chars().any(|c| c.is_whitespace() || c.is_control()),
        "Укажите домен без URL и порта"
    );
    let host = Host::parse(value).map_err(|_| anyhow::anyhow!("Неверный домен"))?;
    let host = host.to_string();
    ensure!(
        host.len() <= 253
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            }),
        "Неверный домен"
    );
    Ok(host)
}

pub fn decide(rules: &[Rule], host: &str, default: Action) -> Action {
    rules
        .iter()
        // DIRECT belongs to exclusions, VPN to selected sites. BLOCK is shared.
        .find(|r| r.action != default && r.matches(host))
        .map_or(default, |r| r.action)
}

pub fn normalize_rules(rules: &mut [Rule]) -> Result<()> {
    ensure!(
        rules.len() <= MAX_RULES,
        "Допустимо не более {MAX_RULES} правил"
    );
    for rule in rules {
        let enabled = rule.enabled;
        *rule = Rule::new(&rule.domain, rule.matching, rule.action)?;
        rule.enabled = enabled;
    }
    Ok(())
}

pub fn import(text: &str) -> Result<Vec<Rule>> {
    ensure!(text.len() <= 256 * 1024, "Список правил слишком большой");
    let text = text.trim().trim_start_matches('\u{feff}');
    let mut rules = if text.starts_with('[') {
        serde_json::from_str(text).map_err(|_| anyhow::anyhow!("Неверный JSON правил"))?
    } else {
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| Rule::new(line, Match::Domain, Action::Vpn))
            .collect::<Result<Vec<_>>>()?
    };
    normalize_rules(&mut rules)?;
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_lists_are_independent_in_both_orders() {
        let mut rules = [
            Rule::new("example.org", Match::Domain, Action::Direct).unwrap(),
            Rule::new("example.org", Match::Domain, Action::Vpn).unwrap(),
        ];
        for _ in 0..2 {
            let host = "www.example.org";
            assert_eq!(decide(&rules, host, Action::Direct), Action::Vpn);
            assert_eq!(decide(&rules, host, Action::Vpn), Action::Direct);
            rules.reverse();
        }
    }

    #[test]
    fn first_match_respects_subdomains_exceptions_and_enabled_flag() {
        let mut rules = vec![
            Rule::new("office.example", Match::Exact, Action::Block).unwrap(),
            Rule::new("*.example", Match::Exact, Action::Vpn).unwrap(),
        ];
        assert_eq!(
            decide(&rules, "office.example", Action::Direct),
            Action::Block
        );
        assert_eq!(decide(&rules, "example", Action::Direct), Action::Direct);
        assert_eq!(
            decide(&rules, "evilexample", Action::Direct),
            Action::Direct
        );
        rules[0].enabled = false;
        assert_eq!(
            decide(&rules, "office.example", Action::Direct),
            Action::Vpn
        );
        assert_eq!(normalize_domain("Е.РФ.").unwrap(), "xn--e1a.xn--p1ai");
        assert_eq!(
            import(&serde_json::to_string(&rules).unwrap()).unwrap(),
            rules
        );
        assert!(Rule::new("https://example/path", Match::Exact, Action::Vpn).is_err());
    }
}
