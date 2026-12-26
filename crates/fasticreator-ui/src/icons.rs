//! Значки кнопок, вкладок и панелей: вид кнопки, а не её рисунок.

use egui::{Color32, Painter, Rect};

use crate::glyphs;

/// Объявляет перечисление и список всех его видов: лист значков и проверки не пропустят новый.
macro_rules! icon_kinds {
    ($(#[$about:meta])* $name:ident { $($(#[$note:meta])* $kind:ident,)* }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($(#[$note])* $kind,)* }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$kind,)*];
        }
    };
}
pub(crate) use icon_kinds;

icon_kinds! {
    /// Вид значка вне таймлайна.
    IconKind {
        Media,
        Audio,
        Text,
        Graphics,
        Effects,
        Captions,
        Filters,
        Search,
        Plus,
        Grid,
        List,
        Sort,
        Filter,
        Layout,
        Keyboard,
        Export,
        Close,
        Minimize,
        Maximize,
        Play,
        Pause,
        /// К началу последовательности.
        JumpStart,
        /// На кадр назад.
        StepBack,
        /// На кадр вперёд.
        StepForward,
        /// К концу последовательности.
        JumpEnd,
        /// Поднять строку списка.
        MoveUp,
        /// Опустить строку списка или раскрыть его.
        MoveDown,
        /// Звук плеера.
        Volume,
        FitFrame,
        Aspect,
        Menu,
        Reset,
        /// Другой случайный вариант.
        Dice,
        Mask,
        /// Одно ведёт другое.
        Link,
        /// За этим следят.
        Target,
        /// Взяться за цвет на кадре.
        Dropper,
        Trash,
        Folder,
        /// С этим что-то не так.
        Warning,
        /// Добавить в избранное.
        Star,
        /// Уже в избранном.
        StarFilled,
        AlignLeft,
        AlignCenter,
        AlignRight,
        AlignTop,
        AlignMiddle,
        AlignBottom,
    }
}

/// Рисует значок во всю короткую сторону `area`, по её середине.
pub fn draw_icon(painter: &Painter, area: Rect, kind: IconKind, color: Color32) {
    glyphs::for_icon(kind).paint(painter, area, color);
}
