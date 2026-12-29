//! Набор текста: от строки со стилями до места и контура каждой буквы.
//!
//! - [`Fonts`] знает все шрифты: системные, встроенный и добавленные из файлов;
//! - [`Fonts::typeset`] расставляет буквы: [`Typeset`];
//! - [`LetterSelection`] — курсор и выделение, пока текст печатают прямо в кадре;
//! - [`Coverage`] — маленькая картинка текста для списков и плиток интерфейса;
//! - [`Outlines`] отдаёт контур буквы отрезками, готовыми для видеокарты.
//!
//! Все размеры — в единицах того, кто спрашивает: рендер и окно передают пиксели проекта,
//! поэтому переносы в уменьшенном предпросмотре и в готовом файле совпадают.
mod coverage;
mod font_files;
mod fonts;
mod outline;
mod picture;
mod room;
mod selection;
mod typeset;

pub use coverage::Coverage;
pub use font_files::{FontFile, FontLuggage};
pub use fonts::{
    DEFAULT_FAMILY, DEFAULT_FONT, FontError, FontFamily, FontOrigin, Fonts, families_in, read_font,
};
pub use outline::{Contour, Outlines, Segment};
pub use picture::GlyphPicture;
pub use room::Room;
pub use selection::{CaretStep, Erase, LetterSelection, Pick, Reach};
pub use typeset::{
    Alignment, Digits, Face, LetterStyle, Line, PlacedGlyph, Rect, StyledRange, TextBlock, Typeset,
};
