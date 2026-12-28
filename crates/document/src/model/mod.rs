//! Доменная модель: чистые данные проекта без зависимости от egui.
//! Эти структуры потом будет заполнять настоящий движок монтажа.
//!
//! Модули модели отвечают за своё и не смешивают ответственности:
//! идентификаторы — `ids`, время — `time` и `rational`, настройки — `settings`,
//! источники — `media`, внешний вид — `clip_style`, маркеры — `marker`,
//! документ целиком — `project`, а его монтажные команды — `project::editing`.

// Подмодуль устойчивых идентификаторов документа.
/// Инструменты и паттерны проекта одним набором.
pub mod band;
pub mod belonging;
pub mod beside;
/// Чем один проект отличается от другого.
pub mod identity;
pub mod ids;
// Подмодуль точного времени и полуоткрытых интервалов.
pub mod time;
// Подмодуль точных дробей для частот кадров и скоростей.
pub mod rational;
// Подмодуль причин отказа при создании значений документа.
pub mod error;
// Подмодуль настроек проекта: кадр, частота кадров и звук.
pub mod ruler;
pub mod settings;
// Подмодуль медиаисточников и их реестра.
pub mod media;
// Режимы наложения клипа.
pub mod blend;
// Подмодуль внешнего вида клипа: параметры инспектора без времени.
pub mod chart;
pub mod clip_style;
// Типизированные данные панелей текста, эффектов и переходов.
pub mod copies;
pub mod creative;
pub mod detail;
/// Чем снимки документа отличаются друг от друга.
pub mod difference;
/// О чём спорят две правки одного документа, а что вправе менять порознь.
pub mod dispute;
// Как движение слушает звук.
pub mod ear;
// Каталог встроенных эффектов и переходов.
pub mod effect_name;
pub mod effects;
pub mod frame_place;
// Подмодуль keyframe-анимации: типизированные дорожки и единый расчёт значений.
pub(crate) mod inherit;
pub mod keyframe;
/// Посчитанное о документе: оно не часть его.
pub mod knowledge;
// Описания числовых ручек: названия, единицы и пределы.
pub mod knobs;
/// Номера и подписи того, что лежит внутри клипа.
mod marks;
// Маски клипов и эффектов.
pub mod mask;
pub mod matte;
// Кто ведёт ручку: другая ручка или звук.
pub mod lead;

/// Таблицы цвета, назначенные клипам.
pub mod lut;
// Скорость клипа, которая меняется по ходу материала.
/// Фигуры, нарисованные самим редактором.
/// Рисунки из файлов.
pub mod drawing;
/// Инструменты, паттерны с нотами и музыка проекта.
pub mod instrument;
/// Счёт долгой работы над документом: для проверок.
pub(crate) mod labour;
/// Ручки графики, вынесенные наружу.
pub mod outside;
mod register;
/// Перекраска графики снаружи.
pub mod repaint;
pub mod shape;
/// Части документа, которые снимки держат вместе.
pub mod shared;
/// Частицы и другие расчёты, которые помнят своё прошлое.
pub mod simulation;
pub mod sound_care;
pub mod sound_mix;
/// Узлы графа звука: инструменты и обработки.
pub mod sound_nodes;
pub mod source_color;
pub mod speech_fixes;
pub mod speed_curve;
pub mod steadiness;
pub mod table;
pub mod tracking;
pub mod volume_scale;
/// Сколько памяти занимают части документа.
/// Что из чужой правки берут.
pub(crate) mod wanted;
pub(crate) mod weight;
pub mod window_view;
// Подмодуль маркеров линейки: отмеченные точки времени внутри проекта.
pub mod marker;
pub mod music;
pub mod pattern;
pub mod performance;
// Готовые места точки вращения.
pub mod per_row;
pub mod physics;
pub mod pins;
pub mod pivot;
// Движения без ключей: появление, уход и то, что идёт всё время.
pub mod motion;
/// Смаз движения: угол затвора и кто его выбирает.
pub mod motion_blur;
// Подмодуль проекта: настройки, источники, дорожки, маркеры и клипы.
pub mod project;
pub mod readings;
// Титры: вид, слова со своим видом и анимация букв.
pub mod text;
// Подмодуль наборов данных: воспроизводимые демо-проекты для UI-проверок.
pub mod fixtures;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support_bodies;
