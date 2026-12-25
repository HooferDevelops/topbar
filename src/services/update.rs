//! Only the real bar starts this worker. Neither the feed nor its trust key is a runtime setting.
mod install;
#[cfg(test)]
mod tests;

use crate::{bus, config};
use anyhow::{Context, Result, anyhow, ensure};
use ring::{digest, signature};
use serde::Deserialize;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

const TARGET: &str = "topbar-windows-x86_64-v1";
const INTERVAL: Duration = Duration::from_secs(6 * 3600);
const MAX_SIZE: u64 = 64 * 1024 * 1024;
const MAX_AGE: i64 = 90 * 86400;

#[derive(Default, PartialEq)]
pub enum Status {
    #[default]
    Unavailable,
    Idle,
    Checking,
    Current,
    Ready(String),
    Failed,
}

pub fn demo() -> Status {
    Status::Ready("0.2.0".into())
}

pub enum Command {
    Check,
    Settings,
}

pub static CMD: bus::Chan<Command> = bus::Chan::new();

struct Feed {
    host: &'static str,
    key: [u8; 32],
}

fn feed() -> Result<Option<Feed>> {
    let (host, key) = match (option_env!("TOPBAR_UPDATE_HOST"), option_env!("TOPBAR_UPDATE_KEY")) {
        (None, None) | (Some(""), Some("")) => return Ok(None),
        (Some(host), Some(key)) => (host, key),
        _ => return Err(anyhow!("incomplete update configuration")),
    };
    ensure!(valid_host(host), "invalid update host");
    let key = hex(key)?;
    ensure!(key != [0; 32], "invalid update key");
    Ok(Some(Feed { host, key }))
}

fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host.contains('.')
        && host
            .split('.')
            .all(|label| (1..=63).contains(&label.len()) && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn hex<const N: usize>(s: &str) -> Result<[u8; N]> {
    ensure!(s.len() == 2 * N && s.bytes().all(|c| c.is_ascii_hexdigit()), "invalid hex");
    let mut out = [0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)?;
    }
    Ok(out)
}

fn version(s: &str) -> Result<[u16; 3]> {
    let mut parts = s.split('.');
    let mut out = [0; 3];
    for v in &mut out {
        let part = parts.next().context("missing version number")?;
        *v = part.parse()?;
        ensure!(part == v.to_string(), "non-canonical version");
    }
    ensure!(parts.next().is_none(), "invalid version");
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    target: String,
    version: String,
    issued: i64,
    size: u64,
    sha256: String,
}

impl Release {
    fn verify(bytes: &[u8], key: &[u8; 32], current: &str, now: i64) -> Result<Option<Self>> {
        let envelope: Envelope = serde_json::from_slice(bytes)?;
        let payload = envelope.payload.as_bytes();
        signature::UnparsedPublicKey::new(&signature::ED25519, key).verify(payload, &hex::<64>(&envelope.signature)?).map_err(|_| anyhow!("invalid update signature"))?;
        let release: Self = serde_json::from_slice(payload)?;
        ensure!(release.target == TARGET, "wrong update target");
        ensure!(release.issued <= now + 300, "update dated in the future");
        ensure!((1..=MAX_SIZE).contains(&release.size), "invalid update size");
        hex::<32>(&release.sha256)?;
        let next = version(&release.version)?;
        let current = version(current)?;
        ensure!(next >= current, "older release on server");
        if next == current {
            return Ok(None);
        }
        ensure!(release.issued >= now - MAX_AGE, "expired update");
        Ok(Some(release))
    }

    fn check_file(&self, bytes: &[u8]) -> Result<()> {
        ensure!(bytes.len() as u64 == self.size, "wrong update size");
        ensure!(digest::digest(&digest::SHA256, bytes).as_ref() == hex::<32>(&self.sha256)?, "wrong update digest");
        Ok(())
    }
}

impl Feed {
    fn check(&self, app: &install::App) -> Result<Status> {
        let http: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent("Topbar-Updater")
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        let get = |name: &str, limit: u64| -> Result<Vec<u8>> {
            let mut response = http.get(format!("https://{}/{name}", self.host)).header("Accept-Encoding", "identity").call()?;
            ensure!(response.status() == 200 && !response.headers().contains_key("content-encoding"), "unexpected update response");
            Ok(response.body_mut().with_config().limit(limit).read_to_vec()?)
        };
        let manifest = get("latest.json", 4096)?;
        let Some(release) = Release::verify(&manifest, &self.key, env!("CARGO_PKG_VERSION"), chrono::Utc::now().timestamp())? else {
            return Ok(Status::Current);
        };
        if !config::get().auto_update {
            return Ok(Status::Idle);
        }
        let bytes = get("topbar.exe", release.size)?;
        release.check_file(&bytes)?;
        if !config::get().auto_update {
            return Ok(Status::Idle);
        }
        app.replace(&bytes)?;
        Ok(Status::Ready(release.version))
    }
}

pub fn start() {
    if cfg!(debug_assertions) || !cfg!(target_arch = "x86_64") {
        return;
    }
    let feed = match feed() {
        Ok(Some(feed)) => feed,
        Ok(None) => return,
        Err(e) => return crate::log!("update: {e}"),
    };
    let rx = CMD.open();
    config::on_change(|| CMD.send(Command::Settings));
    super::spawn("update", move || {
        let app = match install::App::current() {
            Ok(app) => app,
            Err(e) => return crate::log!("update disabled: {e:#}"),
        };
        let post = |status| bus::post(move |s| s.update = status);
        post(Status::Idle);
        let mut due = Instant::now() + Duration::from_secs(20);
        loop {
            if !config::get().auto_update {
                if rx.recv().is_err() {
                    break;
                }
                due = Instant::now();
                continue;
            }
            match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(Command::Settings) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
                Ok(Command::Check) | Err(RecvTimeoutError::Timeout) => {}
            }
            post(Status::Checking);
            match feed.check(&app) {
                Ok(status @ Status::Ready(_)) => {
                    post(status);
                    break;
                }
                Ok(status) => post(status),
                Err(e) => {
                    crate::log!("update: {e:#}");
                    post(Status::Failed);
                }
            }
            due = Instant::now() + INTERVAL;
        }
    });
}
