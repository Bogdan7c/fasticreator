//! Каталоги библиотеки по наборам данных: карточки для каждой вкладки.
//! Файл держит только содержимое каталога: проект и состояние панели живут в других модулях.

// Импортируем типы каталога из модели библиотеки.
use crate::model::library::{AssetCard, LibraryCatalog, LibraryTab};
// Число коротких карточек совпадает с числом клипов набора коротких клипов.
use super::SHORT_CLIP_COUNT;

// Каталог эталонного вида: повторяет текущие карточки приложения.
pub(super) fn demo_library() -> LibraryCatalog {
    // Начинаем с пустого каталога и наполняем его по вкладкам.
    LibraryCatalog::default()
        // Вкладка медиа показывает один исходный ролик.
        .with_tab(
            // Вкладка медиа.
            LibraryTab::Media,
            // Карточка повторяет текущий вид: имя обрезано как на референсе.
            vec![AssetCard::new("Charlie P...ance].mp4", "03:04")],
        )
        // Вкладка звука показывает шесть заглушек.
        .with_tab(LibraryTab::Audio, music_cards())
        // Остальные вкладки показывают общий список пресетов, как сейчас.
        .with_tab(LibraryTab::Text, preset_cards())
        .with_tab(LibraryTab::Stickers, preset_cards())
        .with_tab(LibraryTab::Effects, preset_cards())
        .with_tab(LibraryTab::Transitions, preset_cards())
        .with_tab(LibraryTab::Captions, preset_cards())
        .with_tab(LibraryTab::Filters, preset_cards())
        .with_tab(LibraryTab::Adjustment, preset_cards())
}

// Каталог набора с пробелами: материалы под имена клипов этого документа.
pub(super) fn clips_with_gaps_library() -> LibraryCatalog {
    // Наполняем только те вкладки, которые нужны сценарию.
    LibraryCatalog::default()
        // Вкладка медиа показывает три клипа набора.
        .with_tab(
            // Вкладка медиа.
            LibraryTab::Media,
            // Карточки совпадают по именам с клипами документа.
            vec![
                // Первый клип набора.
                AssetCard::new("Clip 1.mp4", "00:04"),
                // Второй клип набора.
                AssetCard::new("Clip 2.mp4", "00:04"),
                // Третий клип набора.
                AssetCard::new("Clip 3.mp4", "00:04"),
            ],
        )
        // Вкладка звука показывает два звука набора.
        .with_tab(
            // Вкладка звука.
            LibraryTab::Audio,
            // Карточки совпадают по именам со звуковыми клипами.
            vec![
                // Первый звук набора.
                AssetCard::new("Clip 1.wav", "00:04"),
                // Второй звук набора.
                AssetCard::new("Clip 2.wav", "00:04"),
            ],
        )
        // Вкладка текста показывает одну подпись.
        .with_tab(
            // Вкладка текста.
            LibraryTab::Text,
            // Карточка подписи набора.
            vec![AssetCard::new("Caption 1", "00:04")],
        )
}

// Каталог коротких клипов: шесть заготовок под плитку документа.
pub(super) fn short_clips_library() -> LibraryCatalog {
    // Наполняем вкладку медиа шестью короткими карточками.
    LibraryCatalog::default().with_tab(
        // Вкладка медиа.
        LibraryTab::Media,
        // Собираем карточки в цикле по числу коротких клипов.
        (0..SHORT_CLIP_COUNT)
            .map(|index| {
                // Имя карточки повторяет имя клипа документа.
                let name = format!("Cut {}.mp4", index + 1);
                // Длительность показываем как одну секунду: модель карточки строковая.
                AssetCard::new(&name, "00:01")
            })
            .collect(),
    )
}

// Каталог смешанного набора: видео, звук и текст под содержимое документа.
pub(super) fn mixed_media_library() -> LibraryCatalog {
    // Наполняем три вкладки под дорожки документа.
    LibraryCatalog::default()
        // Вкладка медиа показывает основной ролик.
        .with_tab(
            // Вкладка медиа.
            LibraryTab::Media,
            // Карточка совпадает с видеоклипом документа.
            vec![AssetCard::new("Interview.mp4", "00:12")],
        )
        // Вкладка звука показывает голос и музыку.
        .with_tab(
            // Вкладка звука.
            LibraryTab::Audio,
            // Две карточки под две звуковые дорожки.
            vec![
                // Голосовая дорожка.
                AssetCard::new("Voice.wav", "00:12"),
                // Музыкальная дорожка.
                AssetCard::new("Music.wav", "00:12"),
            ],
        )
        // Вкладка текста показывает титр и субтитр.
        .with_tab(
            // Вкладка текста.
            LibraryTab::Text,
            // Две карточки под две текстовые дорожки.
            vec![
                // Карточка титра.
                AssetCard::new("Title", "00:05"),
                // Карточка субтитра.
                AssetCard::new("Subtitle", "00:03"),
            ],
        )
}

// Каталог вертикального набора: ролик и подложка под вертикальный документ.
pub(super) fn vertical_library() -> LibraryCatalog {
    // Наполняем две вкладки: видео и звук.
    LibraryCatalog::default()
        // Вкладка медиа показывает вертикальный ролик.
        .with_tab(
            // Вкладка медиа.
            LibraryTab::Media,
            // Карточка совпадает с видеоклипом документа.
            vec![AssetCard::new("Vertical.mp4", "00:08")],
        )
        // Вкладка звука показывает подложку.
        .with_tab(
            // Вкладка звука.
            LibraryTab::Audio,
            // Карточка совпадает со звуковым клипом документа.
            vec![AssetCard::new("Bed.wav", "00:08")],
        )
        // Вкладка текста показывает титр вертикального проекта.
        .with_tab(
            // Вкладка текста.
            LibraryTab::Text,
            // Карточка титра вертикального проекта.
            vec![AssetCard::new("Title", "00:03")],
        )
}

// Список музыкальных заглушек эталонного вида.
fn music_cards() -> Vec<AssetCard> {
    // Возвращаем шесть карточек в исходном порядке.
    vec![
        // Первый музыкальный трек.
        AssetCard::new("Music 1", "00:11"),
        // Второй музыкальный трек.
        AssetCard::new("Music 2", "00:15"),
        // Первый короткий звук.
        AssetCard::new("Sound 1", "00:02"),
        // Второй короткий звук.
        AssetCard::new("Sound 2", "00:03"),
        // Голосовая запись.
        AssetCard::new("Voice 1", "00:07"),
        // Фоновая подложка.
        AssetCard::new("Bed 2", "00:20"),
    ]
}

// Список общих пресетов эталонного вида: как в текущем приложении.
fn preset_cards() -> Vec<AssetCard> {
    // Возвращаем шесть карточек в исходном порядке.
    vec![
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
    ]
}
