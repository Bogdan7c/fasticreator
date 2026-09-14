//! Запрос показа библиотеки: поиск, фильтр по типу, порядок и вид списка.
//!
//! Запрос — это состояние интерфейса, а не документа: он живёт в `state::LibraryState`
//! и никогда не попадает в файл проекта. Здесь же лежит чистый ответ на вопросы «подходит ли
//! карточка» и «какая из двух карточек идёт первой»: панель ничего не решает сама,
//! поэтому правила списка проверяются без окна.

// Импортируем сравнение для порядка карточек.
use core::cmp::Ordering;

// Импортируем вид материала: фильтр по типу говорит на его языке.
use crate::model::media::MediaKind;

// Импортируем карточку и её адрес: порядок сравнивает карточки по имени и длительности.
use super::card::{CardEntry, compare_names};

// Фильтр по типу материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardFilter {
    // Показывать материал всех видов.
    All,
    // Только видео.
    Video,
    // Только звук.
    Audio,
}

// Реализация списка фильтров и подписей.
impl CardFilter {
    // Все фильтры в порядке строки меню: массив, чтобы панель не выделяла память каждый кадр.
    pub const ALL: [Self; 3] = [
        // Все виды.
        Self::All,
        // Только видео.
        Self::Video,
        // Только звук.
        Self::Audio,
    ];

    // Подпись фильтра: она же подпись кнопки в панели.
    pub const fn label(self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Все виды материала.
            Self::All => "All",
            // Только видео.
            Self::Video => "Video",
            // Только звук.
            Self::Audio => "Audio",
        }
    }

    // Принимает ли фильтр материал этого вида.
    pub const fn accepts(self, kind: MediaKind) -> bool {
        // Разбираем фильтр по видам.
        match self {
            // Без фильтра проходит любой материал.
            Self::All => true,
            // Фильтр видео пропускает только видео.
            Self::Video => matches!(kind, MediaKind::Video),
            // Фильтр звука пропускает только звук.
            Self::Audio => matches!(kind, MediaKind::Audio),
        }
    }
}

// Порядок карточек в списке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardSort {
    // По времени появления: источники — в порядке добавления, импорты — в порядке выбора.
    Added,
    // По имени без учёта регистра.
    Name,
    // По длительности: короткие первыми, неразобранные файлы последними.
    Duration,
}

// Реализация списка порядков и подписей.
impl CardSort {
    // Все порядки в порядке строки меню.
    pub const ALL: [Self; 3] = [
        // По появлению в проекте.
        Self::Added,
        // По имени.
        Self::Name,
        // По длительности.
        Self::Duration,
    ];

    // Подпись порядка: она же подпись строки меню.
    pub const fn label(self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Порядок появления.
            Self::Added => "Added",
            // Порядок по имени.
            Self::Name => "Name",
            // Порядок по длительности.
            Self::Duration => "Duration",
        }
    }
}

// Вид списка карточек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardView {
    // Сетка миниатюр: несколько карточек в ряду.
    Grid,
    // Список: одна карточка в ряду, подробная подпись.
    List,
}

// Реализация переключения вида.
impl CardView {
    // Обратный вид: им работает кнопка переключения.
    pub const fn toggled(self) -> Self {
        // Меняем сетку на список и наоборот.
        match self {
            // Сетка становится списком.
            Self::Grid => Self::List,
            // Список становится сеткой.
            Self::List => Self::Grid,
        }
    }
}

// Запрос показа библиотеки: всё, что пользователь настроил в панели.
#[derive(Debug, Clone)]
pub struct LibraryQuery {
    // Строка поиска по имени файла.
    pub search: String,
    // Фильтр по типу материала.
    pub filter: CardFilter,
    // Порядок карточек.
    pub sort: CardSort,
    // Вид списка.
    pub view: CardView,
}

// Реализация начального запроса и правил отбора.
impl Default for LibraryQuery {
    // Новый запрос ничего не ищет и ничего не фильтрует.
    fn default() -> Self {
        // Собираем спокойные стартовые значения.
        Self {
            // Поиск пуст: показаны все карточки вкладки.
            search: String::new(),
            // Фильтр по типу не сужает список.
            filter: CardFilter::All,
            // Порядок появления совпадает с порядком выбора файлов.
            sort: CardSort::Added,
            // Библиотека открывается сеткой.
            view: CardView::Grid,
        }
    }
}

// Реализация правил отбора и порядка.
impl LibraryQuery {
    // Идёт ли поиск: пустая строка ничего не ищет.
    pub fn is_searching(&self) -> bool {
        // Поиск считается заданным, если в нём есть непробельные символы.
        !self.search.trim().is_empty()
    }

    // Принимает ли фильтр материал этого вида.
    pub fn accepts_kind(&self, kind: MediaKind) -> bool {
        // Решение принимает фильтр: у него одно место правила.
        self.filter.accepts(kind)
    }

    // Подходит ли карточка по имени под строку поиска.
    pub fn matches_name(&self, name: &str) -> bool {
        // Поиск по подстроке без учёта регистра: пустая строка пропускает всё.
        contains_ignore_case(name, &self.search)
    }

    // Сравниваем две карточки в выбранном порядке.
    //
    // Сравнение всегда завершается одним и тем же ответом: при равных ключах порядок
    // определяется адресом карточки, поэтому список не «дышит» между кадрами.
    pub fn compare(&self, left: &CardEntry<'_>, right: &CardEntry<'_>) -> Ordering {
        // Порядок задаёт выбранный вид сортировки.
        match self.sort {
            // По появлению: порядок задан сборкой списка, его не меняем.
            CardSort::Added => Ordering::Equal,
            // По имени: регистр не важен.
            CardSort::Name => compare_names(left.name, right.name)
                // Равные имена разводим адресом карточки.
                .then_with(|| left.key.cmp(&right.key)),
            // По длительности: короткие первыми.
            CardSort::Duration => match (left.duration, right.duration) {
                // Обе длительности известны: сравниваем время.
                (Some(left_time), Some(right_time)) => left_time
                    .cmp(&right_time)
                    // Равные длительности разводим адресом карточки.
                    .then_with(|| left.key.cmp(&right.key)),
                // Неразобранный файл уходит в конец: у него длительности ещё нет.
                (None, Some(_)) => Ordering::Greater,
                // Известная длительность идёт раньше неизвестной.
                (Some(_), None) => Ordering::Less,
                // Обе длительности неизвестны: остаётся порядок адресов.
                (None, None) => Ordering::Equal,
            },
        }
    }
}

// Ищем подстроку без учёта регистра, не выделяя память под копии строк.
//
// Поиск идёт по каждому началу в строке: сравнение разворачивает символы обеих сторон на ходу
// и останавливается на первом различии. Так поиск не зависит от языка и не копирует имя карточки
// в нижний регистр на каждом кадре.
fn contains_ignore_case(haystack: &str, needle: &str) -> bool {
    // Пробелы вокруг иглы не считаются частью поиска.
    let needle = needle.trim();
    // Пустая игла находится в любом стоге.
    if needle.is_empty() {
        // Искать нечего: карточка проходит.
        return true;
    }
    // Перебираем начала возможного совпадения: срез всегда идёт по границе символа.
    haystack
        // Индекс каждого символа — допустимое начало среза.
        .char_indices()
        // Пробуем совпадение с каждого начала.
        .any(|(start, _)| {
            // Срез от начала до конца строки: по нему сравниваем префикс.
            haystack
                .get(start..)
                // Сравнение префикса без учёта регистра.
                .is_some_and(|tail| starts_with_ignore_case(tail, needle))
        })
}

// Проверяем, начинается ли строка с иглы без учёта регистра.
fn starts_with_ignore_case(haystack: &str, needle: &str) -> bool {
    // Разворачиваем обе стороны в символы нижнего регистра по мере сравнения.
    let mut haystack_chars = haystack.chars().flat_map(char::to_lowercase);
    // Игла разворачивается тем же правилом.
    let mut needle_chars = needle.chars().flat_map(char::to_lowercase);
    // Сравниваем символ за символом, пока в игле есть что сравнивать.
    loop {
        // Берём очередной символ иглы.
        match needle_chars.next() {
            // Игла кончилась: стог начинается с неё.
            None => return true,
            // Сравниваем символ иглы с символом стога.
            Some(needle_char) => match haystack_chars.next() {
                // Символы совпали: идём дальше.
                Some(haystack_char) if haystack_char == needle_char => continue,
                // Символ различается или стог короче иглы.
                _ => return false,
            },
        }
    }
}

// Тесты запроса показа: фильтр, поиск и порядок.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля запроса.
    use super::*;

    // Проверяем, что фильтр по типу различает виды материала.
    #[test]
    fn filter_selects_one_kind() {
        // Без фильтра проходит любой материал.
        assert!(CardFilter::All.accepts(MediaKind::Video));
        assert!(CardFilter::All.accepts(MediaKind::Audio));
        // Фильтр видео не пропускает звук.
        assert!(CardFilter::Video.accepts(MediaKind::Video));
        assert!(!CardFilter::Video.accepts(MediaKind::Audio));
        // Фильтр звука не пропускает видео.
        assert!(CardFilter::Audio.accepts(MediaKind::Audio));
        assert!(!CardFilter::Audio.accepts(MediaKind::Video));
    }

    // Проверяем поиск по имени: регистр не важен, пустая строка ничего не ищет.
    #[test]
    fn search_ignores_registers_and_empty_queries() {
        // Пустой поиск пропускает всё.
        let empty = LibraryQuery::default();
        assert!(!empty.is_searching());
        assert!(empty.matches_name("Clip 1.mp4"));
        // Поиск по части имени работает без учёта регистра.
        let query = LibraryQuery {
            // Ищем фрагмент в другом регистре.
            search: "INTERVIEW".to_string(),
            // Остальные настройки не влияют на поиск.
            ..LibraryQuery::default()
        };
        assert!(query.is_searching());
        assert!(query.matches_name("interview.mp4"));
        // Несовпадающее имя не проходит.
        assert!(!query.matches_name("voice.wav"));
        // Поиск из пробелов не считается заданным.
        let blanks = LibraryQuery {
            // Строка поиска состоит из пробелов.
            search: "   ".to_string(),
            // Остальные настройки по умолчанию.
            ..LibraryQuery::default()
        };
        assert!(!blanks.is_searching());
        assert!(blanks.matches_name("Clip 1.mp4"));
    }

    // Проверяем, что вид списка переключается в обе стороны.
    #[test]
    fn view_toggles_between_grid_and_list() {
        // Сетка становится списком, список — сеткой.
        assert_eq!(CardView::Grid.toggled(), CardView::List);
        assert_eq!(CardView::List.toggled(), CardView::Grid);
    }
}
