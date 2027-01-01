//! Вид титра. Все размеры оформления — в процентах кегля: сохранённый стиль одинаково смотрится
//! на мелком и крупном тексте и в проекте любого размера.
use super::{counter::TextCounter, room::TextRoom};
use crate::model::inherit::inherits;
use crate::model::weight::weighs;

/// Выравнивание строк внутри полосы текста.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

essence::essence! {
    enum TextAlignment { Left, Center, Right }
}

/// Цвет текста в sRGB. Отдельный тип не даёт перепутать его с цветом панели или источника.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextColor {
    red: u8,
    green: u8,
    blue: u8,
    alpha: u8,
}

essence::essence! {
    struct TextColor { red, green, blue, alpha }
}

impl TextColor {
    pub const WHITE: Self = Self::rgba(u8::MAX, u8::MAX, u8::MAX, u8::MAX);
    pub const BLACK: Self = Self::rgba(0, 0, 0, u8::MAX);

    pub const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    pub const fn red(self) -> u8 {
        self.red
    }

    pub const fn green(self) -> u8 {
        self.green
    }

    pub const fn blue(self) -> u8 {
        self.blue
    }

    pub const fn alpha(self) -> u8 {
        self.alpha
    }

    /// Непрозрачность в процентах.
    pub fn opacity(self) -> f32 {
        f32::from(self.alpha) / f32::from(u8::MAX) * 100.0
    }

    #[must_use]
    pub fn with_opacity(self, percent: f32) -> Self {
        let share = percent.clamp(0.0, 100.0) / 100.0;
        Self {
            alpha: (share * f32::from(u8::MAX)).round() as u8,
            ..self
        }
    }
}

/// Шрифт, которым набирается новый титр и всё, у чего шрифт не указан. Он встроен в редактор.
pub const DEFAULT_FONT_FAMILY: &str = lettering::DEFAULT_FAMILY;
/// Обычная насыщенность.
pub const REGULAR_WEIGHT: u16 = 400;

/// Начертание. Документ хранит только имя семейства: сам шрифт может быть чужой собственностью.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFont {
    pub family: String,
    pub weight: u16,
    pub italic: bool,
}

essence::essence! {
    struct TextFont { family, weight, italic }
}

impl Default for TextFont {
    fn default() -> Self {
        Self {
            family: DEFAULT_FONT_FAMILY.to_owned(),
            weight: REGULAR_WEIGHT,
            italic: false,
        }
    }
}

/// Второй цвет заливки: цвет букв плавно переходит в него через весь текст.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextGradient {
    pub enabled: bool,
    pub color: TextColor,
    /// 0 — слева направо, 90 — сверху вниз.
    pub angle: f32,
}

essence::essence! {
    struct TextGradient { enabled, color, angle }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextOutline {
    pub enabled: bool,
    pub color: TextColor,
    pub width: f32,
}

essence::essence! {
    struct TextOutline { enabled, color, width }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextGlow {
    pub enabled: bool,
    pub color: TextColor,
    pub radius: f32,
}

essence::essence! {
    struct TextGlow { enabled, color, radius }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShadow {
    pub enabled: bool,
    pub color: TextColor,
    pub distance: f32,
    /// 0 — вправо, 90 — вниз.
    pub angle: f32,
    pub blur: f32,
}

essence::essence! {
    struct TextShadow { enabled, color, distance, angle, blur }
}

/// На что делится подложка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlateShape {
    Block,
    Line,
    Word,
}

essence::essence! {
    enum PlateShape { Block, Line, Word }
}

impl PlateShape {
    pub const ALL: [Self; 3] = [Self::Block, Self::Line, Self::Word];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Block => "Block",
            Self::Line => "Lines",
            Self::Word => "Words",
        }
    }
}

/// Подложка под текстом.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextPlate {
    pub enabled: bool,
    pub color: TextColor,
    pub shape: PlateShape,
    pub padding: f32,
    /// 0 — острые углы, 100 — полностью круглые.
    pub roundness: f32,
}

essence::essence! {
    struct TextPlate { enabled, color, shape, padding, roundness }
}

/// Чем выделяется звучащее слово.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpokenShape {
    /// Цветом букв самого слова.
    Letters,
    /// Цветом всего уже сказанного.
    Said,
    /// Подложкой под словом.
    Plate,
}

essence::essence! {
    enum SpokenShape { Letters, Said, Plate }
}

impl SpokenShape {
    pub const ALL: [Self; 3] = [Self::Letters, Self::Said, Self::Plate];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Letters => "Word",
            Self::Said => "So far",
            Self::Plate => "Box",
        }
    }
}

/// Выделение слова, которое сейчас звучит.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSpoken {
    pub enabled: bool,
    pub color: TextColor,
    pub shape: SpokenShape,
    /// Поля и углы подложки: прочим видам выделения они не нужны.
    pub padding: f32,
    pub roundness: f32,
}

essence::essence! {
    struct TextSpoken { enabled, color, shape, padding, roundness }
}

/// Оформление букв. Выключенная часть помнит свои настройки: её можно включить обратно.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLook {
    pub color: TextColor,
    pub gradient: TextGradient,
    pub blur: f32,
    pub outline: TextOutline,
    pub glow: TextGlow,
    pub shadow: TextShadow,
    pub plate: TextPlate,
    pub spoken: TextSpoken,
}

essence::essence! {
    struct TextLook { color, gradient, blur, outline, glow, shadow, plate, spoken }
}

impl Default for TextLook {
    fn default() -> Self {
        Self {
            color: TextColor::WHITE,
            gradient: TextGradient {
                enabled: false,
                color: TextColor::rgba(255, 138, 61, 255),
                angle: 90.0,
            },
            blur: 0.0,
            outline: TextOutline {
                enabled: false,
                color: TextColor::BLACK,
                width: 6.0,
            },
            glow: TextGlow {
                enabled: false,
                color: TextColor::rgba(255, 138, 61, 255),
                radius: 40.0,
            },
            shadow: TextShadow {
                enabled: false,
                color: TextColor::rgba(0, 0, 0, 166),
                distance: 8.0,
                angle: 45.0,
                blur: 12.0,
            },
            plate: TextPlate {
                enabled: false,
                color: TextColor::rgba(0, 0, 0, 178),
                shape: PlateShape::Line,
                padding: 25.0,
                roundness: 35.0,
            },
            spoken: TextSpoken {
                enabled: false,
                color: TextColor::rgba(255, 214, 10, 255),
                shape: SpokenShape::Letters,
                padding: 14.0,
                roundness: 35.0,
            },
        }
    }
}

/// Набор: чем и как расставлены буквы.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFormat {
    pub font: TextFont,
    /// Кегль в пикселях проекта.
    pub size: f32,
    /// Добавка к промежутку между буквами, проценты кегля.
    pub letter_spacing: f32,
    /// Высота строки, проценты обычной для шрифта.
    pub line_spacing: f32,
    pub alignment: TextAlignment,
}

essence::essence! {
    struct TextFormat { font, size, letter_spacing, line_spacing, alignment }
}

impl Default for TextFormat {
    fn default() -> Self {
        Self {
            font: TextFont::default(),
            size: 48.0,
            letter_spacing: 0.0,
            line_spacing: 100.0,
            alignment: TextAlignment::Center,
        }
    }
}

/// Стиль титра целиком. Место на кадре остаётся в `ClipStyle`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextStyle {
    pub format: TextFormat,
    pub look: TextLook,
    pub room: TextRoom,
    pub counter: TextCounter,
}

essence::essence! {
    struct TextStyle { format, look, room, counter }
}

/// Часть оформления, которую включают отдельно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextLayer {
    Gradient,
    Outline,
    Glow,
    Shadow,
    Plate,
    /// Слово, которое сейчас звучит.
    Spoken,
}

impl TextLook {
    pub const fn is_on(&self, layer: TextLayer) -> bool {
        match layer {
            TextLayer::Gradient => self.gradient.enabled,
            TextLayer::Outline => self.outline.enabled,
            TextLayer::Glow => self.glow.enabled,
            TextLayer::Shadow => self.shadow.enabled,
            TextLayer::Plate => self.plate.enabled,
            TextLayer::Spoken => self.spoken.enabled,
        }
    }

    pub const fn switch(&mut self, layer: TextLayer, on: bool) {
        match layer {
            TextLayer::Gradient => self.gradient.enabled = on,
            TextLayer::Outline => self.outline.enabled = on,
            TextLayer::Glow => self.glow.enabled = on,
            TextLayer::Shadow => self.shadow.enabled = on,
            TextLayer::Plate => self.plate.enabled = on,
            TextLayer::Spoken => self.spoken.enabled = on,
        }
    }
}

/// Какой из цветов титра меняется.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextInk {
    Fill,
    Layer(TextLayer),
}

impl TextLook {
    pub const fn ink(&self, ink: TextInk) -> TextColor {
        match ink {
            TextInk::Fill => self.color,
            TextInk::Layer(TextLayer::Gradient) => self.gradient.color,
            TextInk::Layer(TextLayer::Outline) => self.outline.color,
            TextInk::Layer(TextLayer::Glow) => self.glow.color,
            TextInk::Layer(TextLayer::Shadow) => self.shadow.color,
            TextInk::Layer(TextLayer::Plate) => self.plate.color,
            TextInk::Layer(TextLayer::Spoken) => self.spoken.color,
        }
    }

    pub const fn set_ink(&mut self, ink: TextInk, color: TextColor) {
        match ink {
            TextInk::Fill => self.color = color,
            TextInk::Layer(TextLayer::Gradient) => self.gradient.color = color,
            TextInk::Layer(TextLayer::Outline) => self.outline.color = color,
            TextInk::Layer(TextLayer::Glow) => self.glow.color = color,
            TextInk::Layer(TextLayer::Shadow) => self.shadow.color = color,
            TextInk::Layer(TextLayer::Plate) => self.plate.color = color,
            TextInk::Layer(TextLayer::Spoken) => self.spoken.color = color,
        }
    }
}

inherits!(TextFont { family, weight, italic; });
inherits!(TextGradient { enabled, color, angle; });
inherits!(TextOutline { enabled, color, width; });
inherits!(TextGlow { enabled, color, radius; });
inherits!(TextShadow { enabled, color, distance, angle, blur; });
inherits!(TextPlate { enabled, color, shape, padding, roundness; });
inherits!(TextSpoken { enabled, color, shape, padding, roundness; });
inherits!(TextLook { color, blur; gradient, outline, glow, shadow, plate, spoken });
inherits!(TextFormat { size, letter_spacing, line_spacing, alignment; font });
inherits!(TextCounter { enabled, from, done; });
inherits!(TextStyle { ; format, look, room, counter });

weighs!(TextStyle {
    heap: [format],
    lists: [],
    plain: [look, room, counter],
    shared: [],
});
weighs!(TextFormat {
    heap: [font],
    lists: [],
    plain: [size, letter_spacing, line_spacing, alignment],
    shared: [],
});
weighs!(TextFont {
    heap: [family],
    lists: [],
    plain: [weight, italic],
    shared: [],
});
