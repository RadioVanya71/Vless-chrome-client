//! Only a measurement through the candidate core may establish an exit location.
//! Server names, flags and subscription-provided country labels are never trusted.
use crate::model::{Config, Mode, Settings};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Strategy {
    #[default]
    Stable,
    Balanced,
    Speed,
}
impl Strategy {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Стабильный IP",
            Self::Balanced => "Баланс",
            Self::Speed => "Максимальная скорость",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AutoOptions {
    pub strategy: Strategy,
    pub lock_country: bool,
    pub allow_distant: bool,
}

impl AutoOptions {
    pub fn needs_location(self) -> bool {
        self.lock_country || self.strategy != Strategy::Speed
    }
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoMemory {
    pub last: Option<Uuid>,
    pub anchor: Option<Location>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub country: String,
    /// Approximate longitude and latitude in thousandths of a degree. Session only.
    #[serde(skip)]
    pub coordinates: Option<[i32; 2]>,
    pub city: Option<String>,
    pub asn: Option<u32>,
}

#[derive(Deserialize)]
struct Report {
    ip: std::net::IpAddr,
    country_code: String,
    #[serde(default)]
    longitude: serde_json::Value,
    #[serde(default)]
    latitude: serde_json::Value,
    #[serde(default)]
    city: serde_json::Value,
    #[serde(default)]
    asn: serde_json::Value,
}

pub(crate) fn parse(bytes: &[u8]) -> Option<Location> {
    let data: Report = serde_json::from_slice(bytes).ok()?;
    let code = data.country_code.to_ascii_uppercase();
    if data.ip.is_unspecified()
        || data.ip.is_loopback()
        || code.len() != 2
        || !BORDERS
            .lines()
            .any(|line| line.split_ascii_whitespace().next() == Some(&code))
    {
        return None;
    }
    let city = data
        .city
        .as_str()
        .map(|c| c.trim().to_lowercase())
        .filter(|c| !c.is_empty() && c.len() <= 128 && !c.chars().any(char::is_control));
    // Malformed optional fields must not break country locking.
    let coordinates = data
        .longitude
        .as_f64()
        .zip(data.latitude.as_f64())
        .filter(|(x, y)| {
            city.is_some() && x.abs() <= 180. && y.abs() <= 90. && (*x != 0. || *y != 0.)
        })
        .map(|(x, y)| [(x * 1000.).round() as i32, (y * 1000.).round() as i32]);
    Some(Location {
        coordinates,
        country: code,
        city,
        asn: data
            .asn
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n != 0),
    })
}

// Country codes and land borders adapted from GeoDataSource, CC BY-SA 4.0.
// https://github.com/geodatasource/country-borders (CSV blob 88d256e246c828a0e071252574d54c7b929003ea)
// The following table has the same license. https://creativecommons.org/licenses/by-sa/4.0/
const BORDERS: &str = "
AD ES FR
AE OM SA
AF CN IR PK TJ TM UZ
AG
AI
AL GR ME MK RS
AM AZ GE IR TR
AO CD CG NA ZM
AQ
AR BO BR CL PY UY
AS
AT CH CZ DE HU IT LI SI SK
AU
AW
AX
AZ AM GE IR RU TR
BA HR ME RS
BB
BD IN MM
BE DE FR LU NL
BF BJ CI GH ML NE TG
BG GR MK RO RS TR
BH
BI CD RW TZ
BJ BF NE NG TG
BL
BM
BN MY
BO AR BR CL PE PY
BQ
BR AR BO CO GF GY PE PY SR UY VE
BS
BT CN IN
BV
BW NA ZA ZM ZW
BY LT LV PL RU UA
BZ GT MX
CA US
CC
CD AO BI CF CG RW SS TZ UG ZM
CF CD CG CM SD SS TD
CG AO CD CF CM GA
CH AT DE FR IT LI
CI BF GH GN LR ML
CK
CL AR BO PE
CM CF CG GA GQ NG TD
CN AF BT HK IN KG KP KZ LA MM MN MO NP PK RU TJ VN
CO BR EC PA PE VE
CR NI PA
CU
CV
CW
CX
CY
CZ AT DE PL SK
DE AT BE CH CZ DK FR LU NL PL
DJ ER ET SO
DK DE
DM
DO HT
DZ EH LY MA ML MR NE TN
EC CO PE
EE LV RU
EG IL LY PS SD
EH DZ MA MR
ER DJ ET SD
ES AD FR GI MA PT
ET DJ ER KE SD SO SS
FI NO RU SE
FJ
FK
FM
FO
FR AD BE CH DE ES IT LU MC
GA CG CM GQ
GB IE
GD
GE AM AZ RU TR
GF BR SR
GG
GH BF CI TG
GI ES
GL
GM SN
GN CI GW LR ML SL SN
GP
GQ CM GA
GR AL BG MK TR
GS
GT BZ HN MX SV
GU
GW GN SN
GY BR SR VE
HK CN
HM
HN GT NI SV
HR BA HU ME RS SI
HT DO
HU AT HR RO RS SI SK UA
ID MY PG TL
IE GB
IL EG JO LB PS SY
IM
IN BD BT CN MM NP PK
IO
IQ IR JO KW SA SY TR
IR AF AM AZ IQ PK TM TR
IS
IT AT CH FR SI SM VA
JE
JM
JO IL IQ PS SA SY
JP
KE ET SO SS TZ UG
KG CN KZ TJ UZ
KH LA TH VN
KI
KM
KN
KP CN KR RU
KR KP
KW IQ SA
KY
KZ CN KG RU TM UZ
LA CN KH MM TH VN
LB IL SY
LC
LI AT CH
LK
LR CI GN SL
LS ZA
LT BY LV PL RU
LU BE DE FR
LV BY EE LT RU
LY DZ EG NE SD TD TN
MA DZ EH ES
MC FR
MD RO UA
ME AL BA HR RS
MF SX
MG
MH
MK AL BG GR RS
ML BF CI DZ GN MR NE SN
MM BD CN IN LA TH
MN CN RU
MO CN
MP
MQ
MR DZ EH ML SN
MS
MT
MU
MV
MW MZ TZ ZM
MX BZ GT US
MY BN ID TH
MZ MW SZ TZ ZA ZM ZW
NA AO BW ZA ZM
NC
NE BF BJ DZ LY ML NG TD
NF
NG BJ CM NE TD
NI CR HN
NL BE DE
NO FI RU SE
NP CN IN
NR
NU
NZ
OM AE SA YE
PA CO CR
PE BO BR CL CO EC
PF
PG ID
PH
PK AF CN IN IR
PL BY CZ DE LT RU SK UA
PM
PN
PR
PS EG IL JO
PT ES
PW
PY AR BO BR
QA SA
RE
RO BG HU MD RS UA
RS AL BA BG HR HU ME MK RO
RU AZ BY CN EE FI GE KP KZ LT LV MN NO PL UA
RW BI CD TZ UG
SA AE IQ JO KW OM QA YE
SB
SC
SD CF EG ER ET LY SS TD
SE FI NO
SG
SH
SI AT HR HU IT
SJ
SK AT CZ HU PL UA
SL GN LR
SM IT
SN GM GN GW ML MR
SO DJ ET KE
SR BR GF GY
SS CD CF ET KE SD UG
ST
SV GT HN
SX MF
SY IL IQ JO LB TR
SZ MZ ZA
TC
TD CF CM LY NE NG SD
TF
TG BF BJ GH
TH KH LA MM MY
TJ AF CN KG UZ
TK
TL ID
TM AF IR KZ UZ
TN DZ LY
TO
TR AM AZ BG GE GR IQ IR SY
TT
TV
TW
TZ BI CD KE MW MZ RW UG ZM
UA BY HU MD PL RO RU SK
UG CD KE RW SS TZ
UM
US CA MX
UY AR BR
UZ AF KG KZ TJ TM
VA IT
VC
VE BR CO GY
VG
VI
VN CN KH LA
VU
WF
WS
YE OM SA
YT
ZA BW LS MZ NA SZ ZW
ZM AO BW CD MW MZ NA TZ ZW
ZW BW MZ ZA ZM
";

fn adjacent(a: &str, b: &str) -> bool {
    BORDERS.lines().any(|line| {
        let mut codes = line.split_ascii_whitespace();
        codes.next() == Some(a) && codes.any(|code| code == b)
    })
}

impl AutoMemory {
    // Smaller is better. Unknown cities / ASNs never count as a match.
    pub fn rank(&self, options: AutoOptions, exit: Option<&Location>) -> u8 {
        if options.strategy == Strategy::Speed && !options.lock_country {
            return 0;
        }
        let Some(base) = &self.anchor else {
            return 0;
        };
        let Some(loc) = exit else {
            return 5;
        };
        if loc.country == base.country {
            if options.strategy == Strategy::Speed {
                return 0;
            }
            if loc.city.is_some() && loc.city == base.city {
                return u8::from(loc.asn.is_none() || loc.asn != base.asn);
            }
            return 2;
        }
        if adjacent(&base.country, &loc.country) {
            3
        } else {
            4
        }
    }

    pub fn permits(&self, options: AutoOptions, id: Uuid, exit: Option<&Location>) -> bool {
        if options.lock_country {
            return exit.is_some_and(|loc| {
                self.anchor
                    .as_ref()
                    .is_none_or(|a| a.country == loc.country)
            });
        }
        if options.strategy == Strategy::Speed || options.allow_distant {
            return true;
        }
        if self.anchor.is_none() {
            // The very first connection can work during an API outage. Never
            // jump from an unlocated exit to a different profile implicitly.
            return self.last.is_none_or(|last| last == id);
        }
        self.rank(options, exit) <= 3
    }

    pub fn remember(&mut self, options: AutoOptions, id: Uuid, exit: Option<Location>) {
        self.last = Some(id);
        // Keep the original country across failovers. A succession of neighbours
        // must not gradually move the session to a distant country.
        if self.anchor.is_none() || (!options.lock_country && options.strategy == Strategy::Speed) {
            self.anchor = exit;
        }
    }
}

pub(crate) fn enabled(cfg: &Config) -> bool {
    cfg.mode == Mode::Automatic && cfg.settings.auto_options.needs_location()
}

pub(crate) async fn lookup(ep: &crate::proxy::Endpoint, s: &Settings) -> Option<Location> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("VLESS-Chrome-Client/", env!("CARGO_PKG_VERSION")));
    let url = "https://api.ip.sb/geoip".to_string();
    #[cfg(test)]
    let (client, url) = if let Some(ca) = &s.test_ca {
        (
            client.add_root_certificate(ca.clone()),
            url::Url::parse(&s.probe_url)
                .ok()?
                .join("/vpn-location")
                .ok()?
                .to_string(),
        )
    } else {
        (client, url)
    };
    let client = crate::health::proxy_client(ep, s.timeout_secs.min(4), client).ok()?;
    let mut response = client.get(url).send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > 8192 {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    parse(&body)
}

#[test]
fn require_valid_country_and_ip_and_treat_absent_city_as_unknown() {
    let loc = parse(br#"{"ip":"2001:db8::1","country_code":"de","asn":12345,"city":" Berlin "}"#)
        .unwrap();
    assert_eq!(loc.country, "DE");
    assert_eq!(loc.city.as_deref(), Some("berlin"));
    assert_eq!(loc.asn, Some(12345));
    for raw in [
        r#"{"country_code":"DE"}"#,
        r#"{"ip":"127.0.0.1","country_code":"DE"}"#,
        r#"{"ip":"1.1.1.1","country_code":"ZZ"}"#,
        r#"{"ip":"invalid","country_code":"DE"}"#,
    ] {
        assert!(parse(raw.as_bytes()).is_none());
    }
    let invalid = br#"{"ip":"203.0.113.1","country_code":"DE","asn":"N/A","city":false}"#;
    let unknown = parse(br#"{"ip":"203.0.113.1","country_code":"DE"}"#).unwrap();
    assert_eq!(parse(invalid), Some(unknown.clone()));
    let memory = AutoMemory {
        last: None,
        anchor: Some(unknown.clone()),
    };
    assert_eq!(memory.rank(AutoOptions::default(), Some(&unknown)), 2);
}
