//! Forecast from Open-Meteo. Needs no key; it receives a position rounded to about a kilometre
//! (or the configured city name) and nothing else.
use crate::bus::{self, Chan};
use crate::config::{self, WeatherCfg};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::Deserialize;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, SystemTime};
use windows::Devices::Enumeration::{DeviceAccessInformation, DeviceAccessStatus, DeviceClass};
use windows::Devices::Geolocation::Geolocator;
use windows::Foundation::TimeSpan;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub ready: bool,
    pub place: String,
    /// Celsius; format with `State::temp`.
    pub temp_c: f32,
    pub feels_c: f32,
    /// WMO weather code.
    pub code: u8,
    pub is_day: bool,
    /// 0..1
    pub humidity: f32,
    pub wind_kmh: f32,
    /// The next 24 hours, starting with the current one.
    pub hourly: Vec<Hour>,
    /// Seven days, starting today.
    pub daily: Vec<Day>,
    pub sunrise: Option<NaiveTime>,
    pub sunset: Option<NaiveTime>,
    /// Why there is no data, or why it is not being refreshed.
    pub problem: Option<Problem>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// No city is set and Windows location is off.
    NoPlace,
    /// The city is unknown.
    NotFound,
    Offline,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hour {
    /// Local hour 0..23.
    pub hour: u8,
    pub temp_c: f32,
    pub code: u8,
    pub is_day: bool,
    /// 0..1
    pub rain: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    pub min_c: f32,
    pub max_c: f32,
    pub code: u8,
    pub rain: f32,
}

/// Colour emoji for a WMO code.
pub fn emoji(code: u8, is_day: bool) -> &'static str {
    match code {
        0 | 1 if is_day => "☀️",
        0 | 1 => "🌙",
        2 if is_day => "⛅",
        2 | 3 => "☁️",
        45 | 48 => "🌫️",
        51..=57 => "🌦️",
        61..=67 | 80..=82 => "🌧️",
        71..=77 | 85 | 86 => "🌨️",
        95..=99 => "⛈️",
        _ => "☁️",
    }
}
/// One or two words for a WMO code.
pub fn label(code: u8, is_day: bool) -> &'static str {
    match code {
        0 | 1 if is_day => "Sunny",
        0 | 1 => "Clear",
        2 => "Partly cloudy",
        3 => "Cloudy",
        45 | 48 => "Fog",
        51..=57 => "Drizzle",
        61..=65 => "Rain",
        66 | 67 => "Freezing rain",
        71..=77 => "Snow",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95..=99 => "Thunderstorm",
        _ => "Cloudy",
    }
}

/// Send after changing the configured place, or to try again after a problem.
pub static CMD: Chan<()> = Chan::new();

const REFRESH: Duration = Duration::from_secs(20 * 60);
/// Older data is hidden instead of shown as current.
const STALE: Duration = Duration::from_secs(3 * 3600);

pub fn start() {
    super::spawn("weather", run);
}

#[derive(Clone, Debug)]
struct Place {
    name: String,
    lat: f64,
    lon: f64,
    /// From Windows, so it may move.
    located: Option<SystemTime>,
}

fn run() {
    let rx = CMD.open();
    let http = agent();
    let mut cfg = config::get().weather.clone();
    let mut place: Option<Place> = None;
    let mut due = SystemTime::now();
    let mut fetched: Option<SystemTime> = None;
    let mut problem = None;
    let mut fails = 0;
    loop {
        let now = SystemTime::now();
        // `due` far ahead means the clock was set back.
        if now >= due || due.duration_since(now).is_ok_and(|d| d > REFRESH) {
            let r = refresh(&http, &cfg, &mut place);
            let old = std::mem::replace(&mut problem, r.as_ref().err().copied());
            match r {
                Ok(w) => {
                    fails = 0;
                    fetched = Some(now);
                    due = now + REFRESH;
                    bus::post(move |s| s.weather = w);
                }
                Err(p) => {
                    fails += 1;
                    due = now + retry(p, fails);
                    let hide = p != Problem::Offline || fetched.is_none_or(|t| now.duration_since(t).is_ok_and(|d| d > STALE));
                    if hide {
                        fetched = None;
                    }
                    if hide || old != problem {
                        bus::post(move |s| {
                            s.weather.ready &= !hide;
                            s.weather.problem = Some(p);
                        });
                    }
                }
            }
        }
        // Polling the wall clock also notices a resume from sleep.
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(()) if problem.is_some() => {
                place = None;
                due = SystemTime::now();
            }
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let c = config::get();
        if c.weather != cfg {
            cfg = c.weather.clone();
            place = None;
            fails = 0;
            due = SystemTime::now();
        }
    }
}

fn retry(p: Problem, fails: u32) -> Duration {
    match p {
        // Only reads the permission; cheap, and picks up a change in Windows settings.
        Problem::NoPlace => Duration::from_secs(60),
        Problem::NotFound => REFRESH,
        Problem::Offline => Duration::from_secs(15 << fails.saturating_sub(1).min(4)),
    }
}

fn agent() -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .user_agent("topbar")
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build()
        .into()
}

fn fetch<T: serde::de::DeserializeOwned>(http: &ureq::Agent, url: &str, query: &[(&str, &str)]) -> Result<T, Problem> {
    let r = http.get(url).query_pairs(query.iter().copied()).call().and_then(|mut r| r.body_mut().read_json::<T>());
    r.map_err(|e| {
        // The message can hold the address, and with it the position.
        let kind = match e {
            ureq::Error::StatusCode(c) => format!("status {c}"),
            ureq::Error::Json(_) => "unexpected answer".into(),
            _ => "no connection".into(),
        };
        crate::log!("weather: {kind}");
        Problem::Offline
    })
}

fn refresh(http: &ureq::Agent, cfg: &WeatherCfg, place: &mut Option<Place>) -> Result<Weather, Problem> {
    let moved = |p: &Place| p.located.is_some_and(|t| t.elapsed().is_ok_and(|d| d > 3 * REFRESH));
    if place.as_ref().is_none_or(moved) {
        match resolve(http, cfg) {
            Ok(p) => *place = Some(p),
            // Keep the last known position while Windows cannot find a new one.
            Err(e) if place.is_none() || e == Problem::NoPlace => {
                *place = None;
                return Err(e);
            }
            Err(_) => {}
        }
    }
    let p = place.as_ref().ok_or(Problem::NoPlace)?;
    let f: Forecast = fetch(
        http,
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &format!("{:.2}", p.lat)),
            ("longitude", &format!("{:.2}", p.lon)),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m"),
            ("hourly", "temperature_2m,weather_code,is_day,precipitation_probability"),
            ("daily", "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset"),
            ("forecast_hours", "24"),
            ("forecast_days", "7"),
            ("timezone", "auto"),
        ],
    )?;
    f.weather(p.name.clone()).ok_or(Problem::Offline)
}

fn resolve(http: &ureq::Agent, cfg: &WeatherCfg) -> Result<Place, Problem> {
    let city = cfg.city.trim();
    if !city.is_empty() {
        let (name, hint) = split_city(city);
        let g: Geocoding = fetch(
            http,
            "https://geocoding-api.open-meteo.com/v1/search",
            &[("name", name), ("count", if hint.is_empty() { "1" } else { "50" }), ("language", "en"), ("format", "json")],
        )?;
        return pick(g.results, hint).map(|h| Place { name: h.name, lat: h.latitude, lon: h.longitude, located: None }).ok_or(Problem::NotFound);
    }
    if cfg.lat != 0.0 || cfg.lon != 0.0 {
        let ok = cfg.lat.abs() <= 90.0 && cfg.lon.abs() <= 180.0;
        return ok.then(|| Place { name: String::new(), lat: cfg.lat, lon: cfg.lon, located: None }).ok_or(Problem::NotFound);
    }
    if !location_allowed() {
        return Err(Problem::NoPlace);
    }
    locate().ok_or(Problem::Offline)
}

/// "Portland, Maine" → ("Portland", "Maine")
fn split_city(s: &str) -> (&str, &str) {
    s.split_once(',').map_or((s, ""), |(a, b)| (a.trim(), b.trim()))
}
/// The largest place matching every part of `hint`: region, country or country code.
fn pick(hits: Vec<Hit>, hint: &str) -> Option<Hit> {
    let fits = |h: &Hit| {
        hint.split(',').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).all(|p| {
            let code = h.country_code.to_lowercase();
            code == p
                || (code == "gb" && p == "uk")
                || [&h.admin1, &h.admin2, &h.country].iter().any(|v| v.to_lowercase().starts_with(&p))
                || (code == "us" && state(&p).is_some_and(|s| h.admin1 == s))
        })
    };
    let best = hits.iter().position(fits).unwrap_or(0);
    hits.into_iter().nth(best)
}
fn state(code: &str) -> Option<&'static str> {
    const STATES: &str = "al Alabama|ak Alaska|az Arizona|ar Arkansas|ca California|co Colorado|ct Connecticut|de Delaware|dc District of Columbia|fl Florida|ga Georgia|hi Hawaii|id Idaho|il Illinois|in Indiana|ia Iowa|ks Kansas|ky Kentucky|la Louisiana|me Maine|md Maryland|ma Massachusetts|mi Michigan|mn Minnesota|ms Mississippi|mo Missouri|mt Montana|ne Nebraska|nv Nevada|nh New Hampshire|nj New Jersey|nm New Mexico|ny New York|nc North Carolina|nd North Dakota|oh Ohio|ok Oklahoma|or Oregon|pa Pennsylvania|ri Rhode Island|sc South Carolina|sd South Dakota|tn Tennessee|tx Texas|ut Utah|vt Vermont|va Virginia|wa Washington|wv West Virginia|wi Wisconsin|wy Wyoming";
    STATES.split('|').filter_map(|s| s.split_once(' ')).find(|s| s.0 == code).map(|s| s.1)
}

/// Location is on for the device, the user and desktop apps. Only reads settings.
fn location_allowed() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location";
    let on = [(HKEY_LOCAL_MACHINE, KEY.to_string()), (HKEY_CURRENT_USER, KEY.to_string()), (HKEY_CURRENT_USER, format!(r"{KEY}\NonPackaged"))]
        .iter()
        .all(|(root, key)| reg(*root, key, "Value").is_some_and(|v| v == "Allow"));
    if !on {
        return false;
    }
    let status = DeviceAccessInformation::CreateFromDeviceClass(DeviceClass::Location).and_then(|i| i.CurrentStatus()).unwrap_or(DeviceAccessStatus::Unspecified);
    // From build 26100 Windows asks per desktop app, so anything but a clear yes could prompt.
    let asks = reg(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|b| b.parse::<u32>().ok()).is_none_or(|b| b >= 26100);
    status == DeviceAccessStatus::Allowed || (status == DeviceAccessStatus::Unspecified && !asks)
}
fn reg(root: windows::Win32::System::Registry::HKEY, key: &str, value: &str) -> Option<String> {
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;
    let mut b = [0u16; 64];
    let mut n = size_of_val(&b) as u32;
    unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(value), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}
fn locate() -> Option<Place> {
    let span = |secs: i64| TimeSpan { Duration: secs * 10_000_000 };
    let p = Geolocator::new().ok()?.GetGeopositionAsyncWithAgeAndTimeout(span(3600), span(20)).ok()?.join().ok()?;
    let at = p.Coordinate().ok()?.Point().ok()?.Position().ok()?;
    let name = p.CivicAddress().and_then(|a| a.City()).map(|c| c.to_string()).unwrap_or_default();
    Some(Place { name, lat: at.Latitude, lon: at.Longitude, located: Some(SystemTime::now()) })
}

// ---- answers ----

#[derive(Deserialize)]
struct Geocoding {
    #[serde(default)]
    results: Vec<Hit>,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Hit {
    name: String,
    latitude: f64,
    longitude: f64,
    country: String,
    country_code: String,
    admin1: String,
    admin2: String,
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
    hourly: Hourly,
    daily: Daily,
}
#[derive(Deserialize)]
struct Current {
    temperature_2m: f32,
    apparent_temperature: Option<f32>,
    relative_humidity_2m: Option<f32>,
    is_day: Option<u8>,
    weather_code: Option<u8>,
    wind_speed_10m: Option<f32>,
}
#[derive(Deserialize)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f32>>,
    weather_code: Vec<Option<u8>>,
    is_day: Vec<Option<u8>>,
    precipitation_probability: Vec<Option<f32>>,
}
#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<Option<u8>>,
    temperature_2m_max: Vec<Option<f32>>,
    temperature_2m_min: Vec<Option<f32>>,
    precipitation_probability_max: Vec<Option<f32>>,
    sunrise: Vec<Option<String>>,
    sunset: Vec<Option<String>>,
}

impl Forecast {
    fn weather(self, place: String) -> Option<Weather> {
        fn at<T: Clone>(v: &[Option<T>], i: usize) -> Option<T> {
            v.get(i).cloned().flatten()
        }
        let time = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok();
        let (h, d, c) = (&self.hourly, &self.daily, &self.current);
        let hourly: Vec<Hour> = (0..h.time.len())
            .filter_map(|i| {
                Some(Hour {
                    hour: time(&h.time[i])?.hour() as u8,
                    temp_c: at(&h.temperature_2m, i)?,
                    code: at(&h.weather_code, i).unwrap_or(3),
                    is_day: at(&h.is_day, i) != Some(0),
                    rain: (at(&h.precipitation_probability, i).unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
                })
            })
            .take(24)
            .collect();
        let daily: Vec<Day> = (0..d.time.len())
            .filter_map(|i| {
                Some(Day {
                    date: d.time[i].parse().ok()?,
                    min_c: at(&d.temperature_2m_min, i)?,
                    max_c: at(&d.temperature_2m_max, i)?,
                    code: at(&d.weather_code, i).unwrap_or(3),
                    rain: (at(&d.precipitation_probability_max, i).unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
                })
            })
            .take(7)
            .collect();
        let sun = |v: &[Option<String>]| at(v, 0).and_then(|s| time(&s)).map(|t| t.time());
        c.temperature_2m.is_finite().then(|| Weather {
            ready: true,
            place,
            temp_c: c.temperature_2m,
            feels_c: c.apparent_temperature.unwrap_or(c.temperature_2m),
            code: c.weather_code.unwrap_or(3),
            is_day: c.is_day != Some(0),
            humidity: (c.relative_humidity_2m.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0),
            wind_kmh: c.wind_speed_10m.unwrap_or(0.0),
            sunrise: sun(&d.sunrise),
            sunset: sun(&d.sunset),
            hourly,
            daily,
            problem: None,
        })
    }
}

pub fn demo() -> Weather {
    let d0 = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    Weather {
        ready: true,
        place: "New York".into(),
        temp_c: 5.0,
        feels_c: 2.0,
        code: 3,
        is_day: true,
        humidity: 0.64,
        wind_kmh: 14.0,
        hourly: (0..24)
            .map(|i| Hour {
                hour: ((12 + i) % 24) as u8,
                temp_c: 2.6 + 3.4 * ((i as f32 - 3.0) * 0.27).cos(),
                code: [3, 3, 2, 1, 61, 3][i / 4],
                is_day: !(5..=18).contains(&i),
                rain: [0.05, 0.05, 0.0, 0.05, 0.1, 0.05, 0.0, 0.0, 0.0, 0.0, 0.1, 0.2, 0.35, 0.5, 0.65, 0.7, 0.6, 0.45, 0.3, 0.2, 0.1, 0.05, 0.05, 0.0][i],
            })
            .collect(),
        daily: (0..7)
            .map(|i| Day {
                date: d0 + chrono::Days::new(i),
                min_c: [-1.0, 1.0, -3.0, -6.0, -4.0, 0.0, 2.0][i as usize],
                max_c: [6.0, 7.0, 4.0, 1.0, 2.0, 5.0, 9.0][i as usize],
                code: [3, 61, 2, 0, 71, 3, 1][i as usize],
                rain: [0.7, 0.8, 0.1, 0.0, 0.5, 0.2, 0.0][i as usize],
            })
            .collect(),
        sunrise: NaiveTime::from_hms_opt(7, 1, 0),
        sunset: NaiveTime::from_hms_opt(16, 29, 0),
        problem: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"latitude":52.52,"timezone":"Europe/Berlin","current":{"time":"2026-12-01T13:15","interval":900,"temperature_2m":4.6,"apparent_temperature":1.2,"relative_humidity_2m":81,"is_day":1,"weather_code":61,"wind_speed_10m":12.3},
        "hourly":{"time":["2026-12-01T13:00","2026-12-01T14:00","2026-12-01T15:00"],"temperature_2m":[4.6,null,3.9],"weather_code":[61,61,null],"is_day":[1,1,0],"precipitation_probability":[70,60,null]},
        "daily":{"time":["2026-12-01","2026-12-02"],"weather_code":[61,3],"temperature_2m_max":[5.1,6.0],"temperature_2m_min":[1.0,-0.5],"precipitation_probability_max":[75,null],"sunrise":["2026-12-01T07:53","2026-12-02T07:54"],"sunset":["2026-12-01T15:55","2026-12-02T15:54"]}}"#;

    #[test]
    fn parses_a_forecast_with_gaps() {
        let w = serde_json::from_str::<Forecast>(ANSWER).unwrap().weather("Berlin".into()).unwrap();
        assert!(w.ready && w.is_day && w.code == 61 && (w.humidity - 0.81).abs() < 1e-6);
        assert_eq!(w.hourly.iter().map(|h| h.hour).collect::<Vec<_>>(), [13, 15]);
        assert_eq!((w.hourly[1].is_day, w.hourly[1].rain), (false, 0.0));
        assert_eq!((w.daily.len(), w.daily[0].rain, w.daily[1].rain), (2, 0.75, 0.0));
        assert_eq!(w.sunset, NaiveTime::from_hms_opt(15, 55, 0));
    }

    #[test]
    fn picks_the_named_region() {
        let h = |admin1: &str, country: &str, code: &str| Hit {
            name: "Portland".into(),
            admin1: admin1.into(),
            country: country.into(),
            country_code: code.into(),
            ..Default::default()
        };
        let hits = || vec![h("Oregon", "United States", "US"), h("Maine", "United States", "US"), h("Victoria", "Australia", "AU")];
        let got = |s: &str| pick(hits(), split_city(s).1).unwrap().admin1;
        assert_eq!(got("Portland"), "Oregon");
        assert_eq!(got("Portland, Maine"), "Maine");
        assert_eq!(got("Portland, ME, US"), "Maine");
        assert_eq!(got("Portland, au"), "Victoria");
        assert_eq!(got("Portland, Nowhere"), "Oregon");
        assert!(pick(vec![], "").is_none());
    }

    #[test]
    fn backs_off() {
        let s = |n| retry(Problem::Offline, n).as_secs();
        assert_eq!((s(1), s(2), s(3), s(50)), (15, 30, 60, 240));
    }

    /// Asks the real service about a fixed public place. Prints counts only.
    #[test]
    #[ignore]
    fn live() {
        let http = agent();
        let cfg = |city: &str| WeatherCfg { city: city.into(), ..Default::default() };
        let mut place = None;
        let w = refresh(&http, &cfg("Berlin, Germany"), &mut place).unwrap();
        println!("hours {}, days {}, sun {}", w.hourly.len(), w.daily.len(), w.sunrise.is_some() && w.sunset.is_some());
        assert!(w.ready && w.place == "Berlin" && w.hourly.len() == 24 && w.daily.len() == 7);
        assert_eq!(resolve(&http, &cfg("Qqxzzyqq")).unwrap_err(), Problem::NotFound);
        assert_eq!(resolve(&http, &WeatherCfg { lat: 100.0, ..Default::default() }).unwrap_err(), Problem::NotFound);
        println!("location allowed: {}", location_allowed());
    }
}
