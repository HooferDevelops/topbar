use topbar_sdk::{Setting, Ui, Widget};

#[derive(Default)]
struct Pulse {
    show_ram: bool,
}

impl Widget for Pulse {
    const NAME: &'static str = "Pulse";
    const ICON: &'static str = "cpu";
    const LEFT: bool = true;
    const WIDTH: f32 = 134.0;
    const PANEL: [f32; 2] = [224.0, 100.0];
    const SETTINGS: &'static [Setting] = &[Setting::toggle("meter", "Show meter", true), Setting::text("title", "Panel title", "Pulse")];

    fn pill(&mut self, ui: &Ui) {
        let (icon, usage) = if self.show_ram { ("ram", ui.ram()) } else { ("cpu", ui.cpu()) };
        ui.icon([12., 9., 16., 16.], icon, 16.);
        ui.text([35., 0., 48., 34.], &format!("{:.0}%", usage * 100.), 14., ui.theme().text);
        if ui.setting("meter") == "true" {
            ui.progress([84., 14., 38., 6.], ui.spring(1, usage), ui.theme().accent);
        }
    }

    fn panel(&mut self, ui: &Ui) {
        ui.text([16., 8., 192., 30.], ui.setting("title"), 16., ui.theme().text);
        let label = if self.show_ram { "Show CPU" } else { "Show memory" };
        if ui.button(1, [16., 48., 192., 34.], label, true) || ui.key(13) {
            self.show_ram = !self.show_ram;
            ui.close();
        }
    }
}

topbar_sdk::export!(Pulse);
