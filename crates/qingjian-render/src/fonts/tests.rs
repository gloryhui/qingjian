//! 字体轮廓识别和自定义字体加载回归。

use super::{
    Database, PathBuf, UiFont, load, load_custom_family, load_outline_font, rasterizable_faces,
};

use std::fs;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

/// 最小 sfnt：只给轮廓表标签，用来测轮廓格式识别。
fn sfnt(version: u32, tags: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_be_bytes());
    out.extend_from_slice(&(tags.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    for tag in tags {
        out.extend_from_slice(tag);
        out.extend_from_slice(&[0; 12]);
    }
    out
}

fn rasterizable(bytes: &[u8]) -> Vec<bool> {
    rasterizable_faces(&mut Cursor::new(bytes)).unwrap()
}

fn name_table(family: &str) -> Vec<u8> {
    let family: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let postscript: Vec<u8> = "Fixture-Regular"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let storage_offset = 6 + 2 * 12;
    let mut out = Vec::new();
    out.extend_from_slice(&0_u16.to_be_bytes());
    out.extend_from_slice(&2_u16.to_be_bytes());
    out.extend_from_slice(&(storage_offset as u16).to_be_bytes());
    for (name_id, offset, length) in [
        (1_u16, 0_u16, family.len() as u16),
        (6_u16, family.len() as u16, postscript.len() as u16),
    ] {
        out.extend_from_slice(&3_u16.to_be_bytes());
        out.extend_from_slice(&1_u16.to_be_bytes());
        out.extend_from_slice(&0x0409_u16.to_be_bytes());
        out.extend_from_slice(&name_id.to_be_bytes());
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(&offset.to_be_bytes());
    }
    out.extend_from_slice(&family);
    out.extend_from_slice(&postscript);
    out
}

/// 追加一张 fontdb 能解析、并带指定轮廓表标签的 sfnt。TTC 内各表偏移按文件起点计算。
fn append_named_sfnt(out: &mut Vec<u8>, family: &str, outline_tag: &[u8; 4]) {
    let version = if matches!(outline_tag, b"CFF " | b"CFF2") {
        b"OTTO"
    } else {
        &[0, 1, 0, 0]
    };
    let mut tables = vec![
        (*outline_tag, Vec::new()),
        (*b"head", Vec::new()),
        (*b"name", name_table(family)),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    out.extend_from_slice(version);
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let records_offset = out.len();
    out.resize(records_offset + tables.len() * 16, 0);

    for (index, (tag, data)) in tables.into_iter().enumerate() {
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        let offset = out.len() as u32;
        out.extend_from_slice(&data);
        let record = records_offset + index * 16;
        out[record..record + 4].copy_from_slice(&tag);
        out[record + 8..record + 12].copy_from_slice(&offset.to_be_bytes());
        out[record + 12..record + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
    }
}

fn named_sfnt(family: &str, outline_tag: &[u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    append_named_sfnt(&mut out, family, outline_tag);
    out
}

fn named_ttc(family: &str, faces: [&[u8; 4]; 2]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    out.extend_from_slice(&2_u32.to_be_bytes());
    out.extend_from_slice(&[0; 8]);
    let mut offsets = Vec::new();
    for face in faces {
        offsets.push(out.len() as u32);
        append_named_sfnt(&mut out, family, face);
    }
    for (index, offset) in offsets.into_iter().enumerate() {
        let at = 12 + index * 4;
        out[at..at + 4].copy_from_slice(&offset.to_be_bytes());
    }
    out
}

struct Fixture {
    path: PathBuf,
}

impl Fixture {
    fn new(name: &str, data: &[u8]) -> Self {
        let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "qingjian-render-fonts-{}-{nanos}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, data).unwrap();
        Self { path }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if let Some(dir) = self.path.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[test]
fn glyf_cff_cff2_are_rasterizable_but_hvgl_is_not() {
    assert_eq!(rasterizable(&sfnt(0x0001_0000, &[b"glyf"])), [true]);
    assert_eq!(
        rasterizable(&sfnt(u32::from_be_bytes(*b"OTTO"), &[b"CFF "])),
        [true]
    );
    assert_eq!(
        rasterizable(&sfnt(u32::from_be_bytes(*b"OTTO"), &[b"CFF2"])),
        [true]
    );
    assert_eq!(
        rasterizable(&sfnt(0x0001_0000, &[b"hvgl", b"fvar"])),
        [false]
    );
}

#[test]
fn mixed_ttc_keeps_only_rasterizable_faces() {
    let fixture = Fixture::new(
        "mixed-theme.ttc",
        &named_ttc("Drawable Theme", [b"hvgl", b"CFF2"]),
    );
    let mut db = Database::new();
    let font = UiFont {
        family: "Drawable Theme".to_owned(),
        files: vec![fixture.path.clone()],
    };

    assert_eq!(
        load_custom_family(&mut db, &font).as_deref(),
        Some("Drawable Theme")
    );
    let faces: Vec<_> = db.faces().collect();
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].index, 1);
    assert!(
        faces[0]
            .families
            .iter()
            .any(|(family, _)| family == "Drawable Theme")
    );
}

#[test]
fn custom_family_falls_back_when_all_faces_are_undrawable() {
    let fixture = Fixture::new(
        "undrawable-theme.ttc",
        &named_ttc("Broken Theme", [b"hvgl", b"hvgl"]),
    );
    let mut db = Database::new();
    let font = UiFont {
        family: "Broken Theme".to_owned(),
        files: vec![fixture.path.clone()],
    };

    assert_eq!(load_custom_family(&mut db, &font), None);
    assert!(db.is_empty());
}

#[test]
fn emoji_bitmap_fonts_still_use_unfiltered_loading() {
    let fixture = Fixture::new("bitmap-emoji.ttf", &named_sfnt("Bitmap Emoji", b"sbix"));
    let mut db = Database::new();

    assert!(load(&mut db, &fixture.path));
    assert!(db.faces().any(|face| {
        face.families
            .iter()
            .any(|(family, _)| family == "Bitmap Emoji")
    }));
}

#[test]
fn truncated_font_header_skips_only_that_file() {
    let fixture = Fixture::new("truncated.ttf", b"\0\x01\0");
    let mut db = Database::new();

    assert_eq!(load_outline_font(&mut db, &fixture.path), 0);
    assert!(db.is_empty());
}
