//! Core Audio (volume, devices, per-app mixer), display brightness and the Windows colour mode.
use crate::bus::{Chan, post};
use crate::gfx::{Image, icons};
use crate::state::{Osd, OsdKind, State};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToUInt32WithDefault;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::{BOOL, BSTR, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, Ref, Result, implement, interface, w};

#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub volume: f32,
    pub muted: bool,
    /// Active outputs; empty when there is nothing to play through.
    pub devices: Vec<Device>,
    /// A microphone is present.
    pub mic: bool,
    pub mic_muted: bool,
    /// Per-app mixer.
    pub apps: Vec<AppVolume>,
    /// Display brightness 0..1 where the monitor supports it.
    pub brightness: Option<f32>,
    /// Windows apps use the dark colour mode.
    pub dark: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The adapter behind it, e.g. "Realtek(R) Audio".
    pub detail: String,
    pub glyph: &'static str,
    pub default: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppVolume {
    /// 0 = Windows' own sounds.
    pub pid: u32,
    pub name: String,
    pub icon: Option<Image>,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AudioCmd {
    /// Also unmutes.
    Volume(f32),
    ToggleMute,
    ToggleMic,
    Device(String),
    /// Also unmutes.
    AppVolume(u32, f32),
    AppMute(u32),
    Brightness(f32),
    Dark(bool),
    /// Re-reads what Windows sends no events for (external monitors).
    Refresh,
    /// From the callbacks below.
    Changed(Change),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Level,
    Mic,
    Apps,
    Sessions,
    Devices,
}

pub static CMD: Chan<AudioCmd> = Chan::new();

pub fn start() {
    super::spawn("audio", run);
    super::spawn("theme", theme::watch);
}

pub fn demo() -> Audio {
    let device = |id: &str, name: &str, detail: &str, glyph, default| Device { id: id.into(), name: name.into(), detail: detail.into(), glyph, default };
    let app = |pid, name: &str, rgb, volume, muted| AppVolume { pid, name: name.into(), icon: Some(demo_icon(rgb)), volume, muted };
    Audio {
        volume: 0.62,
        muted: false,
        devices: vec![device("a", "Headphones", "WH-1000XM5", icons::HEADPHONES, true), device("b", "Speakers", "Realtek(R) Audio", icons::SPEAKER, false)],
        mic: true,
        mic_muted: false,
        apps: vec![
            app(2, "Discord", [88, 101, 242], 1.0, false),
            app(3, "Microsoft Edge", [38, 160, 218], 0.45, true),
            app(1, "Spotify", [30, 215, 96], 0.8, false),
            AppVolume { pid: 0, name: "System".into(), icon: None, volume: 0.6, muted: false },
        ],
        brightness: Some(0.7),
        dark: true,
    }
}

/// Coloured disc standing in for an app icon.
fn demo_icon([r, g, b]: [u8; 3]) -> Image {
    let n = 48u32;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for i in 0..n * n {
        let (x, y) = ((i % n) as f32 - 23.5, (i / n) as f32 - 23.5);
        px.extend([r, g, b, ((23.5 - (x * x + y * y).sqrt()).clamp(0.0, 1.0) * 255.0) as u8]);
    }
    Image::from_rgba(n, n, px)
}

/// Shows the level read-out in the island.
pub fn show_osd(s: &mut State, kind: OsdKind, value: f32) {
    s.osd = Some(Osd { kind, value, until: s.time + 1.6 });
}

// ---- service thread ----

/// Marks changes made by us, so they do not come back as someone else's.
const OURS: GUID = GUID::from_u128(0x5b0f6f0e_3c1d_4c55_9a35_6f1d2a7be0c1);
/// Pause after the last slider move before the real values are published again.
const SETTLE: Duration = Duration::from_millis(150);

fn run() {
    let rx = CMD.open();
    let (display, display_rx) = channel();
    super::spawn("display", move || display::run(display_rx));

    let mut e = Engine::default();
    e.refresh_devices();
    let (mut devices, mut sessions, mut settle) = (None::<Instant>, None::<Instant>, None::<Instant>);
    loop {
        let first = match [devices, sessions, settle].into_iter().flatten().min() {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
        };
        if matches!(first, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        let now = Instant::now();
        for c in coalesce(first.into_iter().chain(rx.try_iter()).collect()) {
            let mut done = Ok(());
            match c {
                AudioCmd::Volume(v) => {
                    done = e.set_volume(v);
                    settle = Some(now + SETTLE);
                }
                AudioCmd::ToggleMute => done = e.toggle_mute(),
                AudioCmd::ToggleMic => done = e.toggle_mic(),
                AudioCmd::Device(id) => {
                    if let Err(x) = e.set_default(&id) {
                        crate::log!("audio: default device: {x}");
                    }
                    // Put the list right either way: the UI has already moved the tick.
                    e.shown.clear();
                    devices = Some(now + Duration::from_millis(60));
                }
                AudioCmd::AppVolume(pid, v) => {
                    e.set_app(pid, |s| unsafe {
                        s.vol.SetMasterVolume(v.clamp(0.0, 1.0), &OURS)?;
                        if v > 0.0 { s.vol.SetMute(false, &OURS) } else { Ok(()) }
                    });
                    settle = Some(now + SETTLE);
                }
                AudioCmd::AppMute(pid) => {
                    let to = !e.apps().iter().any(|a| a.pid == pid && a.muted);
                    e.set_app(pid, |s| unsafe { s.vol.SetMute(to, &OURS) });
                    e.post_apps(true);
                }
                AudioCmd::Brightness(v) => {
                    let _ = display.send(display::Cmd::Set(v));
                }
                AudioCmd::Dark(on) => super::spawn("theme-set", move || theme::set(on)),
                AudioCmd::Refresh => {
                    let _ = display.send(display::Cmd::Refresh);
                    if e.outdated() {
                        devices = Some(now);
                    }
                }
                AudioCmd::Changed(Change::Level) => e.level_changed(),
                AudioCmd::Changed(Change::Mic) => e.post_mic(false),
                AudioCmd::Changed(Change::Apps) => e.post_apps(false),
                // Several arrive together when a headset is plugged in.
                AudioCmd::Changed(Change::Devices) => devices = Some(now + Duration::from_millis(120)),
                AudioCmd::Changed(Change::Sessions) => sessions = sessions.or(Some(now + Duration::from_millis(80))),
            }
            if done.is_err() {
                // The device went away or the audio service restarted.
                e.detach();
                devices = Some(now + Duration::from_millis(200));
            }
        }
        let now = Instant::now();
        let due = |t: &mut Option<Instant>| t.is_some_and(|x| x <= now) && t.take().is_some();
        if due(&mut devices) {
            sessions = None;
            e.refresh_devices();
        }
        if due(&mut sessions) {
            e.refresh_sessions();
            e.post_apps(false);
        }
        if due(&mut settle) {
            e.post_level();
            e.post_apps(true);
        }
    }
}

/// Keeps only the last of a run of slider positions.
fn coalesce(v: Vec<AudioCmd>) -> Vec<AudioCmd> {
    let same = |a: &AudioCmd, b: &AudioCmd| match (a, b) {
        (AudioCmd::Volume(_), AudioCmd::Volume(_)) | (AudioCmd::Brightness(_), AudioCmd::Brightness(_)) => true,
        (AudioCmd::AppVolume(a, _), AudioCmd::AppVolume(b, _)) => a == b,
        (AudioCmd::Changed(a), AudioCmd::Changed(b)) => a == b,
        _ => false,
    };
    (0..v.len()).filter(|&i| !v[i + 1..].iter().any(|b| same(&v[i], b))).map(|i| v[i].clone()).collect()
}

// ---- callbacks: run on Windows' threads, only ever queue a message ----

fn changed(c: Change) -> Result<()> {
    CMD.send(AudioCmd::Changed(c));
    Ok(())
}

#[implement(IAudioEndpointVolumeCallback)]
struct LevelEvents(Change);
impl IAudioEndpointVolumeCallback_Impl for LevelEvents_Impl {
    fn OnNotify(&self, n: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        if unsafe { n.as_ref() }.is_some_and(|n| n.guidEventContext != OURS) { changed(self.0) } else { Ok(()) }
    }
}

#[implement(IAudioSessionNotification)]
struct NewSession;
impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        changed(Change::Sessions)
    }
}

#[implement(IAudioSessionEvents)]
struct SessionEvents;
impl IAudioSessionEvents_Impl for SessionEvents_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, ctx: *const GUID) -> Result<()> {
        if unsafe { ctx.as_ref() }.is_none_or(|g| *g != OURS) { changed(Change::Apps) } else { Ok(()) }
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, s: AudioSessionState) -> Result<()> {
        if s == AudioSessionStateExpired { changed(Change::Sessions) } else { Ok(()) }
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        changed(Change::Sessions)
    }
}

#[implement(IMMNotificationClient)]
struct DeviceEvents;
impl IMMNotificationClient_Impl for DeviceEvents_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        changed(Change::Devices)
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        changed(Change::Devices)
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        changed(Change::Devices)
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        changed(Change::Devices)
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        if *key == NAME || *key == FULL_NAME { changed(Change::Devices) } else { Ok(()) }
    }
}

// ---- undocumented: what the Sound control panel uses to pick the default device ----

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn get_mix_format(&self, id: PCWSTR, format: *mut *mut core::ffi::c_void) -> HRESULT;
    unsafe fn get_device_format(&self, id: PCWSTR, default: i32, format: *mut *mut core::ffi::c_void) -> HRESULT;
    unsafe fn reset_device_format(&self, id: PCWSTR) -> HRESULT;
    unsafe fn set_device_format(&self, id: PCWSTR, endpoint: *mut core::ffi::c_void, mix: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn get_processing_period(&self, id: PCWSTR, default: i32, period: *mut i64, min: *mut i64) -> HRESULT;
    unsafe fn set_processing_period(&self, id: PCWSTR, period: *mut i64) -> HRESULT;
    unsafe fn get_share_mode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn set_share_mode(&self, id: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn get_property_value(&self, id: PCWSTR, key: *const PROPERTYKEY, value: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn set_property_value(&self, id: PCWSTR, key: *const PROPERTYKEY, value: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
    unsafe fn set_endpoint_visibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

// ---- engine ----

const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
const FULL_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const ADAPTER: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x026e516e_b814_414b_83cd_856d6fef4822), pid: 2 };
const FORM_FACTOR: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
const SCREEN: &str = "\u{E7F4}";

/// A default endpoint's volume with our callback on it.
struct Level {
    id: String,
    vol: IAudioEndpointVolume,
    cb: IAudioEndpointVolumeCallback,
}
impl Level {
    fn new(d: &IMMDevice, c: Change) -> Result<Level> {
        unsafe {
            let id = device_id(d)?;
            let vol: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None)?;
            let cb: IAudioEndpointVolumeCallback = LevelEvents(c).into();
            vol.RegisterControlChangeNotify(&cb)?;
            Ok(Level { id, vol, cb })
        }
    }
    fn read(&self) -> Result<(f32, bool)> {
        unsafe { Ok((self.vol.GetMasterVolumeLevelScalar()?, self.vol.GetMute()?.as_bool())) }
    }
}
impl Drop for Level {
    fn drop(&mut self) {
        let _ = unsafe { self.vol.UnregisterControlChangeNotify(&self.cb) };
    }
}

struct Manager {
    id: String,
    mgr: IAudioSessionManager2,
    cb: IAudioSessionNotification,
}
impl Manager {
    fn new(d: &IMMDevice) -> Result<Manager> {
        unsafe {
            let id = device_id(d)?;
            let mgr: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
            let cb: IAudioSessionNotification = NewSession.into();
            mgr.RegisterSessionNotification(&cb)?;
            Ok(Manager { id, mgr, cb })
        }
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        let _ = unsafe { self.mgr.UnregisterSessionNotification(&self.cb) };
    }
}

struct Session {
    /// Session instance identifier.
    id: String,
    ctl: IAudioSessionControl2,
    vol: ISimpleAudioVolume,
    cb: IAudioSessionEvents,
    pid: u32,
    /// Sessions with the same key are one row in the mixer.
    key: String,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = unsafe { self.ctl.UnregisterAudioSessionNotification(&self.cb) };
    }
}

#[derive(Default)]
struct Engine {
    en: Option<(IMMDeviceEnumerator, IMMNotificationClient)>,
    out: Option<Level>,
    /// The default microphone, and the communications one if it differs.
    mics: Vec<Level>,
    /// One per active output: apps may be routed away from the default.
    managers: Vec<Manager>,
    sessions: Vec<Session>,
    /// Name and icon by session key.
    looks: HashMap<String, (String, Option<Image>)>,
    level: (f32, bool),
    shown: Vec<Device>,
    shown_mic: Option<(bool, bool)>,
    shown_apps: Vec<AppVolume>,
}

impl Engine {
    fn connect(&mut self) -> Option<IMMDeviceEnumerator> {
        if self.en.is_none() {
            let make = || unsafe {
                let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let cb: IMMNotificationClient = DeviceEvents.into();
                en.RegisterEndpointNotificationCallback(&cb)?;
                Result::Ok((en, cb))
            };
            self.en = make().inspect_err(|e| crate::log!("audio: {e}")).ok();
        }
        self.en.as_ref().map(|e| e.0.clone())
    }
    fn detach(&mut self) {
        self.out = None;
        self.mics.clear();
        self.sessions.clear();
        self.managers.clear();
    }
    /// The endpoint we hold no longer answers, or there is none.
    fn outdated(&self) -> bool {
        self.out.as_ref().is_none_or(|o| o.read().is_err())
    }

    fn refresh_devices(&mut self) {
        let Some(en) = self.connect() else { return };
        let default = |flow, role| unsafe { en.GetDefaultAudioEndpoint(flow, role).ok() };
        let out = default(eRender, eConsole);
        let id = out.as_ref().and_then(|d| device_id(d).ok());

        let all = || unsafe {
            let l = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            Result::Ok((0..l.GetCount()?).filter_map(|i| l.Item(i).ok()).collect::<Vec<IMMDevice>>())
        };
        let active = all().unwrap_or_default();
        let list: Vec<Device> = active.iter().filter_map(|d| describe_device(d, id.as_deref()).ok()).collect();

        if self.out.as_ref().map(|o| &o.id) != id.as_ref() || self.outdated() {
            self.out = out.and_then(|d| Level::new(&d, Change::Level).ok());
            self.post_level();
        }
        let mut mics: Vec<Level> = vec![];
        for role in [eConsole, eCommunications] {
            if let Some(l) = default(eCapture, role).and_then(|d| Level::new(&d, Change::Mic).ok())
                && !mics.iter().any(|m| m.id == l.id)
            {
                mics.push(l);
            }
        }
        self.mics = mics;

        self.managers.retain(|m| list.iter().any(|d| d.id == m.id) && unsafe { m.mgr.GetSessionEnumerator() }.is_ok());
        for d in &active {
            if device_id(d).is_ok_and(|id| !self.managers.iter().any(|m| m.id == id))
                && let Ok(m) = Manager::new(d)
            {
                self.managers.push(m);
            }
        }
        if list != self.shown {
            self.shown = list.clone();
            post(move |s| s.audio.devices = list);
        }
        self.post_mic(false);
        self.refresh_sessions();
        self.post_apps(false);
    }

    fn refresh_sessions(&mut self) {
        let mut old: HashMap<String, Session> = self.sessions.drain(..).map(|s| (s.id.clone(), s)).collect();
        let mut now = vec![];
        for m in &self.managers {
            // Asking for the enumerator is also what arms the "session created" event.
            let Ok(list) = (unsafe { m.mgr.GetSessionEnumerator() }) else { continue };
            for i in 0..unsafe { list.GetCount() }.unwrap_or(0) {
                let Ok(ctl) = (unsafe { list.GetSession(i) }).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                if unsafe { ctl.GetState() }.is_ok_and(|s| s == AudioSessionStateExpired) {
                    continue;
                }
                let Ok(id) = (unsafe { ctl.GetSessionInstanceIdentifier() }).map(take_string) else { continue };
                if let Some(s) = old.remove(&id) {
                    now.push(s);
                    continue;
                }
                let system = unsafe { ctl.IsSystemSoundsSession() } == HRESULT(0);
                let pid = if system { 0 } else { unsafe { ctl.GetProcessId() }.unwrap_or(0) };
                if !system && (pid == 0 || pid == std::process::id()) {
                    continue;
                }
                let Some(key) = (if system { Some(String::new()) } else { process::key(pid) }) else { continue };
                if !self.looks.contains_key(&key) {
                    self.looks.insert(key.clone(), if system { ("System".into(), None) } else { process::look(&key) });
                }
                let Ok(vol) = ctl.cast::<ISimpleAudioVolume>() else { continue };
                let cb: IAudioSessionEvents = SessionEvents.into();
                if unsafe { ctl.RegisterAudioSessionNotification(&cb) }.is_ok() {
                    now.push(Session { id, ctl, vol, cb, pid, key });
                }
            }
        }
        self.sessions = now;
        if self.looks.len() > self.sessions.len() + 32 {
            self.looks.retain(|k, _| self.sessions.iter().any(|s| &s.key == k));
        }
    }

    fn apps(&self) -> Vec<AppVolume> {
        let raw = self.sessions.iter().filter_map(|s| unsafe {
            let (name, icon) = self.looks.get(&s.key)?.clone();
            let a = AppVolume { pid: s.pid, name, icon, volume: s.vol.GetMasterVolume().ok()?, muted: s.vol.GetMute().ok()?.as_bool() };
            Some((s.key.as_str(), a, s.ctl.GetState().is_ok_and(|s| s == AudioSessionStateActive)))
        });
        group(raw.collect())
    }
    fn set_app(&self, pid: u32, f: impl Fn(&Session) -> Result<()>) {
        let Some(key) = self.sessions.iter().find(|s| s.pid == pid).map(|s| &s.key) else { return };
        for s in self.sessions.iter().filter(|s| &s.key == key) {
            let _ = f(s);
        }
    }
    fn post_apps(&mut self, force: bool) {
        let a = self.apps();
        if force || a != self.shown_apps {
            self.shown_apps = a.clone();
            post(move |s| s.audio.apps = a);
        }
    }

    fn post_level(&mut self) {
        let (v, m) = self.out.as_ref().and_then(|o| o.read().ok()).unwrap_or_default();
        self.level = (v, m);
        post(move |s| (s.audio.volume, s.audio.muted) = (v, m));
    }
    /// Someone else moved the volume: keys, another app, a headset button.
    fn level_changed(&mut self) {
        let Some((v, m)) = self.out.as_ref().and_then(|o| o.read().ok()) else { return };
        if (v - self.level.0).abs() < 0.0005 && m == self.level.1 {
            return;
        }
        self.level = (v, m);
        post(move |s| {
            (s.audio.volume, s.audio.muted) = (v, m);
            show_osd(s, if m { OsdKind::Muted } else { OsdKind::Volume }, v);
        });
    }
    fn set_volume(&mut self, v: f32) -> Result<()> {
        let Some(o) = &self.out else { return Ok(()) };
        unsafe {
            o.vol.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), &OURS)?;
            if v > 0.0 && o.vol.GetMute()?.as_bool() {
                o.vol.SetMute(false, &OURS)?;
            }
        }
        self.level = o.read()?;
        Ok(())
    }
    fn toggle_mute(&mut self) -> Result<()> {
        if let Some(o) = &self.out {
            unsafe { o.vol.SetMute(!o.vol.GetMute()?.as_bool(), &OURS)? };
        }
        self.post_level();
        Ok(())
    }

    fn mic_muted(&self) -> bool {
        !self.mics.is_empty() && self.mics.iter().all(|m| m.read().is_ok_and(|l| l.1))
    }
    fn post_mic(&mut self, force: bool) {
        let now = (!self.mics.is_empty(), self.mic_muted());
        if force || self.shown_mic != Some(now) {
            self.shown_mic = Some(now);
            post(move |s| (s.audio.mic, s.audio.mic_muted) = now);
        }
    }
    fn toggle_mic(&mut self) -> Result<()> {
        let to = !self.mic_muted();
        for m in &self.mics {
            unsafe { m.vol.SetMute(to, &OURS)? };
        }
        self.post_mic(true);
        Ok(())
    }

    fn set_default(&mut self, id: &str) -> Result<()> {
        let Some(en) = self.connect() else { return Ok(()) };
        let current = |role| unsafe { en.GetDefaultAudioEndpoint(eRender, role).and_then(|d| device_id(&d)).ok() };
        // Leave a separately chosen communications device alone.
        let calls_too = current(eCommunications) == current(eConsole);
        unsafe {
            let wide = crate::platform::wide(id);
            let id = PCWSTR(wide.as_ptr());
            // Only a device Windows has just confirmed gets near the undocumented call.
            if en.GetDevice(id)?.GetState()? != DEVICE_STATE_ACTIVE {
                return Ok(());
            }
            let p: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
            p.set_default_endpoint(id, eConsole).ok()?;
            p.set_default_endpoint(id, eMultimedia).ok()?;
            if calls_too {
                p.set_default_endpoint(id, eCommunications).ok()?;
            }
        }
        Ok(())
    }
}

/// One mixer row per app, from (key, session, is it playing).
fn group(raw: Vec<(&str, AppVolume, bool)>) -> Vec<AppVolume> {
    let mut out: Vec<(&str, AppVolume, bool)> = vec![];
    for (key, a, active) in raw {
        match out.iter_mut().find(|o| o.0 == key) {
            Some(o) => {
                o.1.pid = o.1.pid.min(a.pid);
                o.1.muted &= a.muted;
                // The session that is playing speaks for the app.
                if active && !o.2 {
                    (o.1.volume, o.2) = (a.volume, true);
                }
            }
            None => out.push((key, a, active)),
        }
    }
    out.sort_by_cached_key(|(_, a, _)| (a.pid == 0, a.name.to_lowercase()));
    out.into_iter().map(|o| o.1).collect()
}

fn take_string(p: PWSTR) -> String {
    unsafe {
        let s = if p.is_null() { String::new() } else { p.to_string().unwrap_or_default() };
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
fn device_id(d: &IMMDevice) -> Result<String> {
    unsafe { d.GetId().map(take_string) }
}
fn describe_device(d: &IMMDevice, default: Option<&str>) -> Result<Device> {
    unsafe {
        let id = device_id(d)?;
        let p: IPropertyStore = d.OpenPropertyStore(STGM_READ)?;
        let text = |k| p.GetValue(&k).ok().and_then(|v| BSTR::try_from(&v).ok()).map(|b| b.to_string()).unwrap_or_default();
        let form = p.GetValue(&FORM_FACTOR).map_or(10, |v| PropVariantToUInt32WithDefault(&v, 10));
        let (mut name, detail) = (text(NAME), text(ADAPTER));
        if name.is_empty() {
            name = text(FULL_NAME);
        }
        let glyph = match form {
            3 | 5 => icons::HEADPHONES,
            9 => SCREEN,
            _ => icons::SPEAKER,
        };
        Ok(Device { default: default == Some(id.as_str()), id, name, detail, glyph })
    }
}

/// Which app a session belongs to, and how to show it.
mod process {
    use crate::gfx::Image;
    use crate::platform::wide;
    use std::path::Path;
    use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, SIZE};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::{Interface, PCWSTR, PWSTR, w};

    const APPS: &str = "shell:AppsFolder\\";

    /// Exe path, or the shell path of a packaged app. None once the process is gone.
    pub fn key(pid: u32) -> Option<String> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 1024];
            let mut n = buf.len() as u32;
            let key = if GetApplicationUserModelId(h, &mut n, Some(PWSTR(buf.as_mut_ptr()))) == ERROR_SUCCESS {
                Some(format!("{APPS}{}", String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])))
            } else {
                n = buf.len() as u32;
                QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).ok().map(|_| String::from_utf16_lossy(&buf[..n as usize]))
            };
            let _ = CloseHandle(h);
            key.filter(|k| !k.is_empty())
        }
    }

    pub fn look(key: &str) -> (String, Option<Image>) {
        let path = wide(key);
        let item: Option<IShellItem> = unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok() };
        let icon = item.as_ref().and_then(icon);
        let name = if key.starts_with(APPS) {
            item.and_then(|i| unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()).map(super::take_string)
        } else {
            description(PCWSTR(path.as_ptr()))
        };
        let stem = || Path::new(key).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        (name.filter(|n| !n.is_empty()).unwrap_or_else(stem), icon)
    }

    /// FileDescription from the exe's version block.
    fn description(path: PCWSTR) -> Option<String> {
        unsafe {
            let n = GetFileVersionInfoSizeW(path, None);
            if n == 0 {
                return None;
            }
            let mut buf = vec![0u8; n as usize];
            GetFileVersionInfoW(path, None, n, buf.as_mut_ptr() as _).ok()?;
            let query = |q: PCWSTR| {
                let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
                (VerQueryValueW(buf.as_ptr() as _, q, &mut p, &mut n).as_bool() && !p.is_null() && n > 0).then_some((p as *const u16, n as usize))
            };
            let (t, bytes) = query(w!("\\VarFileInfo\\Translation"))?;
            if bytes < 4 {
                return None;
            }
            let q = wide(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", t.read_unaligned(), t.add(1).read_unaligned()));
            let (p, len) = query(PCWSTR(q.as_ptr()))?;
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            Some(s.trim_end_matches('\0').trim().to_string())
        }
    }

    fn icon(item: &IShellItem) -> Option<Image> {
        unsafe {
            let f: IShellItemImageFactory = item.cast().ok()?;
            let bmp = f.GetImage(SIZE { cx: 48, cy: 48 }, SIIGBF_ICONONLY).ok()?;
            let img = pixels(bmp);
            let _ = DeleteObject(bmp.into());
            img
        }
    }

    /// 32-bit premultiplied bitmap to straight RGBA.
    fn pixels(bmp: HBITMAP) -> Option<Image> {
        let mut b = BITMAP::default();
        let ok = unsafe { GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut b as *mut _ as _)) } != 0;
        let (w, h) = (b.bmWidth, b.bmHeight.abs());
        if !ok || !(1..=512).contains(&w) || !(1..=512).contains(&h) {
            return None;
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let lines = unsafe {
            let dc = GetDC(None);
            let n = GetDIBits(dc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            n
        };
        if lines != h {
            return None;
        }
        let no_alpha = px.chunks_exact(4).all(|p| p[3] == 0);
        for p in px.chunks_exact_mut(4) {
            let a = if no_alpha { 255 } else { p[3] as u32 };
            let un = |c: u8| if a == 0 { 0 } else { (c as u32 * 255 / a).min(255) as u8 };
            (p[0], p[1], p[2], p[3]) = (un(p[2]), un(p[1]), un(p[0]), a as u8);
        }
        Some(Image::from_rgba(w as u32, h as u32, px))
    }
}

/// Brightness: WMI for built-in panels, DDC/CI for monitors. Own thread, because a monitor may
/// take a tenth of a second to answer.
mod display {
    use super::*;
    use windows::Win32::Devices::Display::*;
    use windows::Win32::Foundation::{E_FAIL, HANDLE, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Variant::*;
    use windows::Win32::System::Wmi::*;

    pub enum Cmd {
        Set(f32),
        Refresh,
    }

    /// VCP code for brightness.
    const LUMINANCE: u8 = 0x10;
    /// `clock()` value until which panel events are echoes of our own change.
    static QUIET: AtomicU64 = AtomicU64::new(0);

    fn clock() -> u64 {
        static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        T0.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    pub struct Monitor {
        h: HANDLE,
        max: u32,
        /// Level when last read, 0..1.
        base: f32,
        last: u32,
    }
    impl Drop for Monitor {
        fn drop(&mut self) {
            let _ = unsafe { DestroyPhysicalMonitor(self.h) };
        }
    }

    #[derive(Default)]
    pub struct Screens {
        /// Built-in panel and its level when last read.
        pub panel: Option<(IWbemServices, f32)>,
        pub monitors: Vec<Monitor>,
    }

    impl Screens {
        pub fn open() -> Screens {
            Screens { panel: wmi().ok().and_then(|w| panel_level(&w).map(|v| (w, v))), monitors: monitors() }
        }
        /// The built-in panel, else the primary monitor, speaks for all of them.
        pub fn level(&self) -> Option<f32> {
            self.panel.as_ref().map(|p| p.1).or(self.monitors.first().map(|m| m.base))
        }
        /// Moves every screen, keeping their differences. False if none took it.
        fn set(&mut self, v: f32) -> bool {
            let Some(lead) = self.level() else { return false };
            let mut ok = false;
            if let Some((w, base)) = &self.panel {
                QUIET.store(clock() + 1200, Ordering::Relaxed);
                ok |= set_panel(w, (follow(v, lead, *base) * 100.0).round() as u8).inspect_err(|e| crate::log!("brightness: {e}")).is_ok();
            }
            for m in &mut self.monitors {
                let n = (follow(v, lead, m.base) * m.max as f32).round() as u32;
                if n == m.last || unsafe { SetVCPFeature(m.h, LUMINANCE, n) } != 0 {
                    m.last = n;
                    ok = true;
                }
            }
            ok
        }
    }

    /// Where a screen that stood at `own` while the leading one stood at `lead` goes for `v`:
    /// both ends meet, the resting point is kept.
    pub fn follow(v: f32, lead: f32, own: f32) -> f32 {
        let v = v.clamp(0.0, 1.0);
        let r = if v < lead {
            own * v / lead
        } else if v > lead {
            own + (1.0 - own) * (v - lead) / (1.0 - lead)
        } else {
            own
        };
        r.clamp(0.0, 1.0)
    }

    pub fn run(rx: Receiver<Cmd>) {
        let mut sc = Screens::open();
        let mut read_at = Instant::now();
        let mut shown = sc.level();
        let publish = |v: Option<f32>| post(move |s| s.audio.brightness = v);
        if shown.is_some() {
            publish(shown);
        }
        let mut listening = false;
        let mut next = None;
        loop {
            if sc.panel.is_some() && !listening {
                listening = true;
                crate::services::spawn("brightness", || {
                    let _ = panel_events();
                });
            }
            let Some(mut c) = next.take().or_else(|| rx.recv().ok()) else { return };
            // The newest position wins; a refresh never hides one.
            for n in rx.try_iter() {
                if matches!(n, Cmd::Set(_)) || matches!(c, Cmd::Refresh) {
                    c = n;
                }
            }
            match c {
                Cmd::Set(v) => {
                    let mut ok = sc.set(v);
                    if !ok {
                        // Handles go stale when a monitor sleeps or is replugged.
                        sc = Screens::open();
                        ok = sc.set(v);
                    }
                    shown = if ok { Some(v) } else { sc.level() };
                    if !ok {
                        publish(shown);
                    }
                    // DDC/CI wants 50 ms between writes.
                    std::thread::sleep(Duration::from_millis(if sc.monitors.is_empty() { 30 } else { 60 }));
                }
                Cmd::Refresh => {
                    if read_at.elapsed() < Duration::from_secs(3) {
                        continue;
                    }
                    sc = Screens::open();
                    read_at = Instant::now();
                    next = rx.try_recv().ok();
                    let differs = match (sc.level(), shown) {
                        (Some(a), Some(b)) => (a - b).abs() > 0.006,
                        (a, b) => a != b,
                    };
                    if differs && next.is_none() {
                        shown = sc.level();
                        publish(shown);
                    }
                }
            }
        }
    }

    // ---- DDC/CI ----

    fn monitors() -> Vec<Monitor> {
        unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> BOOL {
            unsafe { (*(lp.0 as *mut Vec<HMONITOR>)).push(m) };
            true.into()
        }
        let mut all: Vec<HMONITOR> = vec![];
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize));
        }
        all.sort_by_key(|m| {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let primary = unsafe { GetMonitorInfoW(*m, &mut i) }.as_bool() && i.dwFlags & 1 != 0;
            !primary
        });
        let mut out = vec![];
        for m in all {
            unsafe {
                let mut n = 0;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n).is_err() || n == 0 {
                    continue;
                }
                let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
                if GetPhysicalMonitorsFromHMONITOR(m, &mut v).is_err() {
                    continue;
                }
                for p in v {
                    let mut m = Monitor { h: p.hPhysicalMonitor, max: 0, base: 0.0, last: 0 };
                    if m.read() {
                        out.push(m);
                    }
                }
            }
        }
        out
    }
    impl Monitor {
        /// The first request after a while is often lost, so ask again.
        fn read(&mut self) -> bool {
            for i in 0..3 {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let (mut cur, mut max) = (0, 0);
                if unsafe { GetVCPFeatureAndVCPFeatureReply(self.h, LUMINANCE, None, &mut cur, Some(&mut max)) } != 0 && max > 0 {
                    cur = cur.min(max);
                    (self.max, self.last, self.base) = (max, cur, cur as f32 / max as f32);
                    return true;
                }
            }
            false
        }
    }

    // ---- WMI ----

    fn wmi() -> Result<IWbemServices> {
        unsafe {
            let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let none = BSTR::new();
            let s = l.ConnectServer(&BSTR::from("ROOT\\WMI"), &none, &none, &none, 0, &none, None)?;
            // RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE
            CoSetProxyBlanket(&s, 10, 0, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
            Ok(s)
        }
    }
    fn next(e: &IEnumWbemClassObject, ms: i32) -> Option<IWbemClassObject> {
        let (mut row, mut n) = ([None], 0);
        unsafe { e.Next(ms, &mut row, &mut n) }.is_ok().then(|| row[0].take()).flatten()
    }
    fn query(s: &IWbemServices, q: &str) -> Option<IWbemClassObject> {
        next(&unsafe { s.ExecQuery(&"WQL".into(), &q.into(), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None) }.ok()?, 3000)
    }
    fn get(o: &IWbemClassObject, name: PCWSTR) -> Option<VARIANT> {
        let mut v = VARIANT::default();
        unsafe { o.Get(name, 0, &mut v, None, None) }.ok()?;
        Some(v)
    }
    fn fraction(v: VARIANT) -> Option<f32> {
        u32::try_from(&v).ok().map(|p| p.min(100) as f32 / 100.0)
    }
    fn panel_level(s: &IWbemServices) -> Option<f32> {
        fraction(get(&query(s, "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE")?, w!("CurrentBrightness"))?)
    }
    fn set_panel(s: &IWbemServices, percent: u8) -> Result<()> {
        let missing = || windows::core::Error::from(E_FAIL);
        unsafe {
            let target = query(s, "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE").ok_or_else(missing)?;
            let path = BSTR::try_from(&get(&target, w!("__PATH")).ok_or_else(missing)?)?;
            let mut class = None;
            s.GetObject(&"WmiMonitorBrightnessMethods".into(), WBEM_GENERIC_FLAG_TYPE(0), None, Some(&mut class), None)?;
            let (mut args, mut out) = (None, None);
            class.ok_or_else(missing)?.GetMethod(w!("WmiSetBrightness"), 0, &mut args, &mut out)?;
            let args = args.ok_or_else(missing)?.SpawnInstance(0)?;
            args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            args.Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)?;
            s.ExecMethod(&path, &"WmiSetBrightness".into(), WBEM_GENERIC_FLAG_TYPE(0), None, &args, None, None)
        }
    }
    /// Blocks on brightness keys and other programs moving the built-in panel.
    fn panel_events() -> Result<()> {
        let s = wmi()?;
        let e = unsafe { s.ExecNotificationQuery(&"WQL".into(), &"SELECT * FROM WmiMonitorBrightnessEvent".into(), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)? };
        while let Some(o) = next(&e, WBEM_INFINITE) {
            let Some(v) = get(&o, w!("Brightness")).and_then(fraction) else { continue };
            if clock() < QUIET.load(Ordering::Relaxed) {
                continue;
            }
            post(move |s| {
                if s.audio.brightness.is_none_or(|b| (b - v).abs() > 0.004) {
                    s.audio.brightness = Some(v);
                    show_osd(s, OsdKind::Brightness, v);
                }
            });
        }
        Ok(())
    }
}

/// The dark/light setting in HKCU.
mod theme {
    use super::post;
    use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
    use windows::Win32::System::Registry::*;
    use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
    use windows::core::{PCWSTR, w};

    const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

    pub fn dark() -> Option<bool> {
        let (mut v, mut n) = (1u32, 4u32);
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) };
        (r == ERROR_SUCCESS).then_some(v == 0)
    }
    fn publish() {
        // Windows is light until the value exists.
        let d = dark().unwrap_or(false);
        post(move |s| s.audio.dark = d);
    }

    pub fn watch() {
        publish();
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, KEY, None, KEY_QUERY_VALUE | KEY_NOTIFY, &mut key) } != ERROR_SUCCESS {
            return;
        }
        // Blocks until a value in the key changes.
        while unsafe { RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_LAST_SET, None, false) } == ERROR_SUCCESS {
            std::thread::sleep(std::time::Duration::from_millis(60));
            publish();
        }
        let _ = unsafe { RegCloseKey(key) };
    }

    pub fn set(on: bool) {
        let light = !on as u32;
        unsafe {
            for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
                let r = RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some(&light as *const _ as _), 4);
                if r != ERROR_SUCCESS {
                    crate::log!("theme: {r:?}");
                }
            }
            SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ImmersiveColorSet").0 as isize), SMTO_ABORTIFHUNG, 200, None);
        }
        publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_runs_collapse() {
        use AudioCmd::*;
        let v = coalesce(vec![Volume(0.1), AppVolume(1, 0.2), Volume(0.2), ToggleMute, AppVolume(2, 0.5), AppVolume(1, 0.3), Volume(0.4)]);
        assert_eq!(v, vec![ToggleMute, AppVolume(2, 0.5), AppVolume(1, 0.3), Volume(0.4)]);
        assert_eq!(coalesce(vec![ToggleMute, ToggleMute]).len(), 2);
    }

    #[test]
    fn sessions_group_by_app() {
        let a = |pid, name: &str, volume, muted| super::AppVolume { pid, name: name.into(), icon: None, volume, muted };
        let v = group(vec![
            ("", a(0, "System", 1.0, false), false),
            ("z", a(9, "zeta", 0.2, true), false),
            ("a", a(5, "Alpha", 0.5, true), false),
            ("z", a(4, "zeta", 0.7, false), true),
        ]);
        assert_eq!(v.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Alpha", "zeta", "System"]);
        assert_eq!((v[1].pid, v[1].volume, v[1].muted), (4, 0.7, false));
    }

    #[test]
    fn screens_keep_their_difference() {
        use display::follow;
        assert_eq!(follow(0.5, 0.5, 0.3), 0.3);
        assert_eq!(follow(0.0, 0.5, 0.3), 0.0);
        assert_eq!(follow(1.0, 0.5, 0.3), 1.0);
        assert!((follow(0.25, 0.5, 0.3) - 0.15).abs() < 1e-6);
        assert_eq!(follow(0.4, 0.0, 0.0), 0.4);
        assert_eq!(follow(1.0, 1.0, 0.6), 0.6);
        assert_eq!(follow(0.0, 0.0, 0.3), 0.3);
    }

    fn com() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    }

    /// Reads the real devices; prints counts only.
    #[test]
    #[ignore]
    fn live_audio() {
        com();
        let t = Instant::now();
        let mut e = Engine::default();
        e.refresh_devices();
        let apps = e.apps();
        println!(
            "devices {} (default {}), mics {}, sessions {}, apps {}, {:?}",
            e.shown.len(),
            e.shown.iter().filter(|d| d.default).count(),
            e.mics.len(),
            e.sessions.len(),
            apps.len(),
            t.elapsed()
        );
        println!(
            "named {}, icons {}, adapters {}",
            apps.iter().filter(|a| !a.name.is_empty()).count(),
            apps.iter().filter(|a| a.icon.is_some()).count(),
            e.shown.iter().filter(|d| !d.detail.is_empty()).count()
        );
        println!("level ok {}", !e.outdated());
        let p: Result<IPolicyConfig> = unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) };
        println!("policy config {}", p.is_ok());
        let (n, t) = (e.sessions.len(), Instant::now());
        e.refresh_sessions();
        println!("again {:?}, same {}", t.elapsed(), e.sessions.len() == n);
    }

    #[test]
    #[ignore]
    fn live_display() {
        com();
        let t = Instant::now();
        let s = display::Screens::open();
        println!(
            "panel {}, monitors {}, level known {}, {:?}, colour mode known {}",
            s.panel.is_some(),
            s.monitors.len(),
            s.level().is_some(),
            t.elapsed(),
            theme::dark().is_some()
        );
    }
}
