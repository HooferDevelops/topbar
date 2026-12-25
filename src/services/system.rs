//! CPU, memory and battery every two seconds; processes, disks, GPU and network only while
//! `DETAIL` is set by the System panel.
use crate::bus::{self, Chan};
use crate::gfx::Image;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, UNICODE_STRING};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{BOOL, HSTRING, PWSTR, w};

/// Length of the histories.
pub const HISTORY: usize = 60;
/// Seconds between samples.
pub const STEP: f32 = 2.0;
const TOP: usize = 12;

#[derive(Clone, Debug, Default)]
pub struct Sys {
    /// 0..1
    pub cpu: f32,
    /// Oldest first, up to 60 samples.
    pub cpu_hist: VecDeque<f32>,
    pub ram: f32,
    pub ram_hist: VecDeque<f32>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    /// Counts samples of `cpu_hist` and `ram_hist`, so graphs can slide.
    pub tick: u32,
    pub gpu: Option<f32>,
    pub gpu_hist: VecDeque<f32>,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub net_down: f64,
    pub net_up: f64,
    pub net_hist: VecDeque<f64>,
    pub net_up_hist: VecDeque<f64>,
    /// Counts samples of `gpu_hist` and the network histories.
    pub detail_tick: u32,
    /// Busiest first.
    pub top: Vec<Proc>,
    pub uptime_s: u64,
    pub battery: Option<Battery>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub name: String,
    pub used_gb: f32,
    pub total_gb: f32,
}
/// A process together with its descendants of the same executable.
#[derive(Clone, Debug, Default)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    /// Share of the whole machine, 0..1.
    pub cpu: f32,
    pub mem_mb: f32,
    /// Processes in the group.
    pub count: u32,
    pub icon: Option<Image>,
    /// Not a system process, and we have the rights to end it.
    pub can_end: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub saver: bool,
    pub secs_left: Option<u32>,
    /// On mains power, whether or not it is still charging.
    pub plugged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SysCmd {
    /// Look at `DETAIL` now.
    Wake,
    /// Terminate a process group listed in `Sys::top`.
    End(u32),
}
pub static CMD: Chan<SysCmd> = Chan::new();
/// Collect processes, disks, GPU and network. Follow a change with `CMD.send(SysCmd::Wake)`.
pub static DETAIL: AtomicBool = AtomicBool::new(false);

pub fn push<T>(h: &mut VecDeque<T>, v: T) {
    while h.len() >= HISTORY {
        h.pop_front();
    }
    h.push_back(v);
}

pub fn start() {
    super::spawn("system", run);
}

fn run() {
    let rx = CMD.open();
    let period = Duration::from_secs_f32(STEP);
    let mut cpu = Cpu::default();
    cpu.sample();
    let d = disks();
    bus::post(move |s| s.sys.disks = d);
    let mut next = Instant::now() + Duration::from_millis(400);
    let mut detail: Option<Detail> = None;
    loop {
        let due = detail.as_ref().map_or(next, |d| d.next.min(next));
        if let Ok(SysCmd::End(pid)) = rx.recv_timeout(due.saturating_duration_since(Instant::now()))
            && let Some(d) = &mut detail
        {
            d.end(pid);
        }
        let now = Instant::now();
        if now >= next {
            next = now + period;
            base(cpu.sample());
        }
        match (&mut detail, DETAIL.load(Ordering::Acquire)) {
            (Some(_), false) => detail = None,
            (None, true) => detail = Some(Detail::new()),
            (Some(d), true) if now >= d.next => d.sample(),
            _ => {}
        }
    }
}

fn base(cpu: f32) {
    let (ram, used, total) = memory();
    let battery = battery();
    let up = unsafe { GetTickCount64() } / 1000;
    bus::post(move |s| {
        let q = &mut s.sys;
        q.cpu = cpu;
        (q.ram, q.ram_used_gb, q.ram_total_gb) = (ram, used, total);
        q.battery = battery;
        q.uptime_s = up;
        push(&mut q.cpu_hist, cpu);
        push(&mut q.ram_hist, ram);
        q.tick = q.tick.wrapping_add(1);
    });
}

fn ft(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

#[derive(Default)]
struct Cpu {
    idle: u64,
    all: u64,
    load: f32,
}
impl Cpu {
    fn sample(&mut self) -> f32 {
        let (mut i, mut k, mut u) = Default::default();
        if unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) }.is_ok() {
            // Kernel time includes idle time.
            let (idle, all) = (ft(i), ft(k) + ft(u));
            let (di, da) = (idle.saturating_sub(self.idle), all.saturating_sub(self.all));
            if da > 0 {
                self.load = (1.0 - di as f64 / da as f64).clamp(0.0, 1.0) as f32;
            }
            (self.idle, self.all) = (idle, all);
        }
        self.load
    }
}

fn memory() -> (f32, f32, f32) {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() || m.ullTotalPhys == 0 {
        return (0.0, 0.0, 0.0);
    }
    let gb = |b: u64| (b as f64 / (1u64 << 30) as f64) as f32;
    let used = m.ullTotalPhys.saturating_sub(m.ullAvailPhys);
    (used as f32 / m.ullTotalPhys as f32, gb(used), gb(m.ullTotalPhys))
}

fn battery() -> Option<Battery> {
    let mut p = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut p) }.ok()?;
    parse_battery(&p)
}
fn parse_battery(p: &SYSTEM_POWER_STATUS) -> Option<Battery> {
    const NONE: u8 = 128;
    const UNKNOWN: u8 = 255;
    if p.BatteryFlag == UNKNOWN || p.BatteryFlag & NONE != 0 || p.BatteryLifePercent == UNKNOWN {
        return None;
    }
    let plugged = p.ACLineStatus == 1;
    Some(Battery {
        percent: p.BatteryLifePercent.min(100),
        charging: p.BatteryFlag & 8 != 0,
        saver: p.SystemStatusFlag == 1,
        secs_left: (!plugged && p.BatteryLifeTime != u32::MAX).then_some(p.BatteryLifeTime),
        plugged,
    })
}

// ---- detail ----

struct Detail {
    next: Instant,
    n: u32,
    procs: Procs,
    net: NetMeter,
    gpu: Option<Gpu>,
}

impl Detail {
    /// Takes the baseline; rates follow with the first `sample`.
    fn new() -> Detail {
        let (mut procs, mut net) = (Procs::default(), NetMeter::default());
        procs.sample();
        net.sample();
        let gpu = Gpu::open();
        Detail { next: Instant::now() + Duration::from_millis(500), n: 0, procs, net, gpu }
    }
    fn sample(&mut self) {
        self.next = Instant::now() + Duration::from_secs_f32(STEP);
        let top = self.procs.sample();
        let (down, up) = self.net.sample();
        let gpu = self.gpu.as_mut().and_then(Gpu::sample);
        let disks = self.n.is_multiple_of(5).then(disks);
        self.n += 1;
        bus::post(move |s| {
            let q = &mut s.sys;
            q.top = top;
            (q.net_down, q.net_up) = (down, up);
            push(&mut q.net_hist, down);
            push(&mut q.net_up_hist, up);
            q.gpu = gpu;
            push(&mut q.gpu_hist, gpu.unwrap_or(0.0));
            q.detail_tick = q.detail_tick.wrapping_add(1);
            if let Some(d) = disks {
                q.disks = d;
            }
        });
    }
    fn end(&mut self, pid: u32) {
        if self.procs.end(pid) {
            self.next = Instant::now() + Duration::from_millis(250);
        }
    }
}

fn disks() -> Vec<Disk> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .filter_map(|i| {
            let name = format!("{}:", (b'A' + i) as char);
            let root = HSTRING::from(format!("{name}\\"));
            let (mut free, mut total) = (0u64, 0u64);
            unsafe {
                // DRIVE_FIXED; anything else may spin up, prompt or block on a network.
                if GetDriveTypeW(&root) != 3 {
                    return None;
                }
                GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)).ok()?;
            }
            let gb = |b: u64| (b as f64 / (1u64 << 30) as f64) as f32;
            (total > 0).then(|| Disk { name, used_gb: gb(total.saturating_sub(free)), total_gb: gb(total) })
        })
        .collect()
}

#[derive(Default)]
struct NetMeter {
    last: HashMap<u64, (u64, u64)>,
    at: Option<Instant>,
}
impl NetMeter {
    /// Bytes per second over all connected physical adapters.
    fn sample(&mut self) -> (f64, f64) {
        let mut t: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        let mut now = HashMap::new();
        unsafe {
            if GetIfTable2(&mut t).is_err() || t.is_null() {
                return (0.0, 0.0);
            }
            let first = &raw const (*t).Table as *const MIB_IF_ROW2;
            for i in 0..(*t).NumEntries as usize {
                let r = &*first.add(i);
                let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
                let filter = r.InterfaceAndOperStatusFlags._bitfield & 2 != 0;
                if hardware && !filter && r.OperStatus == IfOperStatusUp {
                    now.insert(r.InterfaceLuid.Value, (r.InOctets, r.OutOctets));
                }
            }
            FreeMibTable(t as _);
        }
        let at = Instant::now();
        let secs = self.at.replace(at).map_or(0.0, |a| (at - a).as_secs_f64());
        let out = rates(&self.last, &now, secs);
        self.last = now;
        out
    }
}
/// Adapters that appeared or whose counters restarted count from the next sample on.
fn rates(old: &HashMap<u64, (u64, u64)>, new: &HashMap<u64, (u64, u64)>, secs: f64) -> (f64, f64) {
    if secs <= 0.0 {
        return (0.0, 0.0);
    }
    let (mut d, mut u) = (0, 0);
    for (k, n) in new {
        if let Some(o) = old.get(k) {
            d += n.0.saturating_sub(o.0);
            u += n.1.saturating_sub(o.1);
        }
    }
    (d as f64 / secs, u as f64 / secs)
}

struct Gpu {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    buf: Vec<u64>,
}
impl Gpu {
    fn open() -> Option<Gpu> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let mut g = Gpu { query, counter: PDH_HCOUNTER::default(), buf: vec![] };
            let ok = PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut g.counter) == 0;
            if !ok {
                return None;
            }
            PdhCollectQueryData(query);
            Some(g)
        }
    }
    /// Load of the busiest 3D engine.
    fn sample(&mut self) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let (mut size, mut n) = (0, 0);
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut n, None) != PDH_MORE_DATA {
                return None;
            }
            self.buf.resize(size as usize / 8 + 1, 0);
            size = (self.buf.len() * 8) as u32;
            let items = self.buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut n, Some(items)) != 0 {
                return None;
            }
            let mut engines: HashMap<String, f64> = HashMap::new();
            for it in std::slice::from_raw_parts(items, n as usize) {
                let v = it.FmtValue.Anonymous.doubleValue;
                if it.FmtValue.CStatus > 1 || !v.is_finite() || it.szName.is_null() {
                    continue;
                }
                let Ok(name) = it.szName.to_string() else { continue };
                if let Some(k) = engine_3d(&name) {
                    *engines.entry(k.into()).or_default() += v;
                }
            }
            engines.into_values().reduce(f64::max).map(|v| (v / 100.0).clamp(0.0, 1.0) as f32)
        }
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}
/// "pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D" → "luid_0x0_0x1_phys_0_eng_0".
fn engine_3d(instance: &str) -> Option<&str> {
    let (id, kind) = instance.split_once("_engtype_")?;
    kind.starts_with("3D").then(|| id.find("luid_").map(|i| &id[i..]))?
}

// ---- processes ----

/// Leading part of SYSTEM_PROCESS_INFORMATION. Read this way, one call covers every process,
/// including those we may not open.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawProc {
    next: u32,
    threads: u32,
    private_ws: u64,
    hard_faults: u32,
    peak_threads: u32,
    cycles: u64,
    created: u64,
    user: u64,
    kernel: u64,
    name: UNICODE_STRING,
    priority: i32,
    pid: usize,
    parent: usize,
}
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, out: *mut core::ffi::c_void, len: u32, need: *mut u32) -> i32;
}

#[derive(Clone, Debug, Default)]
struct Snap {
    pid: u32,
    parent: u32,
    /// FILETIME; tells a reused pid apart.
    created: u64,
    /// 100 ns units.
    time: u64,
    mem: u64,
    name: String,
}

fn snapshot(buf: &mut Vec<u64>) -> Vec<Snap> {
    const PROCESSES: u32 = 5;
    const TOO_SMALL: i32 = 0xC0000004u32 as i32;
    if buf.is_empty() {
        buf.resize(64 << 10, 0);
    }
    let mut len = 0u32;
    for _ in 0..4 {
        let r = unsafe { NtQuerySystemInformation(PROCESSES, buf.as_mut_ptr() as _, (buf.len() * 8) as u32, &mut len) };
        if r == TOO_SMALL {
            buf.resize((len as usize / 8 + (8 << 10)).max(buf.len() * 2), 0);
            continue;
        }
        return if r >= 0 { unsafe { parse(buf.as_ptr() as *const u8, (len as usize).min(buf.len() * 8)) } } else { vec![] };
    }
    vec![]
}
unsafe fn parse(base: *const u8, len: usize) -> Vec<Snap> {
    let mut out = Vec::with_capacity(512);
    let mut at = 0;
    while at + size_of::<RawProc>() <= len {
        let p = unsafe { std::ptr::read_unaligned(base.add(at) as *const RawProc) };
        let (start, n) = (p.name.Buffer.0 as usize, p.name.Length as usize);
        let inside = start >= base as usize && start + n <= base as usize + len;
        let name = if n > 0 && inside { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p.name.Buffer.0, n / 2) }) } else { String::new() };
        if p.pid != 0 {
            out.push(Snap { pid: p.pid as u32, parent: p.parent as u32, created: p.created, time: p.user + p.kernel, mem: p.private_ws, name });
        }
        if p.next == 0 {
            break;
        }
        at += p.next as usize;
    }
    out
}

/// For each process, the index of its topmost ancestor running the same executable. This folds
/// a browser's helpers into one entry and keeps unrelated `node.exe`s apart.
fn roots(v: &[Snap]) -> Vec<usize> {
    let by: HashMap<u32, usize> = v.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    (0..v.len())
        .map(|i| {
            let mut r = i;
            for _ in 0..64 {
                let c = &v[r];
                match by.get(&c.parent) {
                    Some(&p) if p != r && v[p].name == c.name && v[p].created <= c.created => r = p,
                    _ => break,
                }
            }
            r
        })
        .collect()
}

#[derive(Default)]
struct Procs {
    buf: Vec<u64>,
    /// pid → (created, cpu time)
    last: HashMap<u32, (u64, u64)>,
    at: Option<Instant>,
    /// What we know about executables seen in the list, by (pid, created).
    seen: HashMap<(u32, u64), Known>,
    looks: HashMap<String, (String, Option<Image>)>,
    /// Groups last reported: pid → created
    shown: HashMap<u32, u64>,
}
#[derive(Clone)]
struct Known {
    name: String,
    icon: Option<Image>,
    can_end: bool,
}

impl Procs {
    fn sample(&mut self) -> Vec<Proc> {
        let v = snapshot(&mut self.buf);
        let now = Instant::now();
        let Some(before) = self.at.replace(now) else {
            self.last = v.iter().map(|p| (p.pid, (p.created, p.time))).collect();
            return vec![];
        };
        let cores = unsafe { GetActiveProcessorCount(0xFFFF) }.max(1);
        let span = (now - before).as_secs_f64() * 1e7 * cores as f64;
        let used = |p: &Snap| match self.last.get(&p.pid) {
            Some((c, t)) if *c == p.created => p.time.saturating_sub(*t),
            _ => p.time,
        };
        let mut groups: HashMap<usize, (u64, u64, u32)> = HashMap::new();
        for (p, r) in v.iter().zip(roots(&v)) {
            let g = groups.entry(r).or_default();
            *g = (g.0 + used(p), g.1 + p.mem, g.2 + 1);
        }
        let mut list: Vec<(usize, f32, u64, u32)> = groups.into_iter().map(|(r, (t, m, n))| (r, (t as f64 / span).clamp(0.0, 1.0) as f32, m, n)).collect();
        // Below what is displayed the order is decided by memory, so idle rows hold still.
        list.sort_by_key(|g| (std::cmp::Reverse((g.1 * 1000.0).round() as u32), std::cmp::Reverse(g.2), g.0));
        list.truncate(TOP);
        let out: Vec<Proc> = list
            .iter()
            .map(|&(r, cpu, mem, count)| {
                let p = &v[r];
                let k = self.know(p);
                Proc { pid: p.pid, name: k.name, cpu, mem_mb: mem as f32 / (1 << 20) as f32, count, icon: k.icon, can_end: k.can_end }
            })
            .collect();
        self.shown = list.iter().map(|g| (v[g.0].pid, v[g.0].created)).collect();
        self.last = v.iter().map(|p| (p.pid, (p.created, p.time))).collect();
        self.seen.retain(|k, _| self.last.get(&k.0).is_some_and(|l| l.0 == k.1));
        out
    }

    fn know(&mut self, p: &Snap) -> Known {
        if let Some(k) = self.seen.get(&(p.pid, p.created)) {
            return k.clone();
        }
        let stem = p.name.strip_suffix(".exe").or(p.name.strip_suffix(".EXE")).unwrap_or(&p.name).to_string();
        let (name, icon) = match image_path(p.pid) {
            Some(path) => self.looks.entry(path.clone()).or_insert_with(|| (description(&path).unwrap_or(stem), exe_icon(&path))).clone(),
            None => (stem, None),
        };
        let k = Known { name, icon, can_end: p.open_for_end().is_some() };
        self.seen.insert((p.pid, p.created), k.clone());
        k
    }

    fn end(&mut self, pid: u32) -> bool {
        let Some(&created) = self.shown.get(&pid) else { return false };
        let v = snapshot(&mut self.buf);
        let Some(root) = v.iter().position(|p| p.pid == pid && p.created == created) else { return true };
        let Some(main) = v[root].open_for_end() else { return false };
        // Open everything first: a handle pins the process, so a reused pid cannot be hit.
        let children: Vec<Process> = roots(&v).into_iter().enumerate().filter(|&(i, r)| i != root && r == root).filter_map(|(i, _)| v[i].open_for_end()).collect();
        main.end();
        for p in children {
            p.end();
        }
        true
    }
}

struct Process(HANDLE);
impl Process {
    fn end(self) {
        if let Err(e) = unsafe { TerminateProcess(self.0, 1) } {
            crate::log!("end process: {e}");
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Parts of the session that Windows or this bar cannot do without.
const KEEP: [&str; 20] = [
    "system",
    "registry",
    "secure system",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "ctfmon.exe",
    "audiodg.exe",
    "logonui.exe",
    "explorer.exe",
    "applicationframehost.exe",
];

/// A process instance, even if its pid is reused while a menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pid: u32,
    created: u64,
}

pub(super) fn process_created(h: HANDLE) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) = Default::default();
    unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.ok()?;
    Some(ft(c))
}

impl Task {
    pub(super) const DEMO: Self = Self { pid: 0, created: 0 };

    pub(super) fn new(pid: u32, created: u64, name: &str) -> Option<Self> {
        if pid == 0 || pid == std::process::id() || name.is_empty() || KEEP.iter().any(|k| k.eq_ignore_ascii_case(name)) {
            return None;
        }
        Some(Self { pid, created })
    }

    fn open(self) -> Option<Process> {
        let session = |pid| {
            let mut s = 0;
            unsafe { ProcessIdToSessionId(pid, &mut s) }.ok().map(|_| s)
        };
        let h = Process(unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, self.pid) }.ok()?);
        if process_created(h.0)? != self.created || session(self.pid)? != session(std::process::id())? {
            return None;
        }
        let mut critical = BOOL(1);
        unsafe { IsProcessCritical(h.0, &mut critical) }.ok()?;
        (!critical.as_bool()).then_some(h)
    }

    pub(super) fn end(self) {
        match self.open() {
            Some(p) => p.end(),
            None => crate::log!("end process: cannot end pid {}", self.pid),
        }
    }
}

impl Snap {
    fn open_for_end(&self) -> Option<Process> {
        Task::new(self.pid, self.created, &self.name)?.open()
    }
}

fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = Process(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut b = vec![0u16; 1024];
        let mut n = b.len() as u32;
        QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}

/// "Visual Studio Code" for Code.exe.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    unsafe {
        let n = GetFileVersionInfoSizeW(&path, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u32; n as usize / 4 + 1];
        GetFileVersionInfoW(&path, None, n, b.as_mut_ptr() as _).ok()?;
        let query = |key: &str| {
            let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(b.as_ptr() as _, &HSTRING::from(key), &mut p, &mut n).as_bool() && !p.is_null() && n > 0).then_some((p as *const u16, n as usize))
        };
        let (t, n) = query("\\VarFileInfo\\Translation")?;
        if n < 4 {
            return None;
        }
        let (v, n) = query(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", *t, *t.add(1)))?;
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(v, n));
        let s = s.trim_end_matches('\0').trim().trim_end_matches(".exe").trim();
        (!s.is_empty()).then(|| s.to_string())
    }
}

fn exe_icon(path: &str) -> Option<Image> {
    unsafe {
        let mut h = HICON::default();
        SHDefExtractIconW(&HSTRING::from(path), 0, 0, Some(&mut h), None, 48).ok().ok()?;
        if h.is_invalid() {
            return None;
        }
        let img = icon_image(h);
        let _ = DestroyIcon(h);
        img
    }
}
fn icon_image(h: HICON) -> Option<Image> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(h, &mut i).ok()?;
        let color = pixels(i.hbmColor);
        let mask = pixels(i.hbmMask);
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        let (w, h, mut px) = color?;
        // Old icons carry no alpha; their mask is black where the icon is opaque.
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            let m = mask.filter(|m| m.0 == w && m.1 >= h).map(|m| m.2);
            for (k, p) in px.chunks_exact_mut(4).enumerate() {
                p[3] = if m.as_ref().is_some_and(|m| m[k * 4] != 0) { 0 } else { 255 };
            }
        }
        Some(Image::from_rgba(w, h, px))
    }
}
/// RGBA, top row first.
unsafe fn pixels(b: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    if b.is_invalid() {
        return None;
    }
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as _)) == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight);
        let mut px = vec![0u8; (w * h * 4) as usize];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some((w as u32, h as u32, px))
    }
}

// ---- sample data ----

/// Wandering load around `mid`.
fn wave(i: usize, mid: f32, amp: f32, speed: f32) -> f32 {
    let t = i as f32 * speed;
    (mid + amp * (t.sin() * 0.55 + (t * 2.3 + 1.0).sin() * 0.3 + (t * 5.1).sin() * 0.15)).clamp(0.0, 1.0)
}

/// `HISTORY` samples of `wave` that end on `last`.
fn wave_to(last: f32, mid: f32, amp: f32, speed: f32) -> impl Iterator<Item = f32> {
    let n = HISTORY - 1;
    let d = last - wave(n, mid, amp, speed);
    (0..=n).map(move |i| (wave(i, mid, amp, speed) + d * (i as f32 / n as f32).powi(3)).clamp(0.0, 1.0))
}

pub fn demo() -> Sys {
    let apps: [(&str, f32, f32, u32, [u8; 3]); 8] = [
        ("Visual Studio Code", 0.081, 1840.0, 14, [30, 130, 220]),
        ("Discord", 0.034, 720.0, 6, [88, 101, 242]),
        ("Spotify", 0.021, 410.0, 5, [30, 215, 96]),
        ("Microsoft Edge", 0.018, 1290.0, 23, [36, 150, 200]),
        ("Desktop Window Manager", 0.012, 160.0, 1, [120, 130, 145]),
        ("Terminal", 0.004, 96.0, 2, [60, 60, 66]),
        ("System", 0.003, 2.1, 1, [0, 0, 0]),
        ("Node.js JavaScript Runtime", 0.001, 212.0, 1, [90, 160, 80]),
    ];
    Sys {
        cpu: 0.39,
        cpu_hist: wave_to(0.39, 0.38, 0.10, 0.31).collect(),
        ram: 0.85,
        ram_hist: wave_to(0.85, 0.83, 0.03, 0.08).collect(),
        ram_used_gb: 27.0,
        ram_total_gb: 32.0,
        tick: 60,
        gpu: Some(0.22),
        gpu_hist: wave_to(0.22, 0.26, 0.24, 0.22).collect(),
        disks: vec![Disk { name: "C:".into(), used_gb: 611.0, total_gb: 953.0 }, Disk { name: "D:".into(), used_gb: 1712.0, total_gb: 1863.0 }],
        net_down: 2.4e6,
        net_up: 3.1e5,
        net_hist: wave_to(0.46, 0.35, 0.5, 0.27).map(|v| 5.2e6 * v as f64).collect(),
        net_up_hist: wave_to(0.22, 0.3, 0.3, 0.35).map(|v| 1.4e6 * v as f64).collect(),
        detail_tick: 60,
        top: apps
            .iter()
            .enumerate()
            .map(|(i, p)| Proc {
                pid: 100 + i as u32,
                name: p.0.into(),
                cpu: p.1,
                mem_mb: p.2,
                count: p.3,
                icon: (p.4 != [0; 3]).then(|| super::apps::demo_icon(p.4)),
                can_end: !matches!(i, 4 | 6),
            })
            .collect(),
        uptime_s: 93_600,
        battery: Some(Battery { percent: 84, charging: false, saver: false, secs_left: Some(13_800), plugged: false }),
    }
}

/// Advances the sample data by one step, for the simulator.
pub fn demo_step(q: &mut Sys, cpu: f32) {
    q.tick += 1;
    q.detail_tick += 1;
    let i = q.tick as usize;
    q.cpu = cpu;
    push(&mut q.cpu_hist, cpu);
    q.ram = wave(i, 0.83, 0.03, 0.08);
    q.ram_used_gb = q.ram * q.ram_total_gb;
    push(&mut q.ram_hist, q.ram);
    let g = wave(i, 0.26, 0.24, 0.22);
    q.gpu = q.gpu.map(|_| g);
    push(&mut q.gpu_hist, g);
    (q.net_down, q.net_up) = (5.2e6 * wave(i, 0.35, 0.5, 0.27) as f64, 1.4e6 * wave(i, 0.3, 0.3, 0.35) as f64);
    push(&mut q.net_hist, q.net_down);
    push(&mut q.net_up_hist, q.net_up);
    for (k, p) in q.top.iter_mut().enumerate() {
        p.cpu = 0.09 * wave(i * 3 + k * 17, 0.35, 0.6, 0.9);
    }
    q.top.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn battery_states() {
        let p = |ac, flag, pct, left| SYSTEM_POWER_STATUS {
            ACLineStatus: ac,
            BatteryFlag: flag,
            BatteryLifePercent: pct,
            SystemStatusFlag: 0,
            BatteryLifeTime: left,
            BatteryFullLifeTime: u32::MAX,
        };
        assert_eq!(parse_battery(&p(1, 128, 255, u32::MAX)), None);
        assert_eq!(parse_battery(&p(255, 255, 255, u32::MAX)), None);
        let b = parse_battery(&p(0, 1, 84, 13_800)).unwrap();
        assert_eq!((b.percent, b.charging, b.plugged, b.secs_left), (84, false, false, Some(13_800)));
        let b = parse_battery(&p(1, 8 | 1, 90, u32::MAX)).unwrap();
        assert!(b.charging && b.plugged && b.secs_left.is_none());
        let full = parse_battery(&p(1, 1, 100, u32::MAX)).unwrap();
        assert!(!full.charging && full.plugged);
    }

    #[test]
    fn gpu_instances() {
        let a = "pid_1234_luid_0x00000000_0x0000D1C5_phys_0_eng_0_engtype_3D";
        assert_eq!(engine_3d(a), Some("luid_0x00000000_0x0000D1C5_phys_0_eng_0"));
        assert_eq!(engine_3d("pid_1_luid_0x0_0x1_phys_0_eng_3_engtype_VideoDecode"), None);
        assert_eq!(engine_3d("garbage"), None);
    }

    #[test]
    fn network_rates() {
        let old = HashMap::from([(1, (1000, 500)), (2, (9000, 9000))]);
        let new = HashMap::from([(1, (3000, 700)), (2, (10, 10)), (3, (1 << 40, 1 << 40))]);
        assert_eq!(rates(&old, &new, 2.0), (1000.0, 100.0));
        assert_eq!(rates(&old, &new, 0.0), (0.0, 0.0));
    }

    #[test]
    fn end_task_excludes_session_processes_and_self() {
        for name in ["", "Explorer.EXE", "ApplicationFrameHost.exe", "winlogon.exe"] {
            assert!(Task::new(101, 1, name).is_none());
        }
        assert!(Task::new(0, 1, "app.exe").is_none());
        assert!(Task::new(std::process::id(), 1, "app.exe").is_none());
    }

    #[test]
    fn groups_by_executable_tree() {
        let p = |pid, parent, created, name: &str| Snap { pid, parent, created, name: name.into(), ..Default::default() };
        let v = [
            p(10, 1, 5, "web.exe"),
            p(11, 10, 6, "web.exe"),
            p(12, 11, 7, "web.exe"),
            p(20, 2, 5, "node.exe"),
            p(21, 3, 6, "node.exe"),
            // Parent pid was reused by a younger process of the same name.
            p(30, 31, 5, "tool.exe"),
            p(31, 1, 9, "tool.exe"),
            p(40, 10, 9, "helper.exe"),
        ];
        assert_eq!(roots(&v), [0, 0, 0, 3, 4, 5, 6, 7]);
    }

    /// Reads the machine once and prints counts only.
    #[test]
    #[ignore]
    fn live() {
        let mut cpu = Cpu::default();
        cpu.sample();
        let t = Instant::now();
        for _ in 0..1000 {
            std::hint::black_box((cpu.sample(), memory(), battery()));
        }
        println!("base sample {:?}", t.elapsed() / 1000);
        let t = Instant::now();
        let mut d = Detail::new();
        println!("open {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(800));
        let c = cpu.sample();
        let t = Instant::now();
        let top = d.procs.sample();
        let first = t.elapsed();
        println!("cpu {c:.3}, listed sum {:.3}, memory {:?}, battery {}", top.iter().map(|p| p.cpu).sum::<f32>(), memory(), battery().is_some());
        println!(
            "top {}, icons {}, endable {}, grouped {}",
            top.len(),
            top.iter().filter(|p| p.icon.is_some()).count(),
            top.iter().filter(|p| p.can_end).count(),
            top.iter().map(|p| p.count).sum::<u32>()
        );
        let t = Instant::now();
        let gpu = d.gpu.as_mut().and_then(Gpu::sample);
        println!("gpu {gpu:?} in {:?}", t.elapsed());
        let t = Instant::now();
        let net = d.net.sample();
        println!("net {net:?} in {:?}, adapters {}", t.elapsed(), d.net.last.len());
        println!("disks {}", disks().len());
        let t = Instant::now();
        d.procs.sample();
        println!("processes {}, first {first:?}, then {:?}", d.procs.last.len(), t.elapsed());
        for _ in 0..4 {
            let t = Instant::now();
            let n = snapshot(&mut d.procs.buf).len();
            let a = t.elapsed();
            std::thread::sleep(Duration::from_millis(500));
            let t = Instant::now();
            d.procs.sample();
            println!("snapshot {n} {a:?}, sample {:?}", t.elapsed());
        }
        assert!(top.len() == TOP && memory().0 > 0.0 && !disks().is_empty());
    }

    /// Starts a process tree of its own and ends it through the same path as the panel.
    #[test]
    #[ignore]
    fn ends_own_child() {
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("cmd").args(["/c", "cmd /c ping -n 60 127.0.0.1 >nul"]).creation_flags(0x0800_0000).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(400));
        let mut p = Procs::default();
        let v = snapshot(&mut p.buf);
        let me = v.iter().find(|s| s.pid == child.id()).unwrap().clone();
        assert!(me.open_for_end().is_some());
        assert!(Task { pid: me.pid, created: me.created + 1 }.open().is_none(), "stale task");
        assert!(!p.end(me.pid), "only listed processes can be ended");
        p.shown.insert(me.pid, me.created + 1);
        assert!(p.end(me.pid) && child.try_wait().unwrap().is_none(), "a reused pid is left alone");
        p.shown.insert(me.pid, me.created);
        let tree: HashSet<u32> = v.iter().filter(|s| s.parent == me.pid && s.name == me.name).map(|s| s.pid).collect();
        assert!(p.end(me.pid));
        std::thread::sleep(Duration::from_millis(200));
        assert!(child.try_wait().unwrap().is_some());
        let after = snapshot(&mut p.buf);
        assert!(!after.iter().any(|s| tree.contains(&s.pid)));
        // `ping` runs another executable, so it is not part of the group; stop it by id.
        for s in after.iter().filter(|s| tree.contains(&s.parent) && s.name.eq_ignore_ascii_case("ping.exe")) {
            if let Some(h) = s.open_for_end() {
                h.end();
            }
        }
    }
}
