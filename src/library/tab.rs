//! Вкладки и подразделы библиотеки: словарь левой панели.
//!
//! Здесь только перечисления и их подписи: ни документ, ни состояние интерфейса сюда
//! не заглядывают. Вкладка решает, какие материалы в ней допустимы (`media_kind`), а подпись
//! вкладки совпадает с тем, как она называется в окне.

// Импортируем вид материала: вкладка сама говорит, какой материал показывает.
use crate::model::{effects::EffectCategory, media::MediaKind};

// Вкладка верхней полосы библиотеки: что показываем в сетке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryTab {
    // Видео и картинки проекта.
    Media,
    // Музыка и звуки.
    Audio,
    // Ручной текст.
    Text,
    /// Фигуры.
    Graphics,
    /// Эффекты и переходы.
    Effects,
    // Субтитры.
    Subtitles,
    // Цветовые фильтры.
    Color,
}

// Реализация списка всех вкладок для верхней полосы.
impl LibraryTab {
    // Все вкладки в порядке слева направо: массив, а не вектор.
    //
    // Так список не выделяет память каждый кадр: полоса вкладок обходит его по ссылке.
    pub const ALL: [Self; 7] = [
        // Видео и картинки.
        Self::Media,
        // Музыка и звуки.
        Self::Audio,
        // Ручной текст.
        Self::Text,
        Self::Graphics,
        Self::Effects,
        Self::Subtitles,
        // Фильтры.
        Self::Color,
    ];

    // Подпись вкладки для кнопки верхней полосы.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту перечисления.
        match self {
            // Подпись для медиа.
            Self::Media => "Media",
            // Подпись для аудио.
            Self::Audio => "Audio",
            // Подпись для текста.
            Self::Text => "Text",
            Self::Graphics => "Graphics",
            // Подпись для эффектов.
            Self::Effects => "Effects",
            // Подпись для подписей.
            Self::Subtitles => "Captions",
            // Подпись для фильтров.
            Self::Color => "Color",
        }
    }

    /// Подсказка поиска называет то, что лежит на вкладке: поиск идёт только по ней.
    pub const fn search_hint(self) -> &'static str {
        match self {
            Self::Media => "Search media",
            Self::Audio => "Search audio",
            Self::Text => "Search text",
            Self::Graphics => "Search graphics",
            Self::Effects => "Search effects and transitions",
            Self::Subtitles => "Search captions",
            Self::Color => "Search color",
        }
    }

    /// Есть ли что отбирать по виду материала. На вкладке звука вид и так один: выбранный на
    /// соседней вкладке фильтр видео спрятал бы на ней всё.
    pub const fn mixes_kinds(self) -> bool {
        matches!(self, Self::Media)
    }

    // Показывает ли вкладка источники документа вообще.
    //
    pub const fn shows_sources(self) -> bool {
        // Источники показывают только две вкладки: медиа и звук.
        matches!(self, Self::Media | Self::Audio)
    }

    // Принимает ли вкладка материал этого вида.
    //
    // Вкладка медиа — дом импортированных файлов, поэтому принимает и видео, и звук:
    // так в ней видно всё, что пользователь принёс в проект. Вкладка звука — тот же реестр,
    // суженный до звукового материала.
    pub const fn accepts(self, kind: MediaKind) -> bool {
        // Разбираем вкладку по видам.
        match self {
            // Медиа принимает любой материал проекта.
            Self::Media => true,
            // Звук принимает только звуковое содержимое.
            Self::Audio => matches!(kind, MediaKind::Audio),
            // Остальные вкладки ждут своего содержимого.
            _ => false,
        }
    }
}

/// Какие плитки вкладки эффектов показать. Переходы нужны часто, а лежат ниже эффектов: до них
/// один щелчок, а не прокрутка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EffectShelf {
    #[default]
    All,
    Picture,
    Transitions,
    Sound,
}

impl EffectShelf {
    pub const CHOICES: [(Self, &'static str); 4] = [
        (Self::All, "All"),
        (Self::Picture, "Video"),
        (Self::Transitions, "Transitions"),
        (Self::Sound, "Audio"),
    ];

    /// Есть ли на этой полке такие эффекты.
    pub fn holds(self, category: EffectCategory) -> bool {
        match self {
            Self::All => true,
            Self::Picture => category == EffectCategory::Effect,
            Self::Transitions => category == EffectCategory::Transition,
            Self::Sound => category == EffectCategory::Sound,
        }
    }
}

/// Что показывает вкладка звука: принесённые файлы, инструменты, которые звучат сами, или обработки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioShelf {
    #[default]
    Files,
    Instruments,
    Effects,
}

impl AudioShelf {
    pub const CHOICES: [(Self, &'static str); 3] = [
        (Self::Files, "Files"),
        (Self::Instruments, "Instruments"),
        (Self::Effects, "Sound effects"),
    ];
}
