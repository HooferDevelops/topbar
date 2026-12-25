//! Public game stats. Choose a universe ID in Settings → Mods → Game stats.
//! For a different API, change fetch() and Game. Keep all I/O off the UI thread.
use serde::Deserialize;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;
use topbar_sdk::{Setting, Ui, Widget};

#[derive(Deserialize, Debug)]
struct Game {
    name: String,
    playing: u64,
    visits: u64,
}
type Reply = Result<Game, &'static str>;

fn parse(body: &[u8]) -> Reply {
    #[derive(Deserialize)]
    struct Response {
        data: Vec<Game>,
    }
    let response: Response = serde_json::from_slice(body).map_err(|_| "Bad response")?;
    response.data.into_iter().next().ok_or("No game")
}

fn fetch(id: u64) -> Reply {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build()
        .into();
    let mut response = agent.get("https://games.roblox.com/v1/games").query("universeIds", id.to_string()).call().map_err(|_| "Offline")?;
    let bytes = response.body_mut().with_config().limit(128 * 1024).read_to_vec().map_err(|_| "Bad response")?;
    parse(&bytes)
}

#[derive(Default)]
struct Stats {
    source: String,
    interval: u64,
    pending: Option<Receiver<Reply>>,
    game: Option<Game>,
    history: Vec<u64>,
    status: &'static str,
    due: f64,
}

impl Stats {
    fn accept(&mut self, result: Reply) {
        match result {
            Ok(game) => {
                if self.history.len() >= 24 {
                    self.history.remove(0);
                }
                self.history.push(game.playing);
                self.game = Some(game);
                self.status = "";
            }
            Err(message) => self.status = message,
        }
    }

    fn request(&mut self, ui: &Ui) {
        if self.pending.is_some() {
            return;
        }
        if ui.demo() {
            if self.history.is_empty() {
                self.history = vec![4230, 4402, 4319, 4480, 4627, 4832, 4780, 4900, 4701, 4703, 4882, 4791, 4878, 5068, 4988, 4900, 4925, 4843, 4956, 5121, 5173, 5063, 5100];
            }
            self.accept(Ok(Game { name: "Skyline Park".into(), playing: self.game.as_ref().map_or(5248, |g| g.playing + 21), visits: 28761408 }));
            self.due = f64::INFINITY;
            return;
        }
        let Some(id) =
            self.source.parse::<u64>().ok().filter(|v| *v > 0).or_else(|| std::env::var("TOPBAR_ROBLOX_UNIVERSE_ID").ok().and_then(|v| v.parse::<u64>().ok()).filter(|id| *id > 0))
        else {
            self.status = "Set universe ID";
            self.due = f64::INFINITY;
            return;
        };
        let (tx, rx) = channel();
        let wake = ui.waker();
        self.due = ui.time() + self.interval as f64;
        if std::thread::Builder::new()
            .name("game-stats".into())
            .spawn(move || {
                let result = fetch(id);
                let _ = tx.send(result);
                wake();
            })
            .is_ok()
        {
            self.pending = Some(rx);
            self.status = "Loading";
        } else {
            self.status = "Unavailable";
        }
    }

    fn update(&mut self, ui: &Ui) {
        let source = ui.setting("universe");
        let interval = ui.setting("interval").parse().unwrap_or(120u64);
        if self.source != source {
            *self = Self { source: source.into(), ..Self::default() };
        }
        if self.interval != interval {
            self.interval = interval;
            self.due = ui.time();
        }
        if let Some(rx) = &self.pending {
            let reply = match rx.try_recv() {
                Ok(reply) => reply,
                Err(TryRecvError::Disconnected) => Err("Unavailable"),
                Err(TryRecvError::Empty) => return,
            };
            self.pending = None;
            self.accept(reply);
        }
        if ui.time() >= self.due {
            self.request(ui);
        }
        if self.due.is_finite() {
            ui.repaint_after((self.due - ui.time()) as f32);
        }
    }
}

impl Widget for Stats {
    const NAME: &'static str = "Game stats";
    const ICON: &'static str = "globe";
    const LEFT: bool = true;
    const WIDTH: f32 = 124.0;
    const PANEL: [f32; 2] = [280.0, 196.0];
    const SETTINGS: &'static [Setting] = &[
        Setting::number("universe", "Universe ID", "0", 0, u64::MAX),
        Setting::number("interval", "Refresh (seconds)", "120", 30, 3600),
        Setting::toggle("visits", "Show visits", true),
    ];

    fn pill(&mut self, ui: &Ui) {
        self.update(ui);
        let t = ui.theme();
        ui.icon([12., 9., 16., 16.], Self::ICON, 16.);
        if let Some(g) = &self.game {
            ui.text([35., 0., 80., 34.], &format!("{} live", g.playing), 14., t.text);
        } else {
            ui.text([35., 0., 80., 34.], self.status, 11., t.dim);
        }
    }

    fn panel(&mut self, ui: &Ui) {
        let t = ui.theme();
        let name = self.game.as_ref().map_or(Self::NAME, |g| &g.name);
        ui.text([16., 9., 248., 26.], name, 16., t.text);
        ui.fill([12., 42., 256., 90.], 12., t.card);
        if let Some(g) = &self.game {
            ui.text([24., 48., 130., 24.], &format!("{} playing", g.playing), 14., t.text);
            if ui.setting("visits") == "true" {
                ui.text([154., 48., 102., 24.], &format!("{:.1}M visits", g.visits as f64 / 1e6), 13., t.dim);
            }
            let low = self.history.iter().min().copied().unwrap_or(0);
            let high = self.history.iter().max().copied().unwrap_or(0);
            let step = 232. / self.history.len().saturating_sub(1).max(1) as f32;
            let y = |value| 118.0 - (value - low) as f32 / (high - low).max(1) as f32 * 37.0;
            for (i, pair) in self.history.windows(2).enumerate() {
                let x = 24. + i as f32 * step;
                ui.line([x, y(pair[0])], [x + step, y(pair[1])], 2., t.accent);
            }
            if self.history.len() == 1 {
                ui.line([24., 101.], [256., 101.], 2., t.accent);
            }
        }
        ui.text([18., 146., 138., 32.], self.status, 13., t.dim);
        if ui.button(1, [160., 146., 104., 32.], "Refresh", true) || ui.key(13) {
            self.request(ui);
            ui.repaint_after(0.0);
        }
    }
}
topbar_sdk::export!(Stats);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the public Roblox games endpoint"]
    fn public_counters() {
        let game = fetch(994732206).expect("public API");
        assert!(!game.name.is_empty());
        assert!(game.visits > 0);
    }

    #[test]
    fn handles_live_empty_and_malformed_data() {
        let g = parse(br#"{"data":[{"name":"Park","playing":31,"visits":90,"id":42}]}"#).unwrap();
        assert_eq!(g.playing, 31);
        assert!(parse(br#"{"data":[]}"#).is_err());
        assert!(parse(b"broken").is_err());
    }
}
