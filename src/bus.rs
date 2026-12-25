//! Background threads hand state changes to the UI thread as closures.
use crate::state::State;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub type Update = Box<dyn FnOnce(&mut State) + Send>;
pub const WM_WAKE: u32 = WM_APP + 1;

static TX: OnceLock<Sender<Update>> = OnceLock::new();
static HWND_WAKE: AtomicIsize = AtomicIsize::new(0);

pub fn init() -> Receiver<Update> {
    let (tx, rx) = channel();
    let _ = TX.set(tx);
    rx
}
pub fn set_window(h: HWND) {
    HWND_WAKE.store(h.0 as isize, Ordering::Release);
}
/// Runs `f` on the UI thread and redraws. No-op outside the running app.
pub fn post(f: impl FnOnce(&mut State) + Send + 'static) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Box::new(f));
        wake();
    }
}
/// The capture worker can have a frame to copy without needing a repaint.
pub fn wake() {
    let h = HWND_WAKE.load(Ordering::Acquire);
    if h != 0 {
        let _ = unsafe { PostMessageW(Some(HWND(h as _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
    }
}

thread_local! {
    static SENT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
/// Commands sent from this thread so far. Tells the bar whether a pill acted on a click.
pub fn sent() -> u32 {
    SENT.get()
}

/// Command channel into a service thread: `static CH: Chan<MyCmd> = Chan::new();`
/// The service calls `CH.open()` once; anyone may `CH.send(..)`, which is a no-op until then.
pub struct Chan<T: 'static>(OnceLock<Sender<T>>);

impl<T: Send> Chan<T> {
    pub const fn new() -> Self {
        Chan(OnceLock::new())
    }
    pub fn open(&self) -> Receiver<T> {
        let (tx, rx) = channel();
        let _ = self.0.set(tx);
        rx
    }
    pub fn send(&self, v: T) {
        SENT.set(SENT.get().wrapping_add(1));
        if let Some(tx) = self.0.get() {
            let _ = tx.send(v);
        }
    }
}
