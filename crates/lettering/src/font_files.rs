//! Файлы, из которых сделано семейство: их кладут в шаблон, если это разрешает сам шрифт.
use crate::fonts::{FontOrigin, Fonts};
use skrifa::raw::{FileRef, FontRef, TableProvider};

/// Файл шрифта целиком.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    pub bytes: Vec<u8>,
    /// `ttf`, `otf` или `ttc`.
    pub extension: &'static str,
}

/// Можно ли отдать шрифт вместе с файлом, где им набраны буквы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontLuggage {
    /// Шрифт есть в каждой копии программы: везти его незачем.
    BuiltIn,
    Files(Vec<FontFile>),
    /// Автор шрифта это запретил.
    Forbidden,
    /// Такого семейства на компьютере нет, или его файл пропал.
    Missing,
}

/// Поле `fsType` таблицы OS/2, раздел Usage permissions: https://learn.microsoft.com/typography/opentype/spec/os2
mod usage {
    pub const LEVELS: u16 = 0x000F;
    pub const EDITABLE: u16 = 0x0008;
    pub const ONLY_BITMAPS: u16 = 0x0200;
}

impl Fonts {
    /// Файлы семейства `name` и право их раздавать.
    pub fn luggage(&self, name: &str) -> FontLuggage {
        match self.family(name).map(|family| family.origin) {
            None => return FontLuggage::Missing,
            Some(FontOrigin::BuiltIn) => return FontLuggage::BuiltIn,
            Some(FontOrigin::System | FontOrigin::Imported) => {}
        }
        let mut files: Vec<FontFile> = Vec::new();
        for bytes in self.bytes_of(name) {
            match FileRef::new(&bytes) {
                Ok(file) if may_travel(&file) => {
                    let extension = extension_of(&bytes);
                    let file = FontFile { bytes, extension };
                    // У одного файла бывает несколько начертаний.
                    if !files.contains(&file) {
                        files.push(file);
                    }
                }
                Ok(_) => return FontLuggage::Forbidden,
                Err(_) => {}
            }
        }
        if files.is_empty() {
            FontLuggage::Missing
        } else {
            FontLuggage::Files(files)
        }
    }
}

/// Разрешает ли шрифт встраивание, при котором документ можно менять. Файл с несколькими шрифтами едет,
/// только если согласны все.
fn may_travel(file: &FileRef) -> bool {
    file.fonts()
        .all(|font| font.is_ok_and(|font| is_allowed(&font)))
}

fn is_allowed(font: &FontRef) -> bool {
    // Без таблицы OS/2 о запрете нигде не сказано, но и о разрешении тоже: такой шрифт не раздаём.
    font.os2().is_ok_and(|os2| {
        let rights = os2.fs_type();
        let level = rights & usage::LEVELS;
        let is_free = level == 0 || level & usage::EDITABLE != 0;
        is_free && rights & usage::ONLY_BITMAPS == 0
    })
}

fn extension_of(bytes: &[u8]) -> &'static str {
    match bytes.get(..4) {
        Some(b"ttcf") => "ttc",
        Some(b"OTTO") => "otf",
        _ => "ttf",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::DEFAULT_FAMILY;

    const MONO: &[u8] = include_bytes!("../../../src/theme/fonts/JetBrainsMono-Regular.ttf");

    /// Тот же шрифт с другими правами. Контрольную сумму таблицы программы не проверяют.
    fn with_rights(rights: u16) -> Vec<u8> {
        let mut font = MONO.to_vec();
        let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
        let record = (0..count).map(|index| 12 + index * 16);
        let record = record
            .clone()
            .find(|at| &font[*at..at + 4] == b"OS/2")
            .unwrap();
        let offset = u32::from_be_bytes(font[record + 8..record + 12].try_into().unwrap());
        // Четвёртое поле таблицы: версия, ширина знака, насыщенность, ширина начертания, права.
        let at = offset as usize + 8;
        font[at..at + 2].copy_from_slice(&rights.to_be_bytes());
        font
    }

    fn luggage(font: Vec<u8>) -> FontLuggage {
        let fonts = Fonts::new();
        let name = fonts.import(font).unwrap().remove(0);
        fonts.luggage(&name)
    }

    #[test]
    fn a_font_travels_only_when_it_allows_that() {
        for (rights, travels) in [
            (0x0000, true),
            (0x0008, true),
            // Старые шрифты ставили несколько отметок сразу: действует самая мягкая.
            (0x000C, true),
            (0x0002, false),
            (0x0004, false),
            (0x0200, false),
        ] {
            let font = with_rights(rights);
            let expected = if travels {
                FontLuggage::Files(vec![FontFile {
                    bytes: font.clone(),
                    extension: "ttf",
                }])
            } else {
                FontLuggage::Forbidden
            };
            assert!(luggage(font) == expected, "права {rights:#06x}");
        }
    }

    #[test]
    fn the_built_in_font_and_an_unknown_one_are_told_apart() {
        let fonts = Fonts::new();
        assert_eq!(fonts.luggage(DEFAULT_FAMILY), FontLuggage::BuiltIn);
        assert_eq!(fonts.luggage("No Such Font"), FontLuggage::Missing);
    }
}
