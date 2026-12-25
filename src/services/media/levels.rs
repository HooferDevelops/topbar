//! Output levels for the visualiser: loopback capture of the default speakers, split into bands.
//! Runs only while something plays and the bars are on screen.
use crate::bus;
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::Thread;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{Error, Result};

const BANDS: usize = 5;
const TICK: Duration = Duration::from_millis(33);
/// Without a call to `want` for this long, the bars count as hidden.
const HIDDEN: Duration = Duration::from_millis(1200);

static PLAYING: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);
static THREAD: OnceLock<Thread> = OnceLock::new();

/// The bars call this on every frame they are drawn.
pub fn want() {
    if !WANTED.swap(true, Relaxed) {
        wake();
    }
}
pub fn set_playing(on: bool) {
    if PLAYING.swap(on, Relaxed) != on && on {
        wake();
    }
}
fn wake() {
    if let Some(t) = THREAD.get() {
        t.unpark();
    }
}

pub fn start() {
    crate::services::spawn("levels", || {
        let _ = THREAD.set(std::thread::current());
        loop {
            while !(PLAYING.load(Relaxed) && WANTED.load(Relaxed)) {
                std::thread::park();
            }
            listen();
            bus::post(|s| s.media.bands = [0.0; BANDS]);
        }
    });
}

fn listen() {
    let mut meter = Meter::new(48_000.0);
    let mut tap: Option<Tap> = None;
    let mut mono = vec![];
    let (began, mut last) = (Instant::now(), Instant::now());
    let mut retry = began;
    let mut device = began;
    let mut asked = began;
    let mut shown = [0.0f32; BANDS];
    while PLAYING.load(Relaxed) {
        let now = Instant::now();
        if now - asked > HIDDEN {
            if !WANTED.swap(false, Relaxed) {
                return;
            }
            asked = now;
        }
        if now - device > Duration::from_secs(1) {
            device = now;
            if tap.as_ref().is_some_and(|t| !t.is_default()) {
                tap = None;
                retry = now;
            }
        }
        if tap.is_none() && now >= retry {
            tap = Tap::open().ok();
            retry = now + Duration::from_secs(5);
            if let Some(t) = &tap {
                meter.set_rate(t.format.rate);
            }
        }
        let dt = (now - last).as_secs_f32().min(0.25);
        last = now;
        mono.clear();
        if tap.as_mut().is_some_and(|t| t.read(&mut mono).is_err()) {
            tap = None;
        }
        // Loopback delivers nothing while nothing sounds.
        if mono.is_empty() {
            mono.resize((meter.rate * dt) as usize, 0.0);
        }
        meter.push(&mono);
        let bands = meter.step(dt, (now - began).as_secs_f32(), tap.is_none());
        if bands.iter().zip(shown).any(|(a, b)| (a - b).abs() > 0.008) {
            shown = bands;
            bus::post(move |s| s.media.bands = bands);
        }
        std::thread::sleep(TICK.saturating_sub(now.elapsed()));
    }
}

// ---- capture ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sample {
    F32,
    F64,
    I16,
    I24,
    I32,
    U8,
}

#[derive(Clone, Copy, Debug)]
struct Format {
    rate: f32,
    channels: usize,
    sample: Sample,
}

impl Format {
    /// # Safety
    /// `p` must point to a WAVEFORMATEX followed by `cbSize` more bytes.
    unsafe fn read(p: *const WAVEFORMATEX) -> Option<Format> {
        let f = unsafe { p.read_unaligned() };
        let (tag, bits) = (f.wFormatTag as u32, f.wBitsPerSample);
        let float = if tag == WAVE_FORMAT_EXTENSIBLE && f.cbSize >= 22 {
            let sub = unsafe { std::ptr::addr_of!((*(p as *const WAVEFORMATEXTENSIBLE)).SubFormat).read_unaligned() };
            match sub {
                KSDATAFORMAT_SUBTYPE_IEEE_FLOAT => true,
                KSDATAFORMAT_SUBTYPE_PCM => false,
                _ => return None,
            }
        } else {
            match tag {
                WAVE_FORMAT_IEEE_FLOAT => true,
                WAVE_FORMAT_PCM => false,
                _ => return None,
            }
        };
        let sample = match (float, bits) {
            (true, 32) => Sample::F32,
            (true, 64) => Sample::F64,
            (false, 8) => Sample::U8,
            (false, 16) => Sample::I16,
            (false, 24) => Sample::I24,
            (false, 32) => Sample::I32,
            _ => return None,
        };
        (f.nSamplesPerSec >= 8000 && f.nChannels > 0).then_some(Format { rate: f.nSamplesPerSec as f32, channels: f.nChannels as usize, sample })
    }
    fn frame(&self) -> usize {
        self.channels
            * match self.sample {
                Sample::U8 => 1,
                Sample::I16 => 2,
                Sample::I24 => 3,
                Sample::F32 | Sample::I32 => 4,
                Sample::F64 => 8,
            }
    }
    /// Appends the mean of all channels.
    fn mix(&self, bytes: &[u8], out: &mut Vec<f32>) {
        let k = 1.0 / self.channels as f32;
        let size = self.frame() / self.channels;
        for frame in bytes.chunks_exact(self.frame()) {
            let sum: f32 = frame
                .chunks_exact(size)
                .map(|b| match self.sample {
                    Sample::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    Sample::F64 => f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32,
                    Sample::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32_768.0,
                    Sample::I24 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
                    Sample::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
                    Sample::U8 => (b[0] as f32 - 128.0) / 128.0,
                })
                .sum();
            out.push(if sum.is_finite() { sum * k } else { 0.0 });
        }
    }
}

struct Tap {
    all: IMMDeviceEnumerator,
    id: String,
    client: IAudioClient,
    capture: IAudioCaptureClient,
    format: Format,
}

fn default_device(all: &IMMDeviceEnumerator) -> Result<(IMMDevice, String)> {
    unsafe {
        let d = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let p = d.GetId()?;
        let id = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok((d, id))
    }
}

impl Tap {
    fn open() -> Result<Tap> {
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let (dev, id) = default_device(&all)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let wf = client.GetMixFormat()?;
            let format = Format::read(wf);
            // 200 ms of buffer.
            let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, wf, None);
            CoTaskMemFree(Some(wf as _));
            r?;
            let format = format.ok_or_else(|| Error::from(AUDCLNT_E_UNSUPPORTED_FORMAT))?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Tap { all, id, client, capture, format })
        }
    }
    fn is_default(&self) -> bool {
        default_device(&self.all).is_ok_and(|d| d.1 == self.id)
    }
    /// Appends everything captured since the last call.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.resize(out.len() + n, 0.0);
                } else {
                    self.format.mix(std::slice::from_raw_parts(data, n * self.format.frame()), out);
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

// ---- analysis ----

/// Band edges in Hz.
const EDGES: [f32; BANDS + 1] = [40.0, 130.0, 400.0, 1200.0, 3600.0, 12_000.0];
/// Shown range below each band's recent peak, dB.
const RANGE: f32 = 26.0;
/// Signals below this count as silence, dB.
const FLOOR: f32 = -62.0;

struct Meter {
    rate: f32,
    /// The newest samples, oldest first; a power of two.
    buf: Vec<f32>,
    window: Vec<f32>,
    peaks: [f32; BANDS],
    out: [f32; BANDS],
    quiet: f32,
    /// Share of the synthetic motion, 0..1.
    fake: f32,
}

impl Meter {
    fn new(rate: f32) -> Meter {
        let mut m = Meter { rate: 0.0, buf: vec![], window: vec![], peaks: [-30.0; BANDS], out: [0.0; BANDS], quiet: 0.0, fake: 0.0 };
        m.set_rate(rate);
        m
    }
    fn set_rate(&mut self, rate: f32) {
        let n = ((rate * 0.03) as usize).next_power_of_two().clamp(256, 8192);
        self.rate = rate;
        self.buf = vec![0.0; n];
        self.window = (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect();
    }
    fn push(&mut self, s: &[f32]) {
        let n = self.buf.len();
        let s = &s[s.len().saturating_sub(n)..];
        self.buf.copy_within(s.len().., 0);
        self.buf[n - s.len()..].copy_from_slice(s);
    }
    /// Power per band in dB relative to a full-scale sine.
    fn spectrum(&self) -> [f32; BANDS] {
        let n = self.buf.len();
        let mut re: Vec<f32> = self.buf.iter().zip(&self.window).map(|(a, w)| a * w).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let hz = self.rate / n as f32;
        // A full-scale sine peaks at n/4 after the window and spreads over 1.5 bins.
        let k = 16.0 / (n as f32 * n as f32) / 1.5;
        std::array::from_fn(|b| {
            let lo = ((EDGES[b] / hz).round() as usize).max(1);
            let hi = ((EDGES[b + 1] / hz).round() as usize).clamp(lo + 1, n / 2);
            let p: f32 = (lo.min(hi - 1)..hi).map(|i| re[i] * re[i] + im[i] * im[i]).sum();
            10.0 * (p * k + 1e-12).log10()
        })
    }
    /// Advances by `dt` and returns the smoothed levels.
    fn step(&mut self, dt: f32, time: f32, no_source: bool) -> [f32; BANDS] {
        let db = self.spectrum();
        let loudest = db.iter().copied().fold(-200.0, f32::max);
        self.quiet = if loudest < FLOOR - 10.0 { self.quiet + dt } else { 0.0 };
        // Playing without a sound on this device, such as casting, still gets some life.
        let fake = if no_source || self.quiet > 3.0 { 1.0 } else { 0.0 };
        self.fake += (fake - self.fake) * (1.0 - (-dt * if fake > self.fake { 1.5 } else { 12.0 }).exp());
        let top = self.peaks.iter().copied().fold(FLOOR, f32::max);
        for i in 0..BANDS {
            // Each band is scaled by its own recent peak, but quiet ones are not blown up.
            self.peaks[i] = db[i].max(self.peaks[i] - 3.5 * dt).max(top - 20.0).max(FLOOR + RANGE * 0.5);
            let real = ((db[i] - self.peaks[i] + RANGE) / RANGE).clamp(0.0, 1.0).powf(1.4);
            let v = real * (1.0 - self.fake) + drift(i, time) * self.fake;
            let speed = if v > self.out[i] { 28.0 } else { 9.0 };
            self.out[i] += (v - self.out[i]) * (1.0 - (-dt * speed).exp());
            if self.out[i] < 0.004 {
                self.out[i] = 0.0;
            }
        }
        self.out
    }
}

/// Slow made-up motion for band `i`.
fn drift(i: usize, t: f32) -> f32 {
    let k = i as f32;
    let a = (t * (2.1 + k * 0.37) + k * 1.9).sin();
    let b = (t * (3.3 - k * 0.29) + k * 4.1).sin();
    0.42 + 0.17 * a + 0.13 * b
}

/// In-place radix-2 FFT; the length must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let (sr, si) = ((PI / half as f32).cos(), -(PI / half as f32).sin());
        for start in (0..n).step_by(half * 2) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for a in start..start + half {
                let b = a + half;
                let (tr, ti) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                (wr, wi) = (wr * sr - wi * si, wr * si + wi * sr);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, amp: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (TAU * hz * i as f32 / rate).sin()).collect()
    }

    #[test]
    fn a_tone_lights_its_band() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for (b, hz) in [70.0, 230.0, 700.0, 2100.0, 6500.0].into_iter().enumerate() {
                let mut m = Meter::new(rate);
                m.push(&tone(hz, 0.5, rate, 9000));
                let db = m.spectrum();
                let best = (0..BANDS).max_by(|x, y| db[*x].total_cmp(&db[*y])).unwrap();
                assert_eq!(best, b, "{hz} Hz at {rate}: {db:?}");
                assert!((db[b] + 6.0).abs() < 1.5, "{hz} Hz at {rate}: {db:?}");
            }
        }
    }

    #[test]
    fn levels_rise_fall_and_fall_back() {
        let mut m = Meter::new(48_000.0);
        let dt = 0.033;
        for i in 0..30 {
            // 24 whole cycles, so the pieces join without a click.
            m.push(&tone(720.0, 0.3, 48_000.0, 1600));
            m.step(dt, i as f32 * dt, false);
        }
        assert!(m.out[2] > 0.8 && m.out[4] < 0.2, "{:?}", m.out);
        for i in 0..60 {
            m.push(&[0.0; 1600]);
            m.step(dt, i as f32 * dt, false);
        }
        assert!(m.out.iter().all(|v| *v < 0.02), "{:?}", m.out);
        for i in 0..90 {
            m.push(&[0.0; 1600]);
            m.step(dt, i as f32 * dt, false);
        }
        assert!(m.out.iter().any(|v| *v > 0.15), "{:?}", m.out);
        assert!((0..2000).all(|i| (0..BANDS).all(|b| (0.05..0.8).contains(&drift(b, i as f32 * 0.05)))));
    }

    #[test]
    fn mixes_every_format() {
        let mix = |sample, channels, bytes: &[u8]| {
            let mut out = vec![];
            Format { rate: 48_000.0, channels, sample }.mix(bytes, &mut out);
            out
        };
        assert_eq!(mix(Sample::F32, 2, &[0.5f32.to_le_bytes(), (-0.25f32).to_le_bytes()].concat()), [0.125]);
        assert_eq!(mix(Sample::F32, 1, &f32::NAN.to_le_bytes()), [0.0]);
        assert_eq!(mix(Sample::F64, 1, &0.5f64.to_le_bytes()), [0.5]);
        assert_eq!(mix(Sample::I16, 2, &[(-16384i16).to_le_bytes(), 0i16.to_le_bytes()].concat()), [-0.25]);
        assert_eq!(mix(Sample::I24, 1, &[0, 0, 0xC0, 0, 0, 0x40]), [-0.5, 0.5]);
        assert_eq!(mix(Sample::I32, 1, &(1i32 << 30).to_le_bytes()), [0.5]);
        assert_eq!(mix(Sample::U8, 1, &[128, 192, 0]), [0.0, 0.5, -1.0]);
    }

    /// Listens to the running system for a second; prints numbers only.
    #[test]
    #[ignore]
    fn live_levels() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let mut tap = Tap::open().unwrap();
        println!("{:?}, default {}", tap.format, tap.is_default());
        let mut m = Meter::new(tap.format.rate);
        let (mut total, mut busy) = (0, Duration::ZERO);
        for i in 0..60 {
            std::thread::sleep(TICK);
            let t = Instant::now();
            let mut mono = vec![];
            tap.read(&mut mono).unwrap();
            total += mono.len();
            m.push(&mono);
            let b = m.step(0.033, i as f32 * 0.033, false);
            busy += t.elapsed();
            if i % 10 == 9 {
                println!("{b:.2?}  db {:.0?}", m.spectrum());
            }
        }
        println!("{total} frames, {:?} per tick", busy / 60);
    }
}
