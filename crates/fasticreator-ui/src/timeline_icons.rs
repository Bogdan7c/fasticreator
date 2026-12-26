//! Значки полосы инструментов таймлайна и заголовков дорожек.

use egui::{Color32, Painter, Rect};

use crate::glyphs;
use crate::icons::icon_kinds;

icon_kinds! {
    /// Вид значка на таймлайне.
    TimelineIconKind {
        Cursor,
        Split,
        /// Склейка, которую тянут в обе стороны.
        Trim,
        Undo,
        Redo,
        /// Подрезать начало до курсора.
        SplitLeft,
        /// Подрезать конец до курсора.
        SplitRight,
        Delete,
        Marker,
        Freeze,
        Reverse,
        /// Отражение слева направо.
        Mirror,
        Rotate,
        Crop,
        Speed,
        Keyframes,
        Mixer,
        /// Выравнивание громкости.
        Balance,
        PauseOnScrub,
        Magnet,
        Snap,
        /// Связь дорожек.
        Link,
        ZoomIn,
        ZoomOut,
        /// Показать проект целиком.
        Fit,
        Eye,
        /// Дорожка заперта.
        Lock,
        /// Дорожка открыта для правок.
        Unlock,
        Volume,
        /// Дорожка видео.
        Film,
        TextTrack,
        Mic,
    }
}

/// Рисует значок во всю короткую сторону `area`, по её середине.
pub fn draw_timeline_icon(painter: &Painter, area: Rect, kind: TimelineIconKind, color: Color32) {
    glyphs::for_timeline_icon(kind).paint(painter, area, color);
}
