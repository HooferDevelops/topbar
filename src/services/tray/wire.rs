//! What `Shell_NotifyIcon` and `Shell_NotifyIconGetRect` put into `WM_COPYDATA`. Handles are
//! 32 bits wide and offsets are the same whatever the sender's bitness. Buffers come from other
//! programs, so every read is bounds-checked.
use windows::core::GUID;

/// `COPYDATASTRUCT::dwData`.
pub const NOTIFY: usize = 1;
pub const QUERY: usize = 3;

const SIGNATURE: u32 = 0x3475_3423;
/// Signature and operation come before the NOTIFYICONDATAW.
const HEAD: usize = 8;
/// Size of the newest NOTIFYICONDATAW; newer systems append the sender's path after it.
const FULL: usize = 956;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Modify,
    Delete,
    SetFocus,
    SetVersion,
}

pub const NIM_MODIFY: u32 = 1;

/// A NOTIFYICONDATAW with only the members its flags declare valid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nid {
    pub hwnd: isize,
    pub uid: u32,
    pub guid: Option<GUID>,
    pub callback: Option<u32>,
    pub icon: Option<isize>,
    pub tip: Option<String>,
    pub show_tip: bool,
    /// (bits, mask)
    pub state: Option<(u32, u32)>,
    pub version: u32,
    /// File name of the sending program; empty if not stated.
    pub exe: String,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}
/// Handles are sign-extended, as the system does.
fn handle_at(b: &[u8], at: usize) -> Option<isize> {
    Some(u32_at(b, at)? as i32 as isize)
}
fn guid_at(b: &[u8], at: usize) -> Option<GUID> {
    let g = b.get(at..at.checked_add(16)?)?;
    Some(GUID::from_values(u32_at(g, 0)?, u16::from_le_bytes([g[4], g[5]]), u16::from_le_bytes([g[6], g[7]]), g[8..16].try_into().ok()?))
}
/// Text up to the first NUL, or whatever part of it is there.
fn text_at(b: &[u8], at: usize, chars: usize) -> String {
    let b = b.get(at..b.len().min(at + chars * 2)).unwrap_or_default();
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&u)
}
pub fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase()
}

pub fn notify(data: &[u8]) -> Option<(Op, Nid)> {
    if u32_at(data, 0)? != SIGNATURE {
        return None;
    }
    let op = match u32_at(data, 4)? {
        0 => Op::Add,
        1 => Op::Modify,
        2 => Op::Delete,
        3 => Op::SetFocus,
        4 => Op::SetVersion,
        _ => return None,
    };
    let all = data.get(HEAD..)?;
    // Older versions of the structure are shorter; nothing past the stated size is meaningful.
    let size = u32_at(all, 0)? as usize;
    let b = &all[..size.min(all.len())];
    if b.len() < 24 {
        return None;
    }
    let flags = u32_at(b, 12)?;
    let on = |bit: u32| flags & bit != 0;
    let nid = Nid {
        hwnd: handle_at(b, 4)?,
        uid: u32_at(b, 8)?,
        guid: if on(0x20) { guid_at(b, 936).filter(|g| *g != GUID::zeroed()) } else { None },
        callback: if on(0x1) { u32_at(b, 16) } else { None },
        icon: if on(0x2) { handle_at(b, 20) } else { None },
        tip: on(0x4).then(|| clean(&text_at(b, 24, 128))),
        show_tip: on(0x80),
        state: if on(0x8) { u32_at(b, 280).zip(u32_at(b, 284)) } else { None },
        version: u32_at(b, 800).unwrap_or(0),
        exe: if size >= FULL { file_name(&text_at(all, FULL, 260)) } else { String::new() },
    };
    Some((op, nid))
}

fn clean(tip: &str) -> String {
    let lines: Vec<String> = tip.lines().map(|l| l.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()).collect();
    lines.join("\n").trim().to_string()
}

/// "Where is this icon?" The answer is two 16-bit numbers in one: the size if `size`, else
/// the top-left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub size: bool,
    pub hwnd: isize,
    pub uid: u32,
    pub guid: Option<GUID>,
}

pub fn query(data: &[u8]) -> Option<Query> {
    if u32_at(data, 0)? != SIGNATURE {
        return None;
    }
    let size = match u32_at(data, 4)? {
        1 => false,
        2 => true,
        _ => return None,
    };
    Some(Query { size, hwnd: handle_at(data, 16)?, uid: u32_at(data, 20)?, guid: Some(guid_at(data, 24)?).filter(|g| *g != GUID::zeroed()) })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Builds messages the way shell32 does.
    #[derive(Clone)]
    pub struct Raw {
        pub op: u32,
        pub size: usize,
        pub hwnd: u32,
        pub uid: u32,
        pub flags: u32,
        pub callback: u32,
        pub icon: u32,
        pub tip: &'static str,
        pub state: (u32, u32),
        pub info: &'static str,
        pub version: u32,
        pub guid: [u8; 16],
        pub path: &'static str,
    }
    impl Default for Raw {
        fn default() -> Raw {
            Raw { op: 0, size: FULL, hwnd: 0x1234, uid: 7, flags: 0, callback: 0, icon: 0, tip: "", state: (0, 0), info: "", version: 0, guid: [0; 16], path: "" }
        }
    }
    impl Raw {
        pub fn bytes(&self) -> Vec<u8> {
            let mut b = vec![0u8; HEAD + FULL + 520];
            let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
            let w = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
            put(0, &SIGNATURE.to_le_bytes());
            put(4, &self.op.to_le_bytes());
            put(8, &(self.size as u32).to_le_bytes());
            put(12, &self.hwnd.to_le_bytes());
            put(16, &self.uid.to_le_bytes());
            put(20, &self.flags.to_le_bytes());
            put(24, &self.callback.to_le_bytes());
            put(28, &self.icon.to_le_bytes());
            put(32, &w(self.tip));
            put(288, &self.state.0.to_le_bytes());
            put(292, &self.state.1.to_le_bytes());
            put(296, &w(self.info));
            put(808, &self.version.to_le_bytes());
            put(944, &self.guid);
            put(964, &w(self.path));
            b
        }
    }

    #[test]
    fn full_message() {
        let r = Raw {
            flags: 0x1 | 0x2 | 0x4 | 0x8 | 0x20 | 0x80,
            hwnd: 0xFFFF_8001,
            callback: 0x8001,
            icon: 0x10203,
            tip: "Backup\r\nUp to date  ",
            state: (1, 1),
            guid: *b"0123456789abcdef",
            path: "{6D809377-6AF0-444B-8957-A3773F02200E}\\Backup\\Backup.EXE",
            ..Default::default()
        };
        let (op, n) = notify(&r.bytes()).unwrap();
        assert_eq!(op, Op::Add);
        assert_eq!(n.hwnd, 0xFFFF_8001u32 as i32 as isize);
        assert_eq!((n.uid, n.callback, n.icon), (7, Some(0x8001), Some(0x10203)));
        assert_eq!(n.tip.as_deref(), Some("Backup\nUp to date"));
        assert_eq!((n.state, n.show_tip, n.exe.as_str()), (Some((1, 1)), true, "backup.exe"));
        assert!(n.guid.is_some());
    }

    #[test]
    fn only_flagged_members_count() {
        let r = Raw { op: 1, callback: 5, icon: 6, tip: "x", state: (1, 1), guid: [1; 16], ..Default::default() };
        let (_, n) = notify(&r.bytes()).unwrap();
        assert_eq!((n.callback, n.icon, n.tip, n.state, n.guid), (None, None, None, None, None));
    }

    #[test]
    fn older_structure_sizes() {
        let long = "0123456789012345678901234567890123456789012345678901234567890123456789";
        let r = |size| Raw { size, flags: 0x4 | 0x8 | 0x20, tip: long, state: (1, 1), guid: [1; 16], version: 4, path: "a.exe", ..Default::default() };
        // Version 1 has a 64-character tip and nothing after it.
        let (_, v1) = notify(&r(152).bytes()).unwrap();
        assert_eq!((v1.tip.unwrap().len(), v1.state, v1.guid, v1.version, v1.exe.as_str()), (64, None, None, 0, ""));
        let (_, v2) = notify(&r(936).bytes()).unwrap();
        assert_eq!((v2.tip.unwrap().len(), v2.state, v2.guid, v2.version), (70, Some((1, 1)), None, 4));
        let (_, v3) = notify(&r(952).bytes()).unwrap();
        assert!(v3.guid.is_some());
        let (_, v4) = notify(&r(956).bytes()).unwrap();
        assert_eq!(v4.exe, "a.exe");
    }

    #[test]
    fn damaged_buffers_are_harmless() {
        let full = Raw { flags: 0xFF, tip: "tip", guid: [9; 16], path: "a.exe", ..Default::default() }.bytes();
        for n in 0..full.len() {
            let r = notify(&full[..n]);
            assert_eq!(r.is_some(), n >= HEAD + 24, "{n}");
            let _ = query(&full[..n]);
        }
        let mut b = full.clone();
        b[0] = 0;
        assert!(notify(&b).is_none());
        for size in [0u32, 4, 23, u32::MAX] {
            let mut b = full.clone();
            b[8..12].copy_from_slice(&size.to_le_bytes());
            assert_eq!(notify(&b).is_some(), size == u32::MAX);
        }
        let mut b = full;
        b[4] = 9;
        assert!(notify(&b).is_none());
    }

    #[test]
    fn unterminated_tip() {
        let mut b = Raw { flags: 0x4, ..Default::default() }.bytes();
        for c in b[32..288].chunks_exact_mut(2) {
            c.copy_from_slice(&('a' as u16).to_le_bytes());
        }
        assert_eq!(notify(&b).unwrap().1.tip.unwrap().len(), 128);
    }

    #[test]
    fn position_query() {
        let mut b = vec![];
        for v in [SIGNATURE, 2, 0x28, 0, 0x1234, 7] {
            b.extend(v.to_le_bytes());
        }
        b.extend([0u8; 16]);
        assert_eq!(query(&b), Some(Query { size: true, hwnd: 0x1234, uid: 7, guid: None }));
        b[4] = 1;
        b[30] = 3;
        let q = query(&b).unwrap();
        assert!(!q.size && q.guid.is_some());
        assert_eq!(query(&b[..39]), None);
    }
}
