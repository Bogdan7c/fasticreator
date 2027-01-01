//! Зоны интерфейса главного окна редактора.
//! Каждая панель только рисует свой кусок по состоянию и конфигу.

/// То, что под курсором, остаётся под курсором, хотя выше появилась строка.
mod anchor;
pub mod left_library;
pub mod top_bar;
// Центр: холст превью и транспортная полоса.
pub mod preview;
pub mod project_settings;
// Правая панель свойств выбранного клипа.
pub mod inspector;
/// Меню ключевых кадров для инспектора и таймлайна.
mod key_menu;
pub(crate) mod name_field;
mod note_names;
// Нижний таймлайн: тулбар, линейка, дорожки.
/// Цветовые приборы.
pub mod scopes;
pub mod tables;
pub mod timeline;
/// Ветки проекта: меню, сравнение, приём работы.
pub mod variants;
// Тонкая служебная полоса статуса в самом низу окна.
/// Подписи о том, на что указали и что открыли чужие программы.
pub mod program_notes;
pub mod status_bar;
mod strip_button;
mod works_strip;
// Меню файла проекта в шапке окна: New, Open, Save, Save As и autosave.
pub mod file_menu;
// Меню компоновки в шапке окна: панели, масштаб интерфейса и возврат компоновки.
pub mod layout_menu;
// Кромки окна без системной рамки: перемещение, разворот и изменение размера.
pub mod window_frame;
// Подтверждение потери несохранённых правок.
pub mod confirm;
// Чужие программы: их права и просьбы.
pub mod connections;
// Тексты о командах монтажа: причины отказа и подтверждения изменений.
pub mod notices;
// Окно экспорта и общий список фоновых задач.
pub mod export;
// Модальная таблица реальных editor shortcuts.
pub(crate) mod effect_menu;
pub mod effect_source;
/// Окно настроек редактора.
pub mod settings;
pub mod shortcuts;
// Запросы монтажа и их горячие клавиши.
pub(crate) mod editor_request;
// Рисование формы волны для карточек и клипов.
pub(crate) mod source_color;
mod source_path;
mod waveform;
mod when;
