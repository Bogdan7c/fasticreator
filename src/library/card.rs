//! Что показывает библиотека: адреса карточек и факты о них.
//!
//! Библиотека собирает список **адресов** ([`CardKey`]), а не копий данных. Это не формальность:
//! карточка описывает чужое состояние — источник документа или строку очереди импорта, — поэтому
//! список заимствованных карточек нельзя хранить рядом с их владельцами (это был бы borrow
//! на самого себя). Адрес же — обычное значение, его можно держать в состоянии интерфейса
//! между кадрами и пересобирать без выделения памяти.
//!
//! Порядок такой:
//! 1. [`collect_cards`] отбирает адреса по вкладке, фильтру и поиску и расставляет их по порядку;
//! 2. [`resolve_card`] по адресу берёт факты у владельца — ровно те, что нужны отрисовке.
//!
//! Состояние карточки объясняет пользователю, чего ждать:
//! - `Queued` и `Probing` — файл ещё не стал источником, разбор идёт или ждёт очереди;
//! - `Ready` — источник в документе, материал доступен;
//! - `Offline` — источник в документе, а файл недоступен: монтаж цел, материала нет;
//! - `Failed` — разбор отказал, и карточка предлагает повтор.
//!
//! Адресация карточек — [`CardKey`], а не место в сетке: смена поиска или фильтра
//! не должна переназначать выделение на чужой файл.

// Импортируем сравнение для сортировки списка.
use core::cmp::Ordering;

// Импортируем устойчивый идентификатор источника.
use crate::model::ids::{CompoundId, MediaId, TableId};
// Импортируем вид материала, адрес содержимого и документ: факты карточки берутся у источника.
use crate::model::media::{MediaKind, PictureKey};
use crate::model::project::{ClipContent, Material, Project, SequenceId};
// Импортируем точное время: длительность источника — время документа.
use crate::model::time::Time;

// Импортируем очередь импорта и её строку.
use super::import::{ImportId, ImportJob, ImportQueue, ImportStatus};
// Импортируем запрос показа: поиск, фильтр и порядок.
use super::query::{CardFilter, LibraryQuery};
// Импортируем вкладку библиотеки: она решает, какие карточки допустимы.
use super::tab::LibraryTab;

// Адрес карточки в библиотеке.
//
// Готовая карточка адресуется источником документа, незавершённая — строкой очереди импорта.
// Пока файл разбирается, у него нет `MediaId`, и выдумывать его нельзя: идентификатором
// источника распоряжается документ, а не очередь импорта.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CardKey {
    // Карточка источника документа.
    Source(MediaId),
    // Карточка незавершённого импорта.
    Import(ImportId),
    Compound(CompoundId),
    Table(TableId),
}

impl CardKey {
    /// Как вещь карточки зовёт язык; у разбираемого файла имени ещё нет.
    pub fn named(self) -> Option<protocol::ObjectId> {
        use protocol::ObjectId as Name;
        match self {
            Self::Source(media) => Some(Name::Media(media.value())),
            Self::Compound(compound) => Some(Name::Compound(compound.value())),
            Self::Table(table) => Some(Name::Table(table.value())),
            Self::Import(_) => None,
        }
    }

    /// Что ставят в монтаж с этой карточки; у разбираемого файла материала ещё нет.
    pub const fn material(self) -> Option<Material> {
        match self {
            Self::Source(media) => Some(Material::Media(media)),
            Self::Compound(compound) => Some(Material::Compound(compound)),
            // Таблицу на дорожку не кладут: из неё делают диаграммы и ролики.
            Self::Import(_) | Self::Table(_) => None,
        }
    }
}

/// Что на карточке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    Media(MediaKind),
    Table { rows: usize, columns: usize },
}

// Состояние карточки: что происходит с файлом прямо сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardState {
    // Файл выбран, разбор ждёт своей очереди.
    Queued,
    // Файл разбирается: ответа ещё нет.
    Probing,
    // Источник в документе, материал доступен.
    Ready,
    // Источник в документе, но файл недоступен.
    Offline,
    // Разбор отказал: у карточки есть причина и предложение повторить.
    Failed {
        // Причина отказа, названная медиасервисом.
        reason: crate::media::MediaFailure,
    },
}

// Реализация чтения состояния карточки.
impl CardState {
    // Можно ли взять материал из этой карточки в монтаж.
    pub const fn is_usable(self) -> bool {
        // В монтаж годится готовый материал и недоступный файл: клип можно поставить,
        // а недоступность — факт окружения, о котором говорит состояние карточки.
        matches!(self, Self::Ready | Self::Offline)
    }
}

// Факты карточки, нужные отрисовке: берутся у владельца по адресу.
#[derive(Debug, Clone, Copy)]
pub struct CardEntry<'a> {
    // Адрес карточки: по нему её выделяют и перетаскивают.
    pub key: CardKey,
    // Адрес содержимого источника: идентификатор с ревизией привязки к файлу.
    //
    // Нужен именно здесь, а не в панели: по нему адресуется результат расчёта по источнику
    // (миниатюра, форма волны), и после relink прежний результат не должен быть выдан за новый.
    // У незавершённого импорта содержимого ещё нет, а составной клип показывает файл изнутри.
    pub picture: Option<PictureKey>,
    // Подпись карточки: имя источника или имя файла.
    pub name: &'a str,
    // Вид материала.
    pub kind: CardKind,
    // Длительность материала: у неразобранного файла её ещё нет.
    pub duration: Option<Time>,
    // Состояние карточки.
    pub state: CardState,
}

// Реализация чтения карточки.
impl CardEntry<'_> {
    // Отдаём источник карточки, если он уже в документе.
    pub const fn media(self) -> Option<MediaId> {
        match self.key {
            CardKey::Source(media) => Some(media),
            CardKey::Import(_) | CardKey::Compound(_) | CardKey::Table(_) => None,
        }
    }

    pub const fn compound(self) -> Option<CompoundId> {
        match self.key {
            CardKey::Compound(compound) => Some(compound),
            CardKey::Source(_) | CardKey::Import(_) | CardKey::Table(_) => None,
        }
    }

    pub const fn table(self) -> Option<TableId> {
        match self.key {
            CardKey::Table(table) => Some(table),
            _ => None,
        }
    }
    // Отдаём адрес содержимого карточки, если карточка уже относится к источнику документа.
    pub const fn picture_key(self) -> Option<PictureKey> {
        // Адрес содержимого есть только у готового источника.
        self.picture
    }

    // Отдаём строку импорта карточки, если она ещё не стала источником.
    pub const fn import(self) -> Option<ImportId> {
        // Незавершённая карточка адресуется строкой очереди.
        match self.key {
            // Источник документа не является строкой импорта.
            CardKey::Source(_) | CardKey::Compound(_) | CardKey::Table(_) => None,
            // Строка очереди импорта.
            CardKey::Import(id) => Some(id),
        }
    }
}

// Отбираем адреса карточек текущей вкладки в буфер вызывающего кода.
//
// Буфер переиспользуется: список пересобирается каждый кадр, но память под него берётся
// один раз. Порядок адресов задаётся запросом показа; поиск и фильтр отбрасывают лишнее.
// Недоступность источника приходит списком `unresolved`: она считается при открытии проекта,
// а не проверкой файловой системы на каждый кадр.
pub fn collect_cards(
    // Документ: источники берутся отсюда.
    document: &Project,
    // Очередь импорта: незавершённые файлы берутся отсюда.
    imports: &ImportQueue,
    // Вкладка: она решает, какие карточки допустимы.
    tab: LibraryTab,
    // Запрос показа: поиск, фильтр и порядок.
    query: &LibraryQuery,
    // Источники открытого проекта, файлы которых недоступны.
    unresolved: &[MediaId],
    // Буфер адресов: очищается и заполняется заново.
    out: &mut Vec<CardKey>,
) {
    // Прошлый кадр уже отрисован: список собирается заново.
    out.clear();
    // Вкладка без содержимого ничего не показывает: это честное пустое состояние,
    // а не «нет результатов поиска».
    if !tab.shows_sources() {
        // Дальше собирать нечего.
        return;
    }
    // Адреса источников документа, попавших под вкладку, фильтр и поиск.
    out.extend(
        document
            .media_sources()
            .iter()
            .filter(|source| tab.accepts(source.kind()))
            .filter(|source| !tab.mixes_kinds() || query.accepts_kind(source.kind()))
            .filter(|source| query.matches_name(source.name()))
            .map(|source| CardKey::Source(source.id())),
    );
    out.extend(
        document
            .compounds()
            .iter()
            .filter(|compound| {
                let kind = compound.streams().primary();
                tab.accepts(kind) && (!tab.mixes_kinds() || query.accepts_kind(kind))
            })
            .filter(|compound| query.matches_name(compound.name()))
            .map(|compound| CardKey::Compound(compound.id())),
    );
    // Таблицы — не звук и не картинка: их видно, пока вид материала не выбран.
    if tab.mixes_kinds() && query.filter == CardFilter::All {
        let tables = document.tables().iter();
        let found = tables.filter(|table| query.matches_name(table.name()));
        out.extend(found.map(|table| CardKey::Table(table.id())));
    }
    // Адреса незавершённых импортов: они ещё не источники документа.
    out.extend(
        imports
            .jobs()
            .iter()
            .filter(|job| tab.accepts(import_kind_hint(job)))
            .filter(|job| query.matches_name(job.name()))
            .map(|job| CardKey::Import(job.id())),
    );
    // Порядок задаёт запрос показа: одинаковый список должен выглядеть одинаково.
    if !matches!(query.sort, super::query::CardSort::Added) {
        // Сортировка сравнивает факты карточек, поэтому факты берутся по адресу.
        out.sort_by(|left, right| {
            // Сравниваем две карточки, разрешая их факты на месте.
            match (
                resolve_card(*left, document, imports, unresolved),
                resolve_card(*right, document, imports, unresolved),
            ) {
                // Обе карточки живы: порядок задаёт запрос.
                (Some(left), Some(right)) => query.compare(&left, &right),
                // Живая карточка идёт раньше исчезнувшей.
                (Some(_), None) => Ordering::Less,
                // Исчезнувшая карточка уходит в конец.
                (None, Some(_)) => Ordering::Greater,
                // Пропавшие карточки между собой равны: порядок задаёт адрес.
                (None, None) => left.cmp(right),
            }
        });
    }
}

// Берём факты карточки по её адресу.
//
// `None` означает, что адрес устарел: источник ушёл из документа или строка импорта закрылась.
pub fn resolve_card<'a>(
    // Адрес карточки.
    key: CardKey,
    // Документ: источник ищется в нём.
    document: &'a Project,
    // Очередь импорта: строка ищется в ней.
    imports: &'a ImportQueue,
    // Источники открытого проекта, файлы которых недоступны.
    unresolved: &[MediaId],
) -> Option<CardEntry<'a>> {
    // Разбираем адрес по видам.
    match key {
        // Карточка источника документа: факты берутся у самого источника.
        CardKey::Source(media) => {
            // Источник мог уйти из документа: тогда адрес устарел.
            let source = document.media_source(media)?;
            // Недоступность файла называет поток работы с файлом: он считает её при открытии
            // проекта, где путь источника или отсутствует, или не указывает на существующий файл.
            //
            // Источник без пути сам по себе недоступным не считается: так выглядят материалы
            // наборов данных, у которых файла нет по замыслу сценария. Проверять файловую
            // систему на каждом кадре здесь нельзя, поэтому решение приходит готовым списком.
            let offline = unresolved.contains(&media);
            // Собираем факты карточки.
            Some(CardEntry {
                // Адрес карточки — идентификатор источника.
                key,
                // Адрес содержимого: ревизия привязки к файлу входит в адрес результата.
                picture: Some(source.picture_key()),
                // Подпись — имя источника.
                name: source.name(),
                // Вид материала берётся у источника.
                kind: CardKind::Media(source.kind()),
                // Длительность подтверждена разбором и лежит в документе.
                duration: Some(source.duration()),
                // Состояние: файл на месте или недоступен.
                state: if offline {
                    CardState::Offline
                } else {
                    CardState::Ready
                },
            })
        }
        CardKey::Compound(id) => {
            let compound = document.compound(id)?;
            Some(CardEntry {
                key,
                picture: cover(document, id),
                name: compound.name(),
                kind: CardKind::Media(compound.streams().primary()),
                duration: Some(compound.length()),
                state: CardState::Ready,
            })
        }
        CardKey::Table(id) => {
            let table = document.tables().get(id)?;
            let sheet = table.sheet();
            Some(CardEntry {
                key,
                picture: None,
                name: table.name(),
                kind: CardKind::Table {
                    rows: sheet.rows().len(),
                    columns: sheet.columns().len(),
                },
                duration: None,
                state: CardState::Ready,
            })
        }
        // Карточка незавершённого импорта: факты берутся у строки очереди.
        CardKey::Import(id) => {
            // Строка могла закрыться: файл стал источником или импорт отменили.
            let job = imports.get(id)?;
            // Собираем факты карточки по данным строки.
            Some(CardEntry {
                // Адрес карточки — идентификатор строки.
                key,
                // Содержимого ещё нет: строка импорта не является источником документа.
                picture: None,
                // Подпись — имя выбранного файла.
                name: job.name(),
                // Вид для отрисовки берётся из имени файла лишь как подсказка для значка:
                // подтверждённый вид назовёт разбор, а до него карточка не утверждает кодек.
                kind: CardKind::Media(import_kind_hint(job)),
                // Длительность появится после разбора: выдумывать её нельзя.
                duration: None,
                // Состояние строки.
                state: import_state(job),
            })
        }
    }
}

/// Чем показать составной клип: первым по времени файлом нужного вида из его содержимого.
fn cover(document: &Project, compound: CompoundId) -> Option<PictureKey> {
    let kind = document.compound(compound)?.streams().primary();
    let montage = document.montage(SequenceId::Compound(compound))?;
    let mut clips: Vec<_> = montage
        .clips()
        .filter(|clip| clip.stream() == kind)
        .collect();
    clips.sort_by_key(|clip| clip.start());
    clips.into_iter().find_map(|clip| match clip.content() {
        ClipContent::Media(media) => document
            .media_source(*media)
            .map(|found| found.picture_key()),
        ClipContent::Compound(inner) => cover(document, *inner),
        ClipContent::Text { .. }
        | ClipContent::Shape(_)
        | ClipContent::Simulation(_)
        | ClipContent::Matter
        | ClipContent::Instrument(_)
        | ClipContent::Adjustment
        | ClipContent::Group { .. }
        | ClipContent::Force => None,
    })
}

// Переводим состояние строки импорта в состояние карточки.
pub(super) fn import_state(job: &ImportJob) -> CardState {
    // Разбираем состояние строки.
    match job.status() {
        // Файл ждёт очереди.
        ImportStatus::Queued => CardState::Queued,
        // Файл разбирается.
        ImportStatus::Probing => CardState::Probing,
        // Разбор отказал: карточка объяснит причину.
        ImportStatus::Failed { reason } => CardState::Failed { reason },
    }
}

// Вид незавершённого импорта: подсказка для отрисовки, а не подтверждённый кодек.
fn import_kind_hint(job: &ImportJob) -> MediaKind {
    // Расширение имени используется только как подсказка для значка: подтверждает вид разбор.
    let name = job.name().to_ascii_lowercase();
    // Звуковые расширения рисуются звуковым значком.
    if name.ends_with(".wav") || name.ends_with(".mp3") || name.ends_with(".m4a") {
        // Файл похож на звук.
        MediaKind::Audio
    } else {
        // Остальные файлы рисуются видеозначком до подтверждения разбора.
        MediaKind::Video
    }
}

// Сравниваем строки без учёта регистра, не выделяя память под копии.
//
// Сортировка по имени идёт по каждой карточке, поэтому копии имён в нижнем регистре
// были бы лишними: сравнение разворачивает символы на ходу и подходит для любых языков.
pub(super) fn compare_names(left: &str, right: &str) -> Ordering {
    // Разворачиваем обе строки в символы нижнего регистра по мере сравнения.
    let mut left_chars = left.chars().flat_map(char::to_lowercase);
    // Вторая сторона сравнения.
    let mut right_chars = right.chars().flat_map(char::to_lowercase);
    // Сравниваем символ за символом до первого различия.
    loop {
        // Берём очередные символы обеих сторон.
        match (left_chars.next(), right_chars.next()) {
            // Обе строки кончились: они равны.
            (None, None) => return Ordering::Equal,
            // Левая строка короче и является её началом: она идёт первой.
            (None, Some(_)) => return Ordering::Less,
            // Правая строка короче.
            (Some(_), None) => return Ordering::Greater,
            // Символы различаются: отдаём порядок символов.
            (Some(left), Some(right)) if left != right => return left.cmp(&right),
            // Символы совпали: идём дальше.
            (Some(_), Some(_)) => continue,
        }
    }
}

// Тесты карточек и порядка списка: собирается только для cargo test.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля карточек.
    use super::*;

    // Проверяем, что сравнение имён не зависит от регистра и раскладывает префикс первым.
    #[test]
    fn names_compare_without_registers() {
        // Одинаковые слова в разном регистре равны.
        assert_eq!(compare_names("Shot.MP4", "shot.mp4"), Ordering::Equal);
        // Префикс идёт раньше своего продолжения.
        assert_eq!(compare_names("clip", "clip-2"), Ordering::Less);
        // Пустое имя идёт раньше непустого.
        assert_eq!(compare_names("", "a"), Ordering::Less);
    }
}
