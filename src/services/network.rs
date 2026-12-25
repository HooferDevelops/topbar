//! Connection, Wi-Fi networks, and the Wi-Fi and Bluetooth radios.
use crate::bus::{Chan, post};
use crate::platform::shell;
use std::collections::BTreeMap;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::*;
use windows::Foundation::{IPropertyValue, TypedEventHandler};
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::core::{GUID, HSTRING, IInspectable, Interface, PCWSTR, Result};
use windows_collections::{IIterable, IMapView};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    pub kind: NetKind,
    pub name: String,
    /// Wi-Fi signal 0..1.
    pub signal: f32,
    /// The connection reaches the internet.
    pub internet: bool,
    pub wifi_available: bool,
    pub wifi_on: bool,
    /// Kept up to date while the quick panel is open.
    pub networks: Vec<Wifi>,
    pub scanning: bool,
    /// Network being joined.
    pub joining: String,
    /// Network that would not let us in.
    pub failed: String,
    pub bluetooth: Option<bool>,
    /// Paired devices; kept up to date while the quick panel is open.
    pub bt_devices: Vec<BtDevice>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum NetKind {
    #[default]
    Offline,
    Wifi,
    Ethernet,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub ssid: String,
    pub signal: f32,
    pub secure: bool,
    pub connected: bool,
    /// A saved profile exists, so it can be joined without a password.
    pub known: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub glyph: &'static str,
}

#[derive(Clone, Debug)]
pub enum NetCmd {
    /// Looks for networks once. Send only while they are on screen.
    Scan,
    Wifi(bool),
    Bluetooth(bool),
    /// Joins a saved or open network; for others Windows asks for the password.
    Connect(String),
    Disconnect,
    /// Follow networks and Bluetooth devices (the quick panel is open).
    Watch(bool),
    /// From the callbacks below.
    Changed(Change),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Status,
    ScanDone,
    Joined(bool),
    Devices,
}

pub static CMD: Chan<NetCmd> = Chan::new();

pub fn start() {
    super::spawn("network", run);
}

pub fn demo() -> Net {
    let w = |s: &str, g, c, k| Wifi { ssid: s.into(), signal: g, secure: s != "Cafe", connected: c, known: k };
    let b = |s: &str, c, g| BtDevice { name: s.into(), connected: c, glyph: g };
    Net {
        kind: NetKind::Wifi,
        name: "Studio".into(),
        signal: 0.85,
        internet: true,
        wifi_available: true,
        wifi_on: true,
        networks: vec![
            w("Studio", 0.85, true, true),
            w("Studio Guest", 0.7, false, true),
            w("Cafe", 0.5, false, false),
            w("Harbour House 5G", 0.3, false, false),
            w("dlink-2.4", 0.1, false, false),
        ],
        bluetooth: Some(true),
        bt_devices: vec![b("WH-1000XM5", true, HEADPHONES), b("Keychron K3", false, KEYBOARD), b("MX Master 3S", false, MOUSE)],
        ..Default::default()
    }
}

const HEADPHONES: &str = "\u{E7F6}";
const KEYBOARD: &str = "\u{E765}";
const MOUSE: &str = "\u{E962}";
const PHONE: &str = "\u{E8EA}";
const GAMEPAD: &str = "\u{E7FC}";
const COMPUTER: &str = "\u{E7F8}";

// ---- service thread ----

const FLYOUT: &str = "ms-availablenetworks:";

fn run() {
    let rx = CMD.open();
    let _ = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(|_| changed(Change::Status)));
    let mut n = Service::default();
    n.find_radios();
    n.publish(true);
    let mut refresh = None::<Instant>;
    loop {
        let first = match [refresh, n.scan, n.joining.as_ref().map(|j| j.1)].into_iter().flatten().min() {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
        };
        if matches!(first, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        for c in first.into_iter().chain(rx.try_iter()) {
            let soon = |ms| Some(Instant::now() + Duration::from_millis(ms));
            match c {
                NetCmd::Changed(Change::Status) => refresh = refresh.or(soon(250)),
                NetCmd::Changed(Change::Devices) => refresh = refresh.or(soon(60)),
                NetCmd::Changed(Change::ScanDone) => {
                    n.scan = None;
                    if n.open {
                        refresh = refresh.or(soon(60));
                    }
                }
                NetCmd::Changed(Change::Joined(ok)) => {
                    if let Some((ssid, _)) = n.joining.take()
                        && !ok
                    {
                        n.failed = ssid;
                    }
                    refresh = refresh.or(soon(60));
                }
                NetCmd::Scan => {
                    n.start_scan();
                    n.publish(false);
                }
                NetCmd::Wifi(on) => {
                    n.set_radio(RadioKind::WiFi, on);
                    n.publish(true);
                }
                NetCmd::Bluetooth(on) => {
                    n.set_radio(RadioKind::Bluetooth, on);
                    n.publish(true);
                }
                NetCmd::Connect(ssid) => {
                    n.join(ssid);
                    n.publish(true);
                }
                NetCmd::Disconnect => {
                    if let Some(w) = &n.wlan
                        && let Some((id, _)) = w.interface()
                    {
                        unsafe { WlanDisconnect(w.0, &id, None) };
                    }
                    refresh = soon(400);
                }
                NetCmd::Watch(on) => {
                    n.open = on;
                    n.failed.clear();
                    if on {
                        // Finding the radios takes a moment the first time.
                        n.publish(false);
                        n.find_radios();
                        n.bt = BtWatch::start().inspect_err(|e| crate::log!("bluetooth: {e}")).ok();
                        n.publish(false);
                    } else {
                        n.bt = None;
                    }
                }
            }
        }
        let now = Instant::now();
        let due = |t: Option<Instant>| t.is_some_and(|t| t <= now);
        let (scan_over, join_over) = (due(n.scan), due(n.joining.as_ref().map(|j| j.1)));
        if scan_over {
            n.scan = None;
        }
        if join_over {
            n.failed = n.joining.take().map(|j| j.0).unwrap_or_default();
        }
        if due(refresh) || scan_over || join_over {
            refresh = None;
            n.publish(false);
        }
    }
}

fn changed(c: Change) -> Result<()> {
    CMD.send(NetCmd::Changed(c));
    Ok(())
}

struct Watched(Radio, i64);
impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.0.RemoveStateChanged(self.1);
    }
}

#[derive(Default)]
struct Service {
    wlan: Option<Wlan>,
    radios: Vec<Watched>,
    bt: Option<BtWatch>,
    open: bool,
    /// When to stop waiting for a scan.
    scan: Option<Instant>,
    /// Network being joined, and when to give up.
    joining: Option<(String, Instant)>,
    failed: String,
    shown: Net,
}

impl Service {
    fn find_radios(&mut self) {
        let all = || Radio::GetRadiosAsync()?.join();
        let Ok(list) = all().inspect_err(|e| crate::log!("radios: {e}")) else { return };
        self.radios = list
            .into_iter()
            .filter(|r| r.Kind().is_ok_and(|k| k == RadioKind::WiFi || k == RadioKind::Bluetooth))
            .filter_map(|r| {
                let t = r.StateChanged(&TypedEventHandler::new(|_, _| changed(Change::Status))).ok()?;
                Some(Watched(r, t))
            })
            .collect();
    }
    /// None without such a radio.
    fn radio(&self, kind: RadioKind) -> Option<bool> {
        let mut of_kind = self.radios.iter().filter(|r| r.0.Kind().is_ok_and(|k| k == kind)).peekable();
        of_kind.peek()?;
        Some(of_kind.any(|r| r.0.State().is_ok_and(|s| s == RadioState::On)))
    }
    fn set_radio(&mut self, kind: RadioKind, on: bool) {
        let go = |r: &Radio| -> Result<RadioAccessStatus> { r.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?.join() };
        match Radio::RequestAccessAsync().and_then(|a| a.join()) {
            Ok(RadioAccessStatus::Allowed) => {}
            r => return crate::log!("radio access: {r:?}"),
        }
        for r in self.radios.iter().filter(|r| r.0.Kind().is_ok_and(|k| k == kind)) {
            match go(&r.0) {
                Ok(RadioAccessStatus::Allowed) => {}
                r => crate::log!("radio: {r:?}"),
            }
        }
    }

    fn start_scan(&mut self) {
        let Some(w) = &self.wlan else { return };
        let Some((id, _)) = w.interface() else { return };
        if self.scan.is_none() && unsafe { WlanScan(w.0, &id, None, None, None) } == 0 {
            // Drivers finish within four seconds.
            self.scan = Some(Instant::now() + Duration::from_secs(6));
        }
    }

    fn join(&mut self, ssid: String) {
        if std::mem::take(&mut self.failed) == ssid {
            // The saved password is probably wrong; Windows asks for a new one.
            return shell::open(FLYOUT);
        }
        let Some(w) = &self.wlan else { return };
        let Some((id, _)) = w.interface() else { return };
        let seen: Vec<Seen> = w.seen(&id).into_iter().filter(|n| n.net.ssid == ssid).collect();
        let code = if let Some(n) = seen.iter().find(|n| n.net.known) {
            let p =
                WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(n.profile.as_ptr()), dot11BssType: n.bss, ..Default::default() };
            unsafe { WlanConnect(w.0, &id, &p, None) }
        } else if let Some(n) = seen.iter().find(|n| !n.net.secure) {
            let mut raw = n.raw;
            let p = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_discovery_unsecure, pDot11Ssid: &mut raw, dot11BssType: n.bss, ..Default::default() };
            unsafe { WlanConnect(w.0, &id, &p, None) }
        } else {
            return shell::open(FLYOUT);
        };
        if code == 0 {
            self.joining = Some((ssid, Instant::now() + Duration::from_secs(25)));
        } else {
            crate::log!("wlan connect: {code}");
            self.failed = ssid;
        }
    }

    fn read(&mut self) -> Net {
        if self.wlan.is_none() {
            self.wlan = Wlan::open();
        }
        let iface = self.wlan.as_ref().and_then(|w| Some((w, w.interface()?)));
        let link = iface.as_ref().and_then(|(w, (id, _))| w.link(id));
        let radio = self.radio(RadioKind::WiFi);
        let wifi_on = radio.unwrap_or(iface.as_ref().is_some_and(|(_, (_, s))| *s != wlan_interface_state_not_ready));
        let (kind, name, signal, internet) = connection(link.as_ref());
        let networks = match &iface {
            Some((w, (id, _))) if wifi_on && self.open => merge(w.seen(id).into_iter().map(|s| s.net).collect()),
            _ if wifi_on => self.shown.networks.clone(),
            _ => vec![],
        };
        Net {
            kind,
            name,
            signal,
            internet,
            wifi_available: iface.is_some() || radio.is_some(),
            wifi_on,
            networks,
            scanning: self.scan.is_some(),
            joining: self.joining.as_ref().map(|j| j.0.clone()).unwrap_or_default(),
            failed: self.failed.clone(),
            bluetooth: self.radio(RadioKind::Bluetooth),
            bt_devices: self.bt.as_ref().and_then(BtWatch::devices).unwrap_or_else(|| self.shown.bt_devices.clone()),
        }
    }
    /// `force` also puts back what the UI changed ahead of us.
    fn publish(&mut self, force: bool) {
        let mut n = self.read();
        if !self.open && (n.signal - self.shown.signal).abs() < 0.08 && n.kind == self.shown.kind {
            n.signal = self.shown.signal;
        }
        if force || n != self.shown {
            self.shown = n.clone();
            post(move |s| s.net = n);
        }
    }
}

/// (kind, name, signal, reaches the internet)
fn connection(link: Option<&(String, f32)>) -> (NetKind, String, f32, bool) {
    let level = |p: &ConnectionProfile| p.GetNetworkConnectivityLevel().unwrap_or(NetworkConnectivityLevel::None);
    let any = || NetworkInformation::GetConnectionProfiles().ok()?.into_iter().find(|p| level(p) != NetworkConnectivityLevel::None);
    let Some(p) = NetworkInformation::GetInternetConnectionProfile().ok().or_else(any) else {
        return link.map_or((NetKind::Offline, String::new(), 0.0, false), |(n, s)| (NetKind::Wifi, n.clone(), *s, false));
    };
    let name = p.ProfileName().unwrap_or_default().to_string();
    let online = level(&p) == NetworkConnectivityLevel::InternetAccess;
    // IANA: 71 Wi-Fi, 6 Ethernet. Anything else is a tunnel or a modem on top of one of them.
    let kind = p.NetworkAdapter().and_then(|a| a.IanaInterfaceType()).unwrap_or(0);
    if kind == 71 || (kind != 6 && link.is_some()) {
        let bars = || p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(5) as f32 / 5.0;
        let (n, s) = link.cloned().unwrap_or_else(|| (name, bars()));
        (NetKind::Wifi, n, s, online)
    } else {
        (NetKind::Ethernet, name, 1.0, online)
    }
}

// ---- WLAN ----

struct Wlan(HANDLE);
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

/// One entry of Windows' network list.
struct Seen {
    net: Wifi,
    /// Null-terminated profile name.
    profile: Vec<u16>,
    raw: DOT11_SSID,
    bss: DOT11_BSS_TYPE,
}

fn ssid(s: &DOT11_SSID) -> String {
    String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned()
}

unsafe extern "system" fn on_wlan(d: *mut L2_NOTIFICATION_DATA, _: *mut core::ffi::c_void) {
    let Some(d) = (unsafe { d.as_ref() }) else { return };
    let code = d.NotificationCode as i32;
    let c = if d.NotificationSource == WLAN_NOTIFICATION_SOURCE_ACM {
        match WLAN_NOTIFICATION_ACM(code) {
            c if c == wlan_notification_acm_scan_complete || c == wlan_notification_acm_scan_fail || c == wlan_notification_acm_scan_list_refresh => Change::ScanDone,
            c if c == wlan_notification_acm_connection_complete => {
                let info = d.pData as *const WLAN_CONNECTION_NOTIFICATION_DATA;
                let ok = info.is_null() || d.dwDataSize < size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>() as u32 || unsafe { (*info).wlanReasonCode } == 0;
                Change::Joined(ok)
            }
            c if c == wlan_notification_acm_connection_attempt_fail => Change::Joined(false),
            c if [wlan_notification_acm_disconnected, wlan_notification_acm_interface_arrival, wlan_notification_acm_interface_removal, wlan_notification_acm_profile_change]
                .contains(&c) =>
            {
                Change::Status
            }
            _ => return,
        }
    } else if d.NotificationSource == WLAN_NOTIFICATION_SOURCE_MSM
        && [wlan_notification_msm_signal_quality_change, wlan_notification_msm_radio_state_change].contains(&WLAN_NOTIFICATION_MSM(code))
    {
        Change::Status
    } else {
        return;
    };
    let _ = changed(c);
}

impl Wlan {
    /// None while the WLAN service is not running (no adapter).
    fn open() -> Option<Wlan> {
        let (mut version, mut h) = (0, HANDLE::default());
        if unsafe { WlanOpenHandle(WLAN_API_VERSION_2_0, None, &mut version, &mut h) } != 0 {
            return None;
        }
        let w = Wlan(h);
        unsafe { WlanRegisterNotification(h, WLAN_NOTIFICATION_SOURCES(WLAN_NOTIFICATION_SOURCE_ACM.0 | WLAN_NOTIFICATION_SOURCE_MSM.0), true, Some(on_wlan), None, None, None) };
        Some(w)
    }
    /// The connected adapter, or else the first.
    fn interface(&self) -> Option<(GUID, WLAN_INTERFACE_STATE)> {
        unsafe {
            let mut p = std::ptr::null_mut::<WLAN_INTERFACE_INFO_LIST>();
            if WlanEnumInterfaces(self.0, None, &mut p) != 0 || p.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(&raw const (*p).InterfaceInfo as *const WLAN_INTERFACE_INFO, (*p).dwNumberOfItems as usize);
            let r = all.iter().find(|i| i.isState == wlan_interface_state_connected).or(all.first()).map(|i| (i.InterfaceGuid, i.isState));
            WlanFreeMemory(p as _);
            r
        }
    }
    /// Name and signal of the current connection.
    fn link(&self, id: &GUID) -> Option<(String, f32)> {
        unsafe {
            let (mut n, mut p) = (0, std::ptr::null_mut());
            if WlanQueryInterface(self.0, id, wlan_intf_opcode_current_connection, None, &mut n, &mut p, None) != 0 || p.is_null() {
                return None;
            }
            let a = &*(p as *const WLAN_CONNECTION_ATTRIBUTES);
            let r = (a.isState == wlan_interface_state_connected && n as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>())
                .then(|| (ssid(&a.wlanAssociationAttributes.dot11Ssid), a.wlanAssociationAttributes.wlanSignalQuality.min(100) as f32 / 100.0));
            WlanFreeMemory(p);
            r
        }
    }
    fn seen(&self, id: &GUID) -> Vec<Seen> {
        unsafe {
            let mut p = std::ptr::null_mut::<WLAN_AVAILABLE_NETWORK_LIST>();
            if WlanGetAvailableNetworkList(self.0, id, 0, None, &mut p) != 0 || p.is_null() {
                return vec![];
            }
            let all = std::slice::from_raw_parts(&raw const (*p).Network as *const WLAN_AVAILABLE_NETWORK, (*p).dwNumberOfItems as usize);
            let out = all
                .iter()
                .filter(|n| n.dot11Ssid.uSSIDLength > 0)
                .map(|n| {
                    let len = n.strProfileName.iter().position(|c| *c == 0).unwrap_or(255);
                    Seen {
                        net: Wifi {
                            ssid: ssid(&n.dot11Ssid),
                            signal: n.wlanSignalQuality.min(100) as f32 / 100.0,
                            secure: n.bSecurityEnabled.as_bool(),
                            connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                            known: n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && len > 0,
                        },
                        profile: n.strProfileName[..len].iter().copied().chain([0]).collect(),
                        raw: n.dot11Ssid,
                        bss: n.dot11BssType,
                    }
                })
                .collect();
            WlanFreeMemory(p as _);
            out
        }
    }
}

/// Windows lists a network once per profile and security type; show each name once.
fn merge(all: Vec<Wifi>) -> Vec<Wifi> {
    let mut out: Vec<Wifi> = vec![];
    for n in all {
        match out.iter_mut().find(|o| o.ssid == n.ssid) {
            Some(o) => {
                o.signal = o.signal.max(n.signal);
                o.secure &= n.secure;
                o.connected |= n.connected;
                o.known |= n.known;
            }
            None => out.push(n),
        }
    }
    // Coarse steps, so rows do not trade places over a percent.
    out.sort_by_key(|n| (!n.connected, !n.known, -((n.signal * 4.0).round() as i32), n.ssid.to_lowercase()));
    out
}

// ---- Bluetooth ----

const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const MINOR: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";
const LOOKS: &str = "System.Devices.Aep.Bluetooth.Le.Appearance";

#[derive(Default)]
struct Paired {
    by_id: BTreeMap<String, BtDevice>,
    /// Watchers still going through the existing devices.
    pending: usize,
}
struct BtWatch {
    watchers: Vec<DeviceWatcher>,
    paired: Arc<Mutex<Paired>>,
}
impl Drop for BtWatch {
    fn drop(&mut self) {
        for w in &self.watchers {
            let _ = w.Stop();
        }
    }
}

type Props = IMapView<HSTRING, IInspectable>;

fn value(p: &Props, key: &str) -> Option<IPropertyValue> {
    p.Lookup(&key.into()).ok()?.cast().ok()
}
fn number(p: &Props, key: &str) -> Option<u32> {
    let v = value(p, key)?;
    v.GetUInt32().or_else(|_| v.GetUInt16().map(u32::from)).or_else(|_| v.GetUInt8().map(u32::from)).ok()
}

/// Glyph from the Bluetooth class of device, or the appearance a low-energy device reports.
fn glyph(major: Option<u32>, minor: Option<u32>, appearance: Option<u32>) -> &'static str {
    match (major, minor.unwrap_or(0), appearance.map(|a| (a >> 6, a & 63))) {
        (Some(1), ..) => COMPUTER,
        (Some(2), ..) => PHONE,
        (Some(4), ..) => HEADPHONES,
        (Some(5), m, _) if m & 0x10 != 0 => KEYBOARD,
        (Some(5), m, _) if m & 0x20 != 0 => MOUSE,
        (Some(5), 1 | 2, _) => GAMEPAD,
        (_, _, Some((1, _))) => PHONE,
        (_, _, Some((2, _))) => COMPUTER,
        (_, _, Some((15, 1))) => KEYBOARD,
        (_, _, Some((15, 2))) => MOUSE,
        (_, _, Some((15, 3 | 4))) => GAMEPAD,
        (_, _, Some((37, _))) => HEADPHONES,
        _ => crate::gfx::icons::BLUETOOTH,
    }
}

impl BtWatch {
    fn start() -> Result<BtWatch> {
        let keys: IIterable<HSTRING> = [CONNECTED, MAJOR, MINOR, LOOKS].map(HSTRING::from).to_vec().into();
        let paired = Arc::new(Mutex::new(Paired::default()));
        let mut this = BtWatch { watchers: vec![], paired: paired.clone() };
        // Asking for paired devices only does not start an inquiry.
        for q in [BluetoothDevice::GetDeviceSelectorFromPairingState(true)?, BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?] {
            let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(&q, &keys, DeviceInformationKind::AssociationEndpoint)?;
            let edit = |f: fn(&mut Paired)| {
                let p = paired.clone();
                move || {
                    f(&mut p.lock().unwrap_or_else(|e| e.into_inner()));
                    changed(Change::Devices)
                }
            };
            let p = paired.clone();
            w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, d| {
                let d = d.ok()?;
                let props = d.Properties()?;
                let dev = BtDevice {
                    name: d.Name()?.to_string(),
                    connected: value(&props, CONNECTED).and_then(|v| v.GetBoolean().ok()).unwrap_or(false),
                    glyph: glyph(number(&props, MAJOR), number(&props, MINOR), number(&props, LOOKS)),
                };
                p.lock().unwrap_or_else(|e| e.into_inner()).by_id.insert(d.Id()?.to_string(), dev);
                changed(Change::Devices)
            }))?;
            let p = paired.clone();
            w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, d| {
                let d = d.ok()?;
                let now = value(&d.Properties()?, CONNECTED).and_then(|v| v.GetBoolean().ok());
                if let (Some(on), Some(dev)) = (now, p.lock().unwrap_or_else(|e| e.into_inner()).by_id.get_mut(&d.Id()?.to_string())) {
                    dev.connected = on;
                }
                changed(Change::Devices)
            }))?;
            let p = paired.clone();
            w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, d| {
                p.lock().unwrap_or_else(|e| e.into_inner()).by_id.remove(&d.ok()?.Id()?.to_string());
                changed(Change::Devices)
            }))?;
            let done = edit(|p| p.pending = p.pending.saturating_sub(1));
            w.EnumerationCompleted(&TypedEventHandler::new(move |_, _| done()))?;
            paired.lock().unwrap_or_else(|e| e.into_inner()).pending += 1;
            w.Start()?;
            this.watchers.push(w);
        }
        Ok(this)
    }
    /// None until the first pass is through.
    fn devices(&self) -> Option<Vec<BtDevice>> {
        let p = self.paired.lock().unwrap_or_else(|e| e.into_inner());
        (p.pending == 0).then(|| one_per_name(p.by_id.values().cloned().collect()))
    }
}

/// Many headsets pair twice, as a classic and as a low-energy device.
fn one_per_name(all: Vec<BtDevice>) -> Vec<BtDevice> {
    let mut out: Vec<BtDevice> = vec![];
    for d in all.into_iter().filter(|d| !d.name.trim().is_empty()) {
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => {
                o.connected |= d.connected;
                if o.glyph == crate::gfx::icons::BLUETOOTH {
                    o.glyph = d.glyph;
                }
            }
            None => out.push(d),
        }
    }
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks_merge_by_name() {
        let w = |s: &str, signal, connected, known| Wifi { ssid: s.into(), signal, secure: true, connected, known };
        let v = merge(vec![w("b", 0.9, false, false), w("a", 0.2, false, true), w("home", 0.5, false, true), w("home", 0.6, true, false), w("c", 0.89, false, false)]);
        assert_eq!(v.iter().map(|n| n.ssid.as_str()).collect::<Vec<_>>(), ["home", "a", "b", "c"]);
        assert_eq!(v[0], w("home", 0.6, true, true));
    }

    #[test]
    fn headset_paired_twice_is_one_row() {
        let b = |s: &str, connected, glyph| BtDevice { name: s.into(), connected, glyph };
        let v = one_per_name(vec![b("Buds", false, crate::gfx::icons::BLUETOOTH), b("", true, MOUSE), b("Buds", true, HEADPHONES), b("Alpha", false, MOUSE)]);
        assert_eq!(v, vec![b("Buds", true, HEADPHONES), b("Alpha", false, MOUSE)]);
    }

    #[test]
    fn device_glyphs() {
        assert_eq!(glyph(Some(4), Some(6), None), HEADPHONES);
        assert_eq!(glyph(Some(5), Some(0x10), None), KEYBOARD);
        assert_eq!(glyph(Some(5), Some(0x20), None), MOUSE);
        assert_eq!(glyph(None, None, Some(962)), MOUSE);
        assert_eq!(glyph(None, None, Some(961)), KEYBOARD);
        assert_eq!(glyph(None, None, None), crate::gfx::icons::BLUETOOTH);
    }

    /// Reads the real adapters without scanning; prints counts only.
    #[test]
    #[ignore]
    fn live_network() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let t = Instant::now();
        let mut n = Service { open: true, ..Default::default() };
        n.find_radios();
        println!("radios {}, {:?}", n.radios.len(), t.elapsed());
        n.bt = BtWatch::start().inspect_err(|e| println!("watch: {e}")).ok();
        let t = Instant::now();
        while n.bt.as_ref().is_some_and(|b| b.devices().is_none()) && t.elapsed().as_secs() < 10 {
            std::thread::sleep(Duration::from_millis(20));
        }
        println!("paired list after {:?}", t.elapsed());
        let t = Instant::now();
        let r = n.read();
        println!(
            "{:?} named {}, internet {}, wlan {}, wifi available {} on {}, networks {}, {:?}",
            r.kind,
            !r.name.is_empty(),
            r.internet,
            n.wlan.is_some(),
            r.wifi_available,
            r.wifi_on,
            r.networks.len(),
            t.elapsed()
        );
        println!(
            "bluetooth {:?}, paired {}, connected {}, with own glyph {}",
            r.bluetooth,
            r.bt_devices.len(),
            r.bt_devices.iter().filter(|d| d.connected).count(),
            r.bt_devices.iter().filter(|d| d.glyph != crate::gfx::icons::BLUETOOTH).count()
        );
    }
}
