//! A shelf for files, images, links and text dropped on the bar.
use crate::gfx::Image;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Stash {
    /// Newest first.
    pub items: Vec<StashItem>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StashItem {
    pub id: u64,
    pub name: String,
    pub kind: StashKind,
    /// File path, or the text/URL itself.
    pub path: PathBuf,
    #[serde(default)]
    pub text: String,
    #[serde(skip)]
    pub thumb: Option<Image>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum StashKind {
    #[default]
    File,
    Folder,
    Image,
    Text,
    Link,
}

/// Something dropped onto the bar (called on the UI thread).
pub fn drop_files(_s: &mut crate::state::State, _files: Vec<PathBuf>) {}
pub fn drop_text(_s: &mut crate::state::State, _text: String) {}

pub fn start() {}

pub fn demo() -> Stash {
    let f = |id, n: &str, kind| StashItem { id, name: n.into(), kind, path: format!("C:/{n}").into(), text: String::new(), thumb: None };
    let mut img = f(1, "img0.jpg", StashKind::Image);
    img.thumb = super::wallpaper::demo().thumb;
    Stash { items: vec![img, f(2, "invoice.pdf", StashKind::File), f(3, "brand", StashKind::Folder), f(4, "notes.txt", StashKind::File), f(5, "example.com", StashKind::Link)] }
}
