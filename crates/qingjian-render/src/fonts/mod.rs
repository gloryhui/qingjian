//! 字体库：不扫系统字体目录（fontdb 全扫几百毫秒、几十 MB），按平台清单只加载界面字体、中文、日文、emoji 几个文件。
//!
//! 文件走 fontdb 的 mmap 加载，只解析名字表与 cmap，Apple Color Emoji 那种 190 MB 的文件也只在用到字形时才读页。
//! 中日同形字按 locale 回退（cosmic-text 的平台回退表：zh-CN → PingFang SC，ja → Hiragino Sans）。

#[cfg(target_os = "windows")]
pub mod directwrite;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod trak;
mod ui_font;
#[cfg(target_os = "windows")]
mod windows;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use cosmic_text::FontSystem;
use cosmic_text::fontdb::{Database, Family};

use crate::error::RenderError;

pub(crate) use trak::Trak;
pub use ui_font::UiFont;

#[cfg(target_os = "windows")]
use self::windows as platform;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;

pub struct FontLibrary {
    /// 已加载的字体。
    db: Database,

    /// 界面字体的字族名（`SansSerif` 映射到它）。
    ui_family: String,

    /// 中日同形字回退用的 locale，如 `zh-CN`。
    locale: String,
}

impl FontLibrary {
    /// 按平台清单加载系统字体。`locale` 决定 Han 字形选哪家（`zh-CN` / `zh-TW` / `ja`）。
    pub fn system(locale: &str) -> Result<Self, RenderError> {
        Self::build(locale, None)
    }

    /// 界面字体换成用户指定的字族，系统字体仍加载在后面当回退；指定的字体一个文件都没加载到或名字对不上就退回系统字体。
    pub fn with_ui_font(locale: &str, ui_font: &UiFont) -> Result<Self, RenderError> {
        Self::build(locale, Some(ui_font))
    }

    fn build(locale: &str, ui_font: Option<&UiFont>) -> Result<Self, RenderError> {
        let mut db = Database::new();
        let custom_family = ui_font.and_then(|font| load_custom_family(&mut db, font));
        let ui =
            load_first(&mut db, &platform::ui_fonts()).ok_or_else(|| RenderError::NoUiFont {
                tried: platform::ui_fonts(),
            })?;
        let ui_family = custom_family.unwrap_or_else(|| {
            db.face(ui)
                .and_then(|face| face.families.first().map(|(name, _)| name.clone()))
                .unwrap_or_else(|| "sans-serif".to_owned())
        });
        db.set_sans_serif_family(ui_family.clone());
        // 文字字体要有可栅格化轮廓；emoji 的 sbix 位图不受此检查限制。
        for path in platform::script_fonts(locale) {
            load_outline_font(&mut db, &path);
        }
        for path in platform::emoji_fonts() {
            if !load(&mut db, &path) {
                tracing::debug!(path = %path.display(), "字体文件不存在，跳过");
            }
        }
        tracing::debug!(faces = db.len(), ui_family, "字体库就绪");
        Ok(Self {
            db,
            ui_family,
            locale: locale.to_owned(),
        })
    }

    /// 已加载的字族名，按加载顺序去重。
    pub fn families(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for face in self.db.faces() {
            for (name, _) in &face.families {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
        names
    }

    pub fn ui_family(&self) -> &str {
        &self.ui_family
    }

    /// 交给 cosmic-text。
    pub(crate) fn into_font_system(self) -> FontSystem {
        let mut db = self.db;
        db.set_sans_serif_family(self.ui_family);
        FontSystem::new_with_locale_and_db(self.locale, db)
    }
}

/// 指定的字族至少要有一张面带可栅格化轮廓。按 face 过滤是为了让 mixed TTC 里不可画的 face
/// 不会继续参与字体匹配；emoji 位图字体不经过这里。
fn load_custom_family(db: &mut Database, font: &UiFont) -> Option<String> {
    let loaded: usize = font
        .files
        .iter()
        .map(|path| load_outline_font(db, path))
        .sum();
    let found = db.faces().any(|face| {
        face.families
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(&font.family))
    });
    if loaded > 0 && found {
        Some(font.family.clone())
    } else {
        tracing::warn!(
            family = font.family,
            files = font.files.len(),
            loaded,
            "指定的候选窗字体没找到或没有可绘制轮廓，用系统字体"
        );
        None
    }
}

/// 界面字体用的字族。
pub(crate) const UI_FAMILY: Family<'static> = Family::SansSerif;

/// 依次尝试，加载成功的第一个文件的第一张面。
fn load_first(db: &mut Database, paths: &[PathBuf]) -> Option<cosmic_text::fontdb::ID> {
    paths.iter().find_map(|path| {
        let before: Vec<_> = db.faces().map(|f| f.id).collect();
        load(db, path)
            .then(|| db.faces().map(|f| f.id).find(|id| !before.contains(id)))
            .flatten()
    })
}

/// 文件存在且能解析就加载；返回是否加载了。
fn load(db: &mut Database, path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    match db.load_font_file(path) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "字体文件解析失败");
            false
        }
    }
}

/// 加载带可栅格化轮廓的字体面，返回实际保留的面数。
fn load_outline_font(db: &mut Database, path: &Path) -> usize {
    let faces = File::open(path).and_then(|mut file| rasterizable_faces(&mut file));
    let faces = match faces {
        Ok(faces) if faces.iter().any(|rasterizable| *rasterizable) => faces,
        Ok(_) => {
            tracing::warn!(path = %path.display(), "字体轮廓是 swash 读不了的格式（如 macOS 26+ 苹方的 hvgl），跳过");
            return 0;
        }
        Err(error) => {
            tracing::debug!(path = %path.display(), %error, "字体文件不存在或读不了，跳过");
            return 0;
        }
    };

    let before: Vec<_> = db.faces().map(|face| face.id).collect();
    if !load(db, path) {
        return 0;
    }

    let loaded_faces: Vec<_> = db
        .faces()
        .filter(|face| !before.contains(&face.id))
        .map(|face| (face.id, face.index as usize))
        .collect();
    let mut loaded = 0;
    for (id, face_index) in loaded_faces {
        if faces.get(face_index).copied().unwrap_or(false) {
            loaded += 1;
        } else {
            db.remove_face(id);
            tracing::debug!(
                path = %path.display(),
                face_index,
                "字体面没有 swash 能画的轮廓，跳过"
            );
        }
    }
    loaded
}

/// 按 face 返回轮廓表是否属于 swash 能栅格化的 `glyf` / `CFF ` / `CFF2`。macOS 26+ 的苹方
/// （PingFangUI.ttc）把轮廓换成了私有的 `hvgl`（可变字体，无公开文档，googlefonts/fontations#1369
/// 在跟进支持），swash 读不出任何字形，中文候选会画成空白。
fn rasterizable_faces(file: &mut (impl Read + Seek)) -> std::io::Result<Vec<bool>> {
    let mut head = [0; 12];
    file.read_exact(&mut head)?;
    // TTC：tag(4) 版本(4) 面数(4) 后跟每张面 sfnt 头的偏移；单 sfnt 文件只有开头一张面
    let face_offsets: Vec<u64> = if head.starts_with(b"ttcf") {
        let count = u32::from_be_bytes(head[8..].try_into().expect("head 有 12 字节")).min(4096);
        (0..count)
            .map(|i| {
                let mut offset = [0; 4];
                file.seek(SeekFrom::Start(u64::from(i) * 4 + 12))?;
                file.read_exact(&mut offset)?;
                Ok(u64::from(u32::from_be_bytes(offset)))
            })
            .collect::<std::io::Result<_>>()?
    } else {
        vec![0]
    };
    let mut rasterizable = Vec::with_capacity(face_offsets.len());
    for offset in face_offsets {
        file.seek(SeekFrom::Start(offset))?;
        let mut sfnt = [0; 12];
        file.read_exact(&mut sfnt)?;
        let count = u16::from_be_bytes(sfnt[4..6].try_into().expect("sfnt 头有 12 字节")) as usize;
        let mut tables = vec![0; count * 16];
        file.read_exact(&mut tables)?;
        rasterizable.push(
            tables
                .chunks_exact(16)
                .any(|record| matches!(&record[..4], b"glyf" | b"CFF " | b"CFF2")),
        );
    }
    Ok(rasterizable)
}

#[cfg(test)]
mod tests;
