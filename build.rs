//! Embeds the manifest, icon and version. The resource file is written here and handed to the
//! linker, so no resource compiler is needed.
use std::path::Path;

fn pad(v: &mut Vec<u8>) {
    v.resize(v.len().next_multiple_of(4), 0);
}
fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One entry of a .res file.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, id, 0, 0, 0x1030, 0x0409, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(data);
    pad(out);
}

/// A node of the version block: length, value length, type, key, value, children.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0, 0];
    v.extend(((if text { value.len() / 2 } else { value.len() }) as u16).to_le_bytes());
    v.extend((text as u16).to_le_bytes());
    v.extend(wide(key));
    pad(&mut v);
    v.extend(value);
    for c in children {
        pad(&mut v);
        v.extend(c);
    }
    let n = v.len() as u16;
    v[..2].copy_from_slice(&n.to_le_bytes());
    v
}

fn version(v: [u16; 3]) -> Vec<u8> {
    let (hi, lo) = ((v[0] as u32) << 16 | v[1] as u32, (v[2] as u32) << 16);
    // Signature, struct version, file and product version, flags mask, flags, NT, application.
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, hi, lo, hi, lo, 0x3F, 0, 0x40004, 1, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    let n = format!("{}.{}.{}", v[0], v[1], v[2]);
    let text =
        [("FileDescription", "Topbar"), ("ProductName", "Topbar"), ("InternalName", "topbar"), ("OriginalFilename", "topbar.exe"), ("FileVersion", &n), ("ProductVersion", &n)];
    let strings: Vec<_> = text.iter().map(|(k, v)| node(k, true, &wide(v), &[])).collect();
    let table = node("StringFileInfo", true, &[], &[node("040904B0", true, &[], &strings)]);
    let var = node("VarFileInfo", true, &[], &[node("Translation", false, &[0x09, 0x04, 0xB0, 0x04], &[])]);
    node("VS_VERSION_INFO", false, &fixed, &[table, var])
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/topbar.ico");
    println!("cargo:rerun-if-changed=assets/topbar.manifest");
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    if var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let v = ["MAJOR", "MINOR", "PATCH"].map(|k| var(&format!("CARGO_PKG_VERSION_{k}")).parse().unwrap_or(0));

    let mut res = vec![];
    // An empty entry marks the 32-bit format.
    for v in [0u32, 32, 0xFFFF, 0xFFFF, 0, 0, 0, 0] {
        res.extend(v.to_le_bytes());
    }
    let ico = std::fs::read("assets/topbar.ico").expect("assets/topbar.ico");
    let count = ico[4] as usize;
    // The group is the .ico directory with ids in place of file offsets.
    let mut group = ico[..6].to_vec();
    for (i, e) in ico[6..6 + 16 * count].chunks_exact(16).enumerate() {
        let int = |at: usize| u32::from_le_bytes([e[at], e[at + 1], e[at + 2], e[at + 3]]) as usize;
        let id = i as u16 + 1;
        resource(&mut res, 3, id, &ico[int(12)..int(12) + int(8)]);
        group.extend(&e[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, 14, 1, &group);
    resource(&mut res, 16, 1, &version(v));
    let manifest = std::fs::read_to_string("assets/topbar.manifest").expect("assets/topbar.manifest");
    resource(&mut res, 24, 1, manifest.replace("@VERSION@", &format!("{}.{}.{}.0", v[0], v[1], v[2])).as_bytes());

    let out = Path::new(&var("OUT_DIR")).join("topbar.res");
    std::fs::write(&out, res).expect("write topbar.res");
    println!("cargo:rustc-link-arg-bins={}", out.display());
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}
