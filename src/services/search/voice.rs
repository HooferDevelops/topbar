//! Voice input: Windows speech recognition, or Win+H typing into the focused field.
use crate::bus;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::SpeechRecognition::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::Result;

/// Session number; a new one or a stop makes the old one ignore its results.
static SESSION: AtomicU64 = AtomicU64::new(0);
type Cancel = Box<dyn Fn() + Send>;
static CANCEL: Mutex<Option<Cancel>> = Mutex::new(None);

fn current(n: u64) -> bool {
    SESSION.load(Ordering::Acquire) == n
}
fn hold(c: Option<Cancel>) -> Option<Cancel> {
    let mut g = CANCEL.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut *g, c)
}
fn show(on: bool) {
    bus::post(move |s| s.search.listening = on);
}

pub fn stop() {
    SESSION.fetch_add(1, Ordering::AcqRel);
    if let Some(cancel) = hold(None) {
        cancel();
    }
    show(false);
}

pub fn listen() {
    stop();
    let n = SESSION.load(Ordering::Acquire);
    show(true);
    crate::services::spawn("voice", move || {
        let r = recognise(n);
        if !current(n) {
            return;
        }
        hold(None);
        show(false);
        match r {
            Ok(Some(t)) => bus::post(move |s| s.search.heard = Some(t)),
            Ok(None) => {}
            Err(e) => {
                // Usually speech recognition is off in the privacy settings.
                crate::log!("speech recognition: {:x}", e.code().0);
                windows_typing();
            }
        }
    });
}

fn recognise(n: u64) -> Result<Option<String>> {
    let r = SpeechRecognizer::new()?;
    let out = (|| {
        let t = r.Timeouts()?;
        let secs = |s: i64| TimeSpan { Duration: s * 10_000_000 };
        t.SetInitialSilenceTimeout(secs(6))?;
        t.SetEndSilenceTimeout(secs(1))?;
        let topic = SpeechRecognitionTopicConstraint::Create(SpeechRecognitionScenario::WebSearch, &"search".into())?;
        r.Constraints()?.Append(&topic)?;
        if r.CompileConstraintsAsync()?.join()?.Status()? != SpeechRecognitionResultStatus::Success {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
        }
        r.HypothesisGenerated(&TypedEventHandler::new(move |_, a: windows::core::Ref<SpeechRecognitionHypothesisGeneratedEventArgs>| {
            if let Some(a) = a.as_ref()
                && current(n)
            {
                let t = a.Hypothesis()?.Text()?.to_string();
                bus::post(move |s| s.search.heard = Some(t));
            }
            Ok(())
        }))?;
        if !current(n) {
            return Ok(None);
        }
        let op = r.RecognizeAsync()?;
        let c = op.clone();
        hold(Some(Box::new(move || {
            let _ = c.Cancel();
        })));
        if !current(n) {
            let _ = op.Cancel();
        }
        let a = op.join()?;
        match a.Status()? {
            SpeechRecognitionResultStatus::Success => {
                let t = a.Text()?.to_string();
                Ok(Some(t.trim_end_matches('.').to_string()).filter(|t| !t.is_empty()))
            }
            SpeechRecognitionResultStatus::MicrophoneUnavailable | SpeechRecognitionResultStatus::NetworkFailure => {
                Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_ACCESSDENIED))
            }
            _ => Ok(None),
        }
    })();
    let _ = r.Close();
    out
}

/// Opens the voice typing panel, which types into the focused field.
fn windows_typing() {
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() } },
    };
    std::thread::sleep(Duration::from_millis(30));
    unsafe { SendInput(&[key(VK_LWIN, false), key(VK_H, false), key(VK_H, true), key(VK_LWIN, true)], size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compiles the constraints only; the microphone stays closed.
    #[test]
    #[ignore = "reads this machine"]
    fn live_available() {
        let r = SpeechRecognizer::new().and_then(|r| {
            r.Constraints()?.Append(&SpeechRecognitionTopicConstraint::Create(SpeechRecognitionScenario::WebSearch, &"search".into())?)?;
            let s = r.CompileConstraintsAsync()?.join()?.Status()?;
            r.Close()?;
            Ok(s)
        });
        println!("{:?}", r.map_err(|e| e.code()));
    }
}
