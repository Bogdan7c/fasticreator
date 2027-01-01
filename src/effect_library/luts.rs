//! Таблицы цвета `.cube` в папке эффектов.
//!
//! Скачанный набор кладут целиком, как он распакован, поэтому таблицы ищутся и во вложенных
//! папках. Сами числа здесь не читаются: в наборе бывают сотни таблиц по нескольку мегабайт, а
//! нужна из них обычно одна.
use std::{
    collections::{HashSet, hash_map::DefaultHasher},
    hash::{Hash as _, Hasher as _},
    os::unix::fs::MetadataExt as _,
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

/// Больше таблиц библиотека не показывает: искать среди них глазами уже нельзя.
pub const MAX_LUTS: usize = 1000;
const EXTENSION: &str = "cube";
/// Столько папок хватает любому набору; случайная ссылка на весь диск обход не остановит.
const MAX_FOLDERS: usize = 2000;

/// Одна версия одного файла: правка даёт другой ключ, и плитка рисуется заново.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LutKey(u64);

impl LutKey {
    fn new(path: &Path, bytes: u64, changed: Option<SystemTime>) -> Self {
        let mut hasher = DefaultHasher::new();
        (path, bytes, changed).hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// Таблица, которую положил пользователь.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnLut {
    key: LutKey,
    name: String,
    /// Сколько байт в начале имени общие со всем набором.
    shared: usize,
    /// Папка набора. `None` — файл лежит сам по себе.
    pack: Option<String>,
    /// Где лежит внутри папки эффектов, вместе с расширением: такого имени у двух таблиц не бывает.
    place: String,
    path: PathBuf,
}

impl OwnLut {
    pub const fn key(&self) -> LutKey {
        self.key
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Подпись на плитке: в наборе имена начинаются одинаково, и различает их только конец.
    pub fn label(&self) -> &str {
        self.name.get(self.shared..).unwrap_or(&self.name)
    }

    pub fn pack(&self) -> Option<&str> {
        self.pack.as_deref()
    }

    /// Место внутри папки: через косую черту, на какой бы системе она ни была.
    pub fn place(&self) -> &str {
        &self.place
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Место файла внутри папки `root`.
fn place_in(root: &Path, path: &Path) -> String {
    let parts = path.strip_prefix(root).unwrap_or(path).iter();
    let parts: Vec<_> = parts.map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

/// Все таблицы папки: сначала отдельные, затем наборы по алфавиту.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnLuts {
    found: Vec<OwnLut>,
    has_more: bool,
}

impl OwnLuts {
    pub fn all(&self) -> &[OwnLut] {
        &self.found
    }

    pub fn get(&self, key: LutKey) -> Option<&OwnLut> {
        self.found.iter().find(|lut| lut.key == key)
    }

    /// Таблиц больше [`MAX_LUTS`], и показаны не все.
    pub const fn has_more(&self) -> bool {
        self.has_more
    }
}

/// Один обход.
#[derive(Default)]
struct Walk {
    luts: OwnLuts,
    /// Папки, в которые заглянули: перемены надо ждать в каждой.
    folders: Vec<PathBuf>,
}

/// Обходит папку `root`. Недоступная вложенная папка пропускается: остальные от неё не зависят.
fn walk(root: &Path) -> Walk {
    let mut folders = Vec::new();
    let mut luts = OwnLuts::default();
    let mut waiting = vec![(root.to_owned(), None)];
    // Ссылка может вести обратно, поэтому папки различаются не по пути, а по месту на диске.
    let place = |facts: &std::fs::Metadata| (facts.dev(), facts.ino());
    let mut visited: HashSet<_> = std::fs::metadata(root).iter().map(place).collect();
    while let Some((folder, pack)) = waiting.pop() {
        if visited.len() > MAX_FOLDERS {
            luts.has_more = true;
            break;
        }
        // В папке с описанием лежит эффект, и файлы в ней — дело его автора.
        if folder.join(super::reading::DESCRIPTION).exists() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        folders.push(folder);
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(facts) = std::fs::metadata(&path) else {
                continue;
            };
            if facts.is_dir() {
                if visited.insert(place(&facts)) {
                    let pack = pack.clone().or_else(|| Some(name.into_owned()));
                    waiting.push((path, pack));
                }
            } else if facts.is_file() && is_table(&path) {
                luts.found.push(OwnLut {
                    key: LutKey::new(&path, facts.len(), facts.modified().ok()),
                    name: path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    shared: 0,
                    pack: pack.clone(),
                    place: place_in(root, &path),
                    path,
                });
            }
        }
    }
    let order = |lut: &OwnLut| (lut.pack.clone(), lut.name.to_lowercase(), lut.path.clone());
    luts.found.sort_by_cached_key(order);
    if luts.found.len() > MAX_LUTS {
        luts.found.truncate(MAX_LUTS);
        luts.has_more = true;
    }
    let packs = luts.found.chunk_by_mut(|a, b| a.pack == b.pack);
    for pack in packs.filter(|pack| pack[0].pack.is_some()) {
        let shared = shared_beginning(pack);
        for lut in pack {
            lut.shared = shared;
        }
    }
    Walk { luts, folders }
}

/// Имена не длиннее помещаются на плитку целиком.
const FITTING_NAME: usize = 18;

/// Длина начала, одинакового у всех имён набора. Обрывается на разделителе: слова не режутся.
fn shared_beginning(pack: &[OwnLut]) -> usize {
    let [first, others @ ..] = pack else {
        return 0;
    };
    let fits = |lut: &OwnLut| lut.name.chars().count() <= FITTING_NAME;
    if others.is_empty() || pack.iter().all(fits) {
        return 0;
    }
    let separators = first.name.char_indices().rev();
    separators
        .filter(|(_, letter)| matches!(letter, '_' | '-' | ' '))
        .map(|(at, letter)| at + letter.len_utf8())
        .find(|&end| {
            let start = &first.name[..end];
            pack.iter()
                .all(|lut| lut.name.len() > end && lut.name.starts_with(start))
        })
        .unwrap_or(0)
}

/// Таблицы папки между обходами.
///
/// Набор бывает большим, а папка — ссылкой на сетевой диск, поэтому обход тем реже, чем он дольше.
pub(super) struct LutWatch {
    known: Walk,
    next: Instant,
    /// Прошлый взгляд пришёлся на отдых, и новых таблиц он не увидел бы.
    was_resting: bool,
}

/// Во сколько раз отдых длиннее обхода: слежение занимает не больше сотой доли времени.
const REST: u32 = 100;

impl LutWatch {
    pub(super) fn new() -> Self {
        Self {
            known: Walk::default(),
            next: Instant::now(),
            was_resting: false,
        }
    }

    /// Следующий взгляд обойдёт папку, сколько бы ни оставалось отдыхать.
    pub(super) fn rest_is_over(&mut self) {
        self.next = Instant::now();
    }

    pub(super) fn folders(&self) -> impl Iterator<Item = &Path> {
        self.known.folders.iter().map(PathBuf::as_path)
    }

    /// Когда обойдут снова, если прошлый взгляд пришёлся на отдых.
    pub(super) fn next_walk(&self) -> Option<Instant> {
        self.was_resting.then_some(self.next)
    }

    pub(super) fn look(&mut self, root: &Path) -> OwnLuts {
        let start = Instant::now();
        self.was_resting = start < self.next;
        if !self.was_resting {
            self.known = walk(root);
            let end = Instant::now();
            self.next = end + (end - start).saturating_mul(REST);
        }
        self.known.luts.clone()
    }
}

pub(crate) fn is_table(path: &Path) -> bool {
    let extension = path.extension();
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn find(root: &Path) -> OwnLuts {
        walk(root).luts
    }

    fn put(folder: &TempDir, file: &str, text: &str) {
        let path = folder.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn single_tables_come_first_and_packs_keep_their_names() {
        let folder = TempDir::new("own-luts");
        for file in [
            "Warm.CUBE",
            "Fuji pack/F-Log/b.cube",
            "Fuji pack/F-Log2/a.cube",
            "Fuji pack/readme.txt",
            ".trash/old.cube",
            "flare/effect.toml",
            "flare/table.cube",
        ] {
            put(&folder, file, "");
        }
        let luts = find(folder.path());
        let shown = luts.all().iter().map(|lut| (lut.pack(), lut.name()));
        let pack = Some("Fuji pack");
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [(None, "Warm"), (pack, "a"), (pack, "b")]
        );
        assert!(!luts.has_more());
    }

    #[test]
    fn labels_of_a_pack_show_what_differs() {
        let folder = TempDir::new("own-luts-labels");
        for file in [
            "Loose_look_with_a_long_name_1.cube",
            "Loose_look_with_a_long_name_2.cube",
            "Fuji/XH2S_FLog2_FGamut_to_ETERNA-BB_BT.709.cube",
            "Fuji/XH2S_FLog2_FGamut_to_ETERNA_BT.709.cube",
            "Fuji/XH2S_FLog2_FGamut_to_WDR_BT.709.cube",
            "Short/Warm 1.cube",
            "Short/Warm 2.cube",
        ] {
            put(&folder, file, "");
        }
        let luts = find(folder.path());
        let labels = luts.all().iter().map(OwnLut::label).collect::<Vec<_>>();
        let expected = [
            "Loose_look_with_a_long_name_1",
            "Loose_look_with_a_long_name_2",
            "ETERNA-BB_BT.709",
            "ETERNA_BT.709",
            "WDR_BT.709",
            "Warm 1",
            "Warm 2",
        ];
        assert_eq!(labels, expected);
    }

    #[test]
    fn an_edited_table_is_another_table() {
        let folder = TempDir::new("own-luts-edited");
        put(&folder, "look.cube", "one");
        let before = find(folder.path());
        assert_eq!(before, find(folder.path()));
        put(&folder, "look.cube", "other");
        let after = find(folder.path());
        assert_ne!(before.all()[0].key(), after.all()[0].key());
        assert!(after.get(before.all()[0].key()).is_none());
    }

    #[test]
    fn a_folder_that_links_to_itself_ends() {
        let folder = TempDir::new("own-luts-loop");
        put(&folder, "pack/look.cube", "");
        std::os::unix::fs::symlink(folder.path(), folder.path().join("pack/again")).unwrap();
        assert_eq!(find(folder.path()).all().len(), 1);
    }
}
