use crate::bus::Chan;

#[derive(Clone, Debug, Default)]
pub struct Net {
    pub kind: NetKind,
    pub name: String,
    /// Wi-Fi signal 0..1.
    pub signal: f32,
    pub wifi_available: bool,
    pub wifi_on: bool,
    pub networks: Vec<Wifi>,
    pub bluetooth: Option<bool>,
    pub bt_devices: Vec<BtDevice>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum NetKind {
    #[default]
    Offline,
    Wifi,
    Ethernet,
}
#[derive(Clone, Debug, Default)]
pub struct Wifi {
    pub ssid: String,
    pub signal: f32,
    pub secure: bool,
    pub connected: bool,
    /// A saved profile exists, so it can be joined without a password.
    pub known: bool,
}
#[derive(Clone, Debug, Default)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
}

#[derive(Clone, Debug)]
pub enum NetCmd {
    Scan,
    Wifi(bool),
    Bluetooth(bool),
    /// Join a network that has a saved profile.
    Connect(String),
    Disconnect,
}

pub static CMD: Chan<NetCmd> = Chan::new();

pub fn start() {}

pub fn demo() -> Net {
    let w = |s: &str, g, c, k| Wifi { ssid: s.into(), signal: g, secure: true, connected: c, known: k };
    Net {
        kind: NetKind::Wifi,
        name: "Studio".into(),
        signal: 0.85,
        wifi_available: true,
        wifi_on: true,
        networks: vec![w("Studio", 0.85, true, true), w("Studio Guest", 0.7, false, true), w("Cafe", 0.4, false, false)],
        bluetooth: Some(true),
        bt_devices: vec![BtDevice { name: "WH-1000XM5".into(), connected: true }],
    }
}
