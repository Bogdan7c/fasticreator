//! Библиотека ассетов: вкладки рейла и карточки-заглушки.
//! Реальных файлов нет, только нейтральные плейсхолдеры.

// Вкладка верхней полосы библиотеки: что показываем в сетке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем разделы библиотеки нейтральными именами.
pub enum LibraryTab {
    // Видео и картинки проекта.
    Media,
    // Музыка и звуки.
    Audio,
    // Заголовки и субтитры.
    Text,
    // Наклейки-фигурки без брендов.
    Stickers,
    // Видеоэффекты-пресеты.
    Effects,
    Transitions,
    Captions,
    Filters,
    // Тонкая настройка изображения.
    Adjustment,
}

// Реализация списка всех вкладок для верхней полосы.
impl LibraryTab {
    // Возвращаем все вкладки в порядке слева направо.
    pub fn all() -> Vec<Self> {
        // Собираем вектор из восьми разделов.
        vec![
            // Первый раздел медиа.
            Self::Media,
            // Второй раздел аудио.
            Self::Audio,
            // Третий раздел текст.
            Self::Text,
            // Четвёртый раздел наклейки.
            Self::Stickers,
            // Пятый раздел эффекты.
            Self::Effects,
            // Шестой раздел переходы.
            Self::Transitions,
            Self::Captions,
            Self::Filters,
            // Восьмой раздел настройка.
            Self::Adjustment,
        ]
    }
    // Русская подпись вкладки для кнопки верхней полосы.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту перечисления.
        match self {
            // Подпись для медиа.
            Self::Media => "Media",
            // Подпись для аудио.
            Self::Audio => "Audio",
            // Подпись для текста.
            Self::Text => "Text",
            // Подпись для наклеек.
            Self::Stickers => "Stickers",
            // Подпись для эффектов.
            Self::Effects => "Effects",
            // Подпись для переходов.
            Self::Transitions => "Transitions",
            Self::Captions => "Captions",
            Self::Filters => "Filters",
            // Подпись для настройки.
            Self::Adjustment => "Adjustment",
        }
    }
}

// Подраздел левой колонки библиотеки: откуда берём материал.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем источники материала нейтральными именами.
pub enum LibrarySection {
    // Файлы пользователя на диске.
    Local,
    // Кнопка ввоза новых файлов.
    Import,
    // Материалы, созданные помощником.
    Spaces,
    // Общая полка заготовок.
    Library,
}

// Реализация списка подразделов для левой колонки.
impl LibrarySection {
    // Возвращаем все подразделы сверху вниз.
    pub fn all() -> Vec<Self> {
        // Собираем вектор из четырёх источников.
        vec![
            // Локальные файлы.
            Self::Local,
            // Ввоз файлов.
            Self::Import,
            // Созданные помощником.
            Self::Spaces,
            // Общая полка.
            Self::Library,
        ]
    }
    // Русская подпись подраздела.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Подпись локальных.
            Self::Local => "Local",
            Self::Import => "Import",
            Self::Spaces => "Spaces",
            Self::Library => "Library",
        }
    }
}

// Карточка ассета: один прямоугольник в сетке библиотеки.
#[derive(Debug, Clone)]
// Объявляем публичную структуру карточки.
pub struct AssetCard {
    // Название плейсхолдера, например "Клип 1".
    pub name: String,
    // Длительность подписью, например "00:06".
    pub duration: String,
}

// Реализация конструктора карточки.
impl AssetCard {
    // Создаём карточку по имени и подписи длительности.
    pub fn new(name: &str, duration: &str) -> Self {
        // Собираем структуру с копиями строк.
        Self {
            // Копируем имя.
            name: name.to_string(),
            // Копируем подпись длительности.
            duration: duration.to_string(),
        }
    }
}

// Демо-набор карточек для выбранной вкладки.
pub fn demo_cards(
    tab: LibraryTab
) -> Vec<AssetCard> {
    // Выбираем шесть заглушек под смысл вкладки.
    match tab {
        // Для медиа показываем клипы.
        LibraryTab::Media => vec![
            // Одна карточка соответствует открытому в референсе исходному ролику.
            AssetCard::new("Charlie P...ance].mp4", "03:04"),
        ],
        // Для аудио показываем треки.
        LibraryTab::Audio => vec![
            // Первый трек музыки.
            AssetCard::new("Music 1", "00:11"),
            // Второй трек музыки.
            AssetCard::new("Music 2", "00:15"),
            // Первый звук.
            AssetCard::new("Sound 1", "00:02"),
            // Второй звук.
            AssetCard::new("Sound 2", "00:03"),
            // Голосовая запись.
            AssetCard::new("Voice 1", "00:07"),
            // Фоновая подложка.
            AssetCard::new("Bed 2", "00:20"),
        ],
        // Для остальных вкладок показываем пресеты.
        _ => vec![
            // Первый пресет.
            AssetCard::new("Preset 1", "00:02"),
            // Второй пресет.
            AssetCard::new("Preset 2", "00:02"),
            // Третий пресет.
            AssetCard::new("Preset 3", "00:03"),
            // Четвёртый пресет.
            AssetCard::new("Preset 4", "00:03"),
            // Пятый пресет.
            AssetCard::new("Preset 5", "00:04"),
            // Шестой пресет.
            AssetCard::new("Preset 6", "00:04"),
        ],
    }
}

// Тесты библиотеки: проверяем вкладки и карточки.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля библиотеки.
    use super::*;
    // Проверяем, что верхняя полоса содержит восемь разделов.
    #[test]
    // Тест полноты полосы библиотеки.
    fn strip_has_nine_tabs() {
        // Получаем список всех вкладок.
        let all = LibraryTab::all();
        // Утверждаем длину списка.
        assert_eq!(all.len(), 9);
    }
    // Проверяем, что левая колонка содержит четыре подраздела.
    #[test]
    // Тест полноты левой колонки.
    fn rail_has_four_sections() {
        // Получаем список всех подразделов.
        let all = LibrarySection::all();
        // Утверждаем длину списка.
        assert_eq!(all.len(), 4);
    }
    // Проверяем, что демо-карточки не пустые.
    #[test]
    // Тест наличия заглушек для сетки.
    fn demo_cards_are_not_empty() {
        // Запрашиваем карточки для медиа.
        let cards = demo_cards(LibraryTab::Media);
        // Утверждаем, что список не пуст.
        assert!(!cards.is_empty());
    }
}
