#[derive(Clone, Debug, Default)]
pub struct Weather {
    pub ready: bool,
    pub place: String,
    /// Celsius; format with `State::temp`.
    pub temp_c: f32,
    pub feels_c: f32,
    /// WMO weather code.
    pub code: u8,
    pub is_day: bool,
    pub humidity: f32,
    pub wind_kmh: f32,
    pub hourly: Vec<Hour>,
    pub daily: Vec<Day>,
}
#[derive(Clone, Debug, Default)]
pub struct Hour {
    /// Local hour 0..23.
    pub hour: u8,
    pub temp_c: f32,
    pub code: u8,
    pub is_day: bool,
    /// 0..1
    pub rain: f32,
}
#[derive(Clone, Debug, Default)]
pub struct Day {
    pub date: chrono::NaiveDate,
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
        2 => "⛅",
        3 => "☁️",
        45 | 48 => "🌫️",
        51..=57 => "🌦️",
        61..=67 | 80..=82 => "🌧️",
        71..=77 | 85 | 86 => "🌨️",
        95..=99 => "⛈️",
        _ => "☁️",
    }
}

pub fn start() {}

pub fn demo() -> Weather {
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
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
                temp_c: 5.0 + 3.0 * (i as f32 * 0.26).cos(),
                code: [3, 3, 2, 1, 61, 3][i / 4],
                is_day: i < 5 || i > 18,
                rain: if i / 4 == 4 { 0.6 } else { 0.05 },
            })
            .collect(),
        daily: (0..7)
            .map(|i| Day {
                date: d0 + chrono::Days::new(i),
                min_c: -1.0 + i as f32 * 0.4,
                max_c: 6.0 + (i as f32).sin() * 2.0,
                code: [3, 61, 2, 0, 71, 3, 1][i as usize],
                rain: [0.1, 0.8, 0.1, 0.0, 0.5, 0.2, 0.0][i as usize],
            })
            .collect(),
    }
}
