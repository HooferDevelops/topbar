//! Settings pages and Windows tools.
use crate::gfx::icons;

pub struct Page {
    pub title: &'static str,
    /// `ms-settings:` URI, or a program with arguments after a space.
    pub target: &'static str,
    pub words: &'static str,
    pub glyph: &'static str,
}

const fn p(title: &'static str, target: &'static str, words: &'static str, glyph: &'static str) -> Page {
    Page { title, target, words, glyph }
}

const DISPLAY: &str = "\u{E7F4}";
const LAPTOP: &str = "\u{E7F8}";
const BATTERY: &str = "\u{E83F}";
const DRIVE: &str = "\u{EDA2}";
const INFO: &str = "\u{E946}";
const KEYBOARD: &str = "\u{E765}";
const MOUSE: &str = "\u{E962}";
const TOUCH: &str = "\u{EFA5}";
const PEN: &str = "\u{EDC6}";
const PRINT: &str = "\u{E749}";
const PHONE: &str = "\u{E8EA}";
const CAMERA: &str = "\u{E722}";
const USB: &str = "\u{E88E}";
const VPN: &str = "\u{E705}";
const HOTSPOT: &str = "\u{E88A}";
const CELL: &str = "\u{E774}";
const PAINT: &str = "\u{E771}";
const COLORS: &str = "\u{E790}";
const FONT: &str = "\u{E8D2}";
const TASKBAR: &str = "\u{E90E}";
const MAIL: &str = "\u{E715}";
const CLOCK: &str = "\u{E823}";
const LANGUAGE: &str = "\u{F2B7}";
const GAME: &str = "\u{E7FC}";
const ACCESS: &str = "\u{E776}";
const EYE: &str = "\u{E7B3}";
const CONTRAST: &str = "\u{E7A1}";
const SHIELD: &str = "\u{EA18}";
const UPDATE: &str = "\u{E895}";
const RECOVER: &str = "\u{E777}";
const KEYS: &str = "\u{E8D7}";
const FIX: &str = "\u{E90F}";
const CODE: &str = "\u{E943}";
const CLIPBOARD: &str = "\u{E77F}";
const LIST: &str = "\u{EA37}";
const PROMPT: &str = "\u{E756}";
const CHART: &str = "\u{E9D9}";
const VIDEO: &str = "\u{E714}";
const BLOCKS: &str = "\u{E74C}";
const PROJECT: &str = "\u{EBC6}";
const CAPTION: &str = "\u{E7F0}";
const TEXT: &str = "\u{E8E9}";

pub static PAGES: &[Page] = &[
    p("Settings", "ms-settings:", "windows preferences options configure", icons::SETTINGS),
    // System
    p("Display", "ms-settings:display", "screen monitor resolution scale brightness hdr refresh rate multiple monitors orientation", DISPLAY),
    p("Night light", "ms-settings:nightlight", "blue light warm screen", icons::MOON),
    p("Advanced display", "ms-settings:display-advanced", "refresh rate hz bit depth", DISPLAY),
    p("Graphics", "ms-settings:display-advancedgraphics", "gpu performance preference variable refresh hags", DISPLAY),
    p("Sound", "ms-settings:sound", "audio volume speaker microphone output input headphones", icons::SPEAKER),
    p("Volume mixer", "ms-settings:apps-volume", "app volume sound per app", icons::VOLUME),
    p("Sound devices", "ms-settings:sound-devices", "audio playback recording microphone", icons::SPEAKER),
    p("Notifications", "ms-settings:notifications", "alerts banners do not disturb toast", icons::BELL),
    p("Focus", "ms-settings:quiethours", "do not disturb quiet hours assist session", icons::MOON),
    p("Power & battery", "ms-settings:powersleep", "sleep screen timeout energy power mode hibernate", BATTERY),
    p("Battery saver", "ms-settings:batterysaver", "energy saver", BATTERY),
    p("Storage", "ms-settings:storagesense", "disk space free up cleanup drive", DRIVE),
    p("Storage Sense", "ms-settings:storagepolicies", "clean automatically temporary files", DRIVE),
    p("Disks & volumes", "ms-settings:disksandvolumes", "partition drive format", DRIVE),
    p("Nearby sharing", "ms-settings:crossdevice", "share across devices", icons::LINK),
    p("Multitasking", "ms-settings:multitasking", "snap windows alt tab virtual desktops", icons::LAYOUT),
    p("Activation", "ms-settings:activation", "product key license", KEYS),
    p("Troubleshoot", "ms-settings:troubleshoot", "fix problems troubleshooter", FIX),
    p("Recovery", "ms-settings:recovery", "reset this pc go back advanced startup", RECOVER),
    p("Projecting to this PC", "ms-settings:project", "wireless display miracast cast", PROJECT),
    p("Remote Desktop", "ms-settings:remotedesktop", "rdp remote access", LAPTOP),
    p("Clipboard", "ms-settings:clipboard", "history copy paste sync", CLIPBOARD),
    p("About", "ms-settings:about", "pc name rename specs specifications version ram processor system info", INFO),
    p("Optional features", "ms-settings:optionalfeatures", "add feature openssh", BLOCKS),
    // Bluetooth & devices
    p("Bluetooth & devices", "ms-settings:bluetooth", "pair connect headphones wireless", icons::BLUETOOTH),
    p("Connected devices", "ms-settings:connecteddevices", "bluetooth usb", LAPTOP),
    p("Printers & scanners", "ms-settings:printers", "print scan", PRINT),
    p("Phone Link", "ms-settings:mobile-devices", "android iphone mobile", PHONE),
    p("Cameras", "ms-settings:camera", "webcam", CAMERA),
    p("Mouse", "ms-settings:mousetouchpad", "pointer speed scroll wheel primary button", MOUSE),
    p("Touchpad", "ms-settings:devices-touchpad", "gestures trackpad scroll", TOUCH),
    p("Pen & Windows Ink", "ms-settings:pen", "stylus handwriting", PEN),
    p("AutoPlay", "ms-settings:autoplay", "removable drive memory card", icons::PLAY),
    p("USB", "ms-settings:usb", "devices connection", USB),
    // Network & internet
    p("Network & internet", "ms-settings:network-status", "connection status internet properties", icons::GLOBE),
    p("Wi-Fi", "ms-settings:network-wifi", "wifi wireless wlan network", icons::WIFI),
    p("Known networks", "ms-settings:network-wifisettings", "wifi forget saved", icons::WIFI),
    p("Ethernet", "ms-settings:network-ethernet", "lan wired ip address dns", icons::ETHERNET),
    p("VPN", "ms-settings:network-vpn", "private network", VPN),
    p("Mobile hotspot", "ms-settings:network-mobilehotspot", "tethering share internet", HOTSPOT),
    p("Airplane mode", "ms-settings:network-airplanemode", "flight radio", icons::AIRPLANE),
    p("Proxy", "ms-settings:network-proxy", "server", icons::GLOBE),
    p("Dial-up", "ms-settings:network-dialup", "modem", PHONE),
    p("Cellular", "ms-settings:network-cellular", "sim mobile data esim", CELL),
    p("Advanced network settings", "ms-settings:network-advancedsettings", "adapters reset network", icons::ETHERNET),
    p("Data usage", "ms-settings:datausage", "metered limit", CHART),
    // Personalisation
    p("Personalization", "ms-settings:personalization", "customise customize theme look", PAINT),
    p("Background", "ms-settings:personalization-background", "wallpaper desktop picture slideshow", icons::PICTURE),
    p("Colors", "ms-settings:personalization-colors", "colours dark mode light mode accent transparency", COLORS),
    p("Themes", "ms-settings:themes", "sounds cursor desktop icons", PAINT),
    p("Lock screen", "ms-settings:lockscreen", "background spotlight screen saver timeout", icons::LOCK),
    p("Text input", "ms-settings:personalization-textinput", "touch keyboard emoji", KEYBOARD),
    p("Start menu", "ms-settings:personalization-start", "pinned recent layout", icons::APPS),
    p("Taskbar", "ms-settings:taskbar", "alignment badges system tray widgets corner overflow", TASKBAR),
    p("Fonts", "ms-settings:fonts", "typeface install font", FONT),
    p("Dynamic lighting", "ms-settings:personalization-lighting", "rgb led", icons::BRIGHTNESS),
    // Apps
    p("Installed apps", "ms-settings:appsfeatures", "uninstall remove programs features add", LIST),
    p("Default apps", "ms-settings:defaultapps", "browser file type association open with", icons::OPEN),
    p("Startup apps", "ms-settings:startupapps", "autostart boot launch at login", icons::POWER),
    p("Video playback", "ms-settings:videoplayback", "hdr stream", VIDEO),
    p("Apps for websites", "ms-settings:appsforwebsites", "links", icons::GLOBE),
    p("Offline maps", "ms-settings:maps", "download maps", icons::LOCATION),
    // Accounts
    p("Your info", "ms-settings:yourinfo", "account picture profile name microsoft account", icons::PERSON),
    p("Email & accounts", "ms-settings:emailandaccounts", "mail add account", MAIL),
    p("Sign-in options", "ms-settings:signinoptions", "password pin windows hello fingerprint face security key", KEYS),
    p("Passkeys", "ms-settings:savedpasskeys", "webauthn fido", KEYS),
    p("Family", "ms-settings:family-group", "children parental", icons::PERSON),
    p("Other users", "ms-settings:otherusers", "add user account people", icons::PERSON),
    p("Windows Backup", "ms-settings:backup", "sync onedrive remember preferences", RECOVER),
    p("Access work or school", "ms-settings:workplace", "domain organization join", icons::PERSON),
    // Time & language
    p("Date & time", "ms-settings:dateandtime", "clock time zone sync", CLOCK),
    p("Language & region", "ms-settings:regionlanguage", "keyboard layout locale display language format country", LANGUAGE),
    p("Typing", "ms-settings:typing", "autocorrect spelling suggestions keyboard", KEYBOARD),
    p("Speech", "ms-settings:speech", "voice recognition dictation", icons::MIC),
    // Gaming
    p("Game Bar", "ms-settings:gaming-gamebar", "xbox overlay", GAME),
    p("Captures", "ms-settings:gaming-gamedvr", "record screen clips", VIDEO),
    p("Game Mode", "ms-settings:gaming-gamemode", "performance fps", GAME),
    // Accessibility
    p("Accessibility", "ms-settings:easeofaccess", "ease of access", ACCESS),
    p("Text size", "ms-settings:easeofaccess-display", "bigger font larger", TEXT),
    p("Visual effects", "ms-settings:easeofaccess-visualeffects", "animation transparency scrollbars", EYE),
    p("Mouse pointer and touch", "ms-settings:easeofaccess-mousepointer", "cursor size colour", MOUSE),
    p("Text cursor", "ms-settings:easeofaccess-cursor", "caret indicator thickness", TEXT),
    p("Magnifier", "ms-settings:easeofaccess-magnifier", "zoom enlarge", icons::SEARCH),
    p("Color filters", "ms-settings:easeofaccess-colorfilter", "colour blind greyscale grayscale", COLORS),
    p("Contrast themes", "ms-settings:easeofaccess-highcontrast", "high contrast", CONTRAST),
    p("Narrator", "ms-settings:easeofaccess-narrator", "screen reader", icons::VOLUME),
    p("Mono audio", "ms-settings:easeofaccess-audio", "hearing flash", icons::SPEAKER),
    p("Captions", "ms-settings:easeofaccess-closedcaptioning", "subtitles live captions", CAPTION),
    p("Speech accessibility", "ms-settings:easeofaccess-speechrecognition", "voice access typing", icons::MIC),
    p("Keyboard accessibility", "ms-settings:easeofaccess-keyboard", "sticky keys filter keys toggle keys on-screen print screen", KEYBOARD),
    p("Mouse keys", "ms-settings:easeofaccess-mouse", "numeric keypad pointer", MOUSE),
    p("Eye control", "ms-settings:easeofaccess-eyecontrol", "tracker", EYE),
    // Privacy & security
    p("Privacy & security", "ms-settings:privacy", "permissions", SHIELD),
    p("Windows Security", "windowsdefender:", "defender antivirus virus firewall protection scan", SHIELD),
    p("Device encryption", "ms-settings:deviceencryption", "bitlocker", icons::LOCK),
    p("Find my device", "ms-settings:findmydevice", "lost", icons::LOCATION),
    p("For developers", "ms-settings:developers", "developer mode sudo", CODE),
    p("Diagnostics & feedback", "ms-settings:privacy-feedback", "telemetry data", CHART),
    p("Activity history", "ms-settings:privacy-activityhistory", "timeline", CLOCK),
    p("Search permissions", "ms-settings:search-permissions", "safesearch cloud history", icons::SEARCH),
    p("Searching Windows", "ms-settings:cortana-windowssearch", "index indexing enhanced", icons::SEARCH),
    p("Location privacy", "ms-settings:privacy-location", "gps permission", icons::LOCATION),
    p("Camera privacy", "ms-settings:privacy-webcam", "permission webcam", CAMERA),
    p("Microphone privacy", "ms-settings:privacy-microphone", "permission mic", icons::MIC),
    p("Notification access", "ms-settings:privacy-notifications", "permission", icons::BELL),
    p("Background apps", "ms-settings:privacy-backgroundapps", "permission", icons::APPS),
    // Windows Update
    p("Windows Update", "ms-settings:windowsupdate", "check for updates patch upgrade", UPDATE),
    p("Update history", "ms-settings:windowsupdate-history", "installed uninstall updates", CLOCK),
    p("Advanced update options", "ms-settings:windowsupdate-options", "active hours pause", UPDATE),
    p("Windows Insider Program", "ms-settings:windowsinsider", "beta dev preview", UPDATE),
    p("Delivery Optimization", "ms-settings:delivery-optimization", "bandwidth download", UPDATE),
    // Control Panel and tools
    p("Control Panel", "control.exe", "classic settings", icons::SETTINGS),
    p("Programs and Features", "appwiz.cpl", "uninstall change program add remove", LIST),
    p("Windows Features", "optionalfeatures.exe", "turn features on or off hyper-v wsl net framework", BLOCKS),
    p("Network Connections", "ncpa.cpl", "adapter settings ip dns", icons::ETHERNET),
    p("Sound control panel", "mmsys.cpl", "playback recording devices", icons::SPEAKER),
    p("Power Options", "powercfg.cpl", "power plan high performance", BATTERY),
    p("System Properties", "sysdm.cpl", "computer name hardware remote", LAPTOP),
    p("Environment Variables", "rundll32.exe sysdm.cpl,EditEnvironmentVariables", "path env", CODE),
    p("Internet Options", "inetcpl.cpl", "proxy security", icons::GLOBE),
    p("Mouse Properties", "main.cpl", "pointer cursor scheme", MOUSE),
    p("Firewall", "firewall.cpl", "windows defender firewall allow app", SHIELD),
    p("Advanced Firewall", "wf.msc", "inbound outbound rules port", SHIELD),
    p("Region", "intl.cpl", "format locale", LANGUAGE),
    p("Game Controllers", "joy.cpl", "joystick gamepad", GAME),
    p("Color Management", "colorcpl.exe", "color icc profile", COLORS),
    p("ClearType", "cttune.exe", "text tuner font smoothing", FONT),
    p("Device Manager", "devmgmt.msc", "drivers hardware", LAPTOP),
    p("Disk Management", "diskmgmt.msc", "partition volume drive letter", DRIVE),
    p("Disk Cleanup", "cleanmgr.exe", "free space temporary", DRIVE),
    p("Defragment and Optimize Drives", "dfrgui.exe", "defrag trim", DRIVE),
    p("Task Manager", "taskmgr.exe", "processes performance kill end task cpu memory", CHART),
    p("Services", "services.msc", "start stop service", icons::SETTINGS),
    p("Task Scheduler", "taskschd.msc", "scheduled tasks cron", CLOCK),
    p("Event Viewer", "eventvwr.msc", "logs errors", LIST),
    p("Performance Monitor", "perfmon.msc", "counters", CHART),
    p("Resource Monitor", "resmon.exe", "cpu disk network memory", CHART),
    p("Registry Editor", "regedit.exe", "regedit hive", BLOCKS),
    p("System Configuration", "msconfig.exe", "boot safe mode msconfig", icons::SETTINGS),
    p("System Information", "msinfo32.exe", "hardware msinfo", INFO),
    p("DirectX Diagnostic", "dxdiag.exe", "dxdiag gpu graphics", INFO),
    p("Computer Management", "compmgmt.msc", "local users disk", LAPTOP),
    p("Local Group Policy", "gpedit.msc", "gpedit policies", LIST),
    p("Certificates", "certmgr.msc", "certificate store", KEYS),
    p("Credential Manager", "control.exe /name Microsoft.CredentialManager", "passwords saved", KEYS),
    p("Command Prompt", "cmd.exe", "cmd console dos", PROMPT),
    p("Steps Recorder", "psr.exe", "record", VIDEO),
    p("On-Screen Keyboard", "osk.exe", "touch", KEYBOARD),
    p("Print Management", "printmanagement.msc", "printer queue", PRINT),
    p("Recycle Bin", "shell:RecycleBinFolder", "trash deleted", icons::TRASH),
    p("Startup folder", "shell:startup", "autostart", icons::FOLDER),
];

pub fn is_settings(target: &str) -> bool {
    target.starts_with("ms-settings:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique() {
        for (i, a) in PAGES.iter().enumerate() {
            for b in &PAGES[i + 1..] {
                assert_ne!(a.target, b.target);
                assert_ne!(a.title, b.title);
            }
        }
    }
}
