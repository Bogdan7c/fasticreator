//! Шрифты для надписей: сначала те, что есть на компьютере, а чего нет — заменяет запасной.
//!
//! Без замены надпись пропала бы молча. Поэтому запасной шрифт приходит вместе с просьбой прочитать файл,
//! а имена заменённых уходят наружу: о них скажут человеку.
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};
use usvg::{
    Font, FontData, FontFamily, FontKey, FontResolver, FontdbResolver,
    fontdb::{Database, Family, Query, Source},
};

/// Шрифты сверх системных.
#[derive(Clone, Debug)]
pub struct SpareFonts {
    /// Файл шрифта, которым заменяют всё, чего нет.
    pub spare: &'static [u8],
    /// Имена, под которыми он известен. В файлах его зовут по-разному, и это не замена.
    pub names: &'static [&'static str],
    /// Папка со шрифтами, которые добавил человек.
    pub folder: Option<PathBuf>,
}

pub(crate) struct Fonts {
    known: FontdbResolver,
    /// Семейства, которые есть. Нужны, чтобы отличить настоящий шрифт от замены.
    families: BTreeSet<String>,
    spare_names: &'static [&'static str],
    replaced: Mutex<BTreeSet<String>>,
}

impl Fonts {
    pub(crate) fn new(fonts: &SpareFonts) -> Self {
        let mut database = Database::new();
        database.load_system_fonts();
        if let Some(folder) = &fonts.folder {
            database.load_fonts_dir(folder);
        }
        let spare = Source::Binary(Arc::new(fonts.spare));
        let loaded = database.load_font_source(spare);
        let spare = loaded.first().and_then(|id| database.face(*id));
        let spare = spare.and_then(|face| face.families.first());
        if let Some((name, _)) = spare.cloned() {
            stand_in(&mut database, &name);
        }
        let families = database.faces().flat_map(|face| &face.families);
        Self {
            families: families.map(|(name, _)| name.to_lowercase()).collect(),
            known: FontdbResolver::new(move || database),
            spare_names: fonts.names,
            replaced: Mutex::default(),
        }
    }

    /// Шрифты, которых не нашлось: их надписи набраны другими.
    pub(crate) fn replaced(self) -> BTreeSet<String> {
        self.replaced
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn has(&self, name: &str) -> bool {
        self.families.contains(&name.to_lowercase())
            || self
                .spare_names
                .iter()
                .any(|own| own.eq_ignore_ascii_case(name))
    }
}

/// Общие имена вроде «sans-serif» указывают на запасной шрифт там, где система своего не назвала.
fn stand_in(database: &mut Database, spare: &str) {
    let is_missing = |database: &Database, family: Family<'_>| {
        let query = Query {
            families: &[family],
            ..Query::default()
        };
        database.query(&query).is_none()
    };
    if is_missing(database, Family::Serif) {
        database.set_serif_family(spare);
    }
    if is_missing(database, Family::SansSerif) {
        database.set_sans_serif_family(spare);
    }
    if is_missing(database, Family::Monospace) {
        database.set_monospace_family(spare);
    }
    if is_missing(database, Family::Cursive) {
        database.set_cursive_family(spare);
    }
    if is_missing(database, Family::Fantasy) {
        database.set_fantasy_family(spare);
    }
}

impl FontResolver for Fonts {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        // Человек звал первый из списка; остальные — чем его заменить.
        if let Some(FontFamily::Named(name)) = font.families().first()
            && !self.has(name)
        {
            let mut replaced = self.replaced.lock().unwrap_or_else(PoisonError::into_inner);
            replaced.insert(name.clone());
        }
        self.known.select_font(font)
    }

    fn select_fallback(&self, letter: char, font: &Font, used: &[FontKey]) -> Option<FontKey> {
        self.known.select_fallback(letter, font, used)
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        self.known.load(key)
    }
}
