use std::collections::VecDeque;

#[derive(Clone, Debug, Default)]
pub struct Sys {
    /// 0..1
    pub cpu: f32,
    /// Oldest first, up to 60 samples.
    pub cpu_hist: VecDeque<f32>,
    pub ram: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub gpu: Option<f32>,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub net_down: f64,
    pub net_up: f64,
    pub net_hist: VecDeque<f64>,
    pub top: Vec<Proc>,
    pub uptime_s: u64,
    pub battery: Option<Battery>,
}
#[derive(Clone, Debug, Default)]
pub struct Disk {
    pub name: String,
    pub used_gb: f32,
    pub total_gb: f32,
}
#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    /// Share of the whole machine, 0..1.
    pub cpu: f32,
    pub mem_mb: f32,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub saver: bool,
    pub secs_left: Option<u32>,
}

pub fn start() {}

pub fn demo() -> Sys {
    let hist = (0..60).map(|i| 0.38 + 0.05 * ((i as f32) * 0.9).sin() * ((i as f32) * 0.23).cos());
    Sys {
        cpu: 0.39,
        cpu_hist: hist.collect(),
        ram: 0.85,
        ram_used_gb: 27.0,
        ram_total_gb: 32.0,
        gpu: Some(0.22),
        disks: vec![Disk { name: "C:".into(), used_gb: 611.0, total_gb: 953.0 }],
        net_down: 2.4e6,
        net_up: 3.1e5,
        net_hist: (0..60).map(|i| 1.5e6 + 1.2e6 * ((i as f64) * 0.4).sin()).collect(),
        top: [("Code", 0.081, 1840.0), ("Discord", 0.034, 720.0), ("Spotify", 0.021, 410.0), ("msedge", 0.018, 1290.0), ("dwm", 0.012, 160.0)]
            .iter()
            .enumerate()
            .map(|(i, p)| Proc { pid: 100 + i as u32, name: p.0.into(), cpu: p.1, mem_mb: p.2 })
            .collect(),
        uptime_s: 93_600,
        battery: Some(Battery { percent: 84, charging: false, saver: false, secs_left: Some(13_800) }),
    }
}
