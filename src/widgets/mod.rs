//! Переиспользуемые виджеты: строки слайдеров и заголовки секций.
//! Здесь только оформление, никакой бизнес-логики монтажа.

// Подмодуль рисованных значков вкладок через Painter.
pub mod curve_editor;
/// Кадр к назначенному сроку.
pub mod deadline;
pub mod deed;
pub mod dialog;
pub mod diamond;
mod drawn;
pub mod icons;
/// Кривая, градиент и сетка.
pub mod shapes;
pub mod spoken;
// Подмодуль рисованных значков таймлайна через Painter.
pub mod timeline_icons;
// Подмодуль рисованной миниатюры кадра с бейджем.
// Подмодуль рисованной плашки клипа с киноплёнкой.
pub mod clip;
// Нарисованные контролы шапки, плеера и инспектора.
pub mod button;
pub mod chrome;
/// Двойной и тройной щелчок: у egui они врут, спрашивать здесь.
pub mod clicks;
// Типизированные состояния контролов и их цвета.
pub mod control;
// Числовое поле с вводом текстом, перетаскиванием и единицами измерения.
/// Клавиши, с которыми щёлкнули.
pub mod hand;
pub mod keyboard;
/// Имя, которое правят на месте.
pub mod name_field;
pub mod number_field;
// Общее оформление всплывающих меню: рамка, пункты, разделитель и строка с переключателем.
pub mod menu;
// Полоса фиксированной высоты с горизонтальной прокруткой при нехватке ширины.
pub mod overflow;
// Первичное действие пустой библиотеки с общей Availability/focus семантикой.
pub mod import_tile;
// Индикатор громкости плеера.
pub mod fader;
pub mod letter_art;
pub mod level_meter;
pub mod matter_art;
pub mod particle_art;
pub mod physics_art;
pub mod segmented;
pub mod shape_art;
pub mod swatches;
pub mod tick;
pub mod tone_strip;
pub mod wheel;
#[cfg(test)]
pub mod words;
