#[derive(Clone, Debug, Default)]
pub struct Github {
    pub ready: bool,
    pub user: String,
    pub today: u32,
    pub year_total: u32,
    pub streak: u32,
    /// Oldest first, ending today. (count, level 0..=4)
    pub days: Vec<(chrono::NaiveDate, u32, u8)>,
}

pub fn start() {}

pub fn demo() -> Github {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let days: Vec<_> = (0..371u64)
        .rev()
        .map(|i| {
            let n = [0u32, 3, 7, 1, 12, 5, 0, 9, 2][(i as usize * 7 + i as usize / 9) % 9];
            let n = if i == 0 { 13 } else { n };
            (today - chrono::Days::new(i), n, (n as f32 / 3.0).ceil().min(4.0) as u8)
        })
        .collect();
    Github { ready: true, user: "alex".into(), today: 13, year_total: days.iter().map(|d| d.1).sum(), streak: 4, days }
}
