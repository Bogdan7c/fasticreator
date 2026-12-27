//! Готовый вид титра: то, что надевают на любой текст одним щелчком.
//!
//! Размер букв и выравнивание остаются за титром: это часть компоновки кадра, а не стиля.
use super::{
    PlateShape, SpokenShape, TextColor, TextFont, TextLayer, TextLook, TextParameter,
    TextPresentation, TextStyle,
};
use crate::model::motion::{Edge, MotionKind, MovePreset, Subject};
use crate::model::time::Time;

/// Именованный вид. Готовые приходят с редактором, остальные сохраняет пользователь.
#[derive(Debug, Clone, PartialEq)]
pub struct TextTemplate {
    pub name: String,
    pub style: TextStyle,
    /// Движения вида. Пустой список не снимает те, что уже есть у титра.
    pub motions: Vec<MotionKind>,
}

impl TextTemplate {
    /// Вид титра в момент `local` его шкалы.
    pub fn of(
        name: String,
        title: &TextPresentation,
        motions: Vec<MotionKind>,
        local: Time,
    ) -> Self {
        Self {
            name,
            style: title.style_at(local),
            motions,
        }
    }
}

impl TextPresentation {
    /// Надевает вид. Анимация прежних ручек снимается: иначе она тут же перекрыла бы новый вид.
    /// Размер и место остаются вместе со своей анимацией.
    pub(crate) fn wear(&mut self, template: &TextTemplate) {
        let format = &self.style.format;
        let (size, alignment) = (format.size, format.alignment);
        // Место текста — дело раскладки, а не вида.
        let room = self.style.room;
        let counter = self.style.counter;
        self.style = template.style.clone();
        self.style.room = room;
        self.style.counter = counter;
        self.style.format.size = size;
        self.style.format.alignment = alignment;
        self.keyframes.retain(|parameter| {
            matches!(
                parameter,
                TextParameter::Size
                    | TextParameter::Longest
                    | TextParameter::Smallest
                    | TextParameter::MostLines
                    | TextParameter::Counted
            )
        });
    }
}

const HEAVY: u16 = 800;
const LIGHT: u16 = 300;
const YELLOW: TextColor = TextColor::rgba(255, 214, 10, 255);
const ORANGE: TextColor = TextColor::rgba(255, 122, 26, 255);
const CYAN: TextColor = TextColor::rgba(64, 224, 255, 255);
const PINK: TextColor = TextColor::rgba(255, 64, 160, 255);

/// Виды, которые есть у каждого. Все набраны встроенным шрифтом: он не потеряется.
pub fn ready_templates() -> Vec<TextTemplate> {
    let still = |name, weight, look: &dyn Fn(&mut TextStyle)| template(name, weight, None, look);
    vec![
        still("Plain", 400, &|_| {}),
        still("Bold", HEAVY, &|_| {}),
        still("Soft shadow", 600, &|style| {
            style.look.switch(TextLayer::Shadow, true);
        }),
        still("Outline", HEAVY, &|style| {
            style.look.switch(TextLayer::Outline, true);
            style.look.outline.width = 8.0;
        }),
        still("Comic", 900, &|style| {
            let look = &mut style.look;
            look.color = YELLOW;
            look.switch(TextLayer::Outline, true);
            look.outline.width = 10.0;
            look.switch(TextLayer::Shadow, true);
            look.shadow.color = TextColor::BLACK;
            look.shadow.blur = 0.0;
            look.shadow.distance = 12.0;
        }),
        still("Neon", 500, &|style| {
            let look = &mut style.look;
            look.switch(TextLayer::Glow, true);
            look.glow.color = PINK;
            look.glow.radius = 60.0;
            look.switch(TextLayer::Outline, true);
            look.outline.color = PINK;
            look.outline.width = 2.0;
        }),
        still("Sunset", HEAVY, &|style| {
            let look = &mut style.look;
            look.color = YELLOW;
            look.switch(TextLayer::Gradient, true);
            look.gradient.color = PINK;
        }),
        still("Box", 600, &|style| {
            plate(&mut style.look, PlateShape::Block, 15.0)
        }),
        still("Highlight", 700, &|style| {
            plate(&mut style.look, PlateShape::Line, 20.0);
            style.look.color = TextColor::BLACK;
            style.look.plate.color = YELLOW;
            style.look.plate.padding = 14.0;
        }),
        still("Word tags", 700, &|style| {
            plate(&mut style.look, PlateShape::Word, 60.0);
            style.look.plate.color = ORANGE;
            style.look.plate.padding = 12.0;
        }),
        // Первые виды для субтитров: выделено слово, которое сейчас звучит.
        still("Spoken word", HEAVY, &|style| {
            spoken(&mut style.look, SpokenShape::Letters, YELLOW);
        }),
        still("Karaoke", HEAVY, &|style| {
            spoken(&mut style.look, SpokenShape::Said, CYAN);
        }),
        still("Spoken box", HEAVY, &|style| {
            spoken(&mut style.look, SpokenShape::Plate, ORANGE);
        }),
        still("Wide", LIGHT, &|style| style.format.letter_spacing = 40.0),
        template("Cinema", LIGHT, Some(MovePreset::Blur), &|style| {
            style.format.letter_spacing = 20.0;
        }),
        template("Terminal", 500, Some(MovePreset::Typewriter), &|style| {
            style.look.color = CYAN;
        }),
        template("Bounce", 900, Some(MovePreset::Pop), &|style| {
            style.look.switch(TextLayer::Shadow, true);
        }),
        template("Headline", HEAVY, Some(MovePreset::Rise), &|_| {}),
    ]
}

/// Выделение слова поверх обводки: такой текст читается на любой картинке.
fn spoken(look: &mut TextLook, shape: SpokenShape, color: TextColor) {
    look.switch(TextLayer::Outline, true);
    look.outline.width = 8.0;
    look.switch(TextLayer::Spoken, true);
    look.spoken.shape = shape;
    look.spoken.color = color;
}

fn plate(look: &mut TextLook, shape: PlateShape, roundness: f32) {
    look.switch(TextLayer::Plate, true);
    look.plate.shape = shape;
    look.plate.roundness = roundness;
}

fn template(
    name: &str,
    weight: u16,
    movement: Option<MovePreset>,
    look: &dyn Fn(&mut TextStyle),
) -> TextTemplate {
    let mut style = TextStyle::default();
    style.format.font = TextFont {
        weight,
        ..TextFont::default()
    };
    look(&mut style);
    TextTemplate {
        name: name.to_owned(),
        style,
        motions: movement.map_or_else(Vec::new, |preset| {
            let of = |edge, preset: MovePreset| MotionKind::Move {
                edge,
                movement: preset.movement(Subject::Letters),
            };
            // Печатная машинка уходит целиком: стирать по букве никто не просит.
            vec![of(Edge::In, preset), of(Edge::Out, MovePreset::Fade)]
        }),
    }
}

/// Правки, после которых титр получает стиль целиком, вместе с размером и выравниванием.
#[cfg(any(test, feature = "test-support"))]
pub fn whole_style(style: TextStyle) -> [super::TextEdit; 3] {
    use super::TextEdit;
    let (size, alignment) = (style.format.size, style.format.alignment);
    let template = TextTemplate {
        name: String::new(),
        style,
        motions: Vec::new(),
    };
    [
        TextEdit::Dress(Box::new(template)),
        TextEdit::Values(vec![(TextParameter::Size, size)]),
        TextEdit::Align(alignment),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::text::{Overflow, TextAlignment, TextEdit};

    #[test]
    fn a_style_changes_the_look_and_keeps_the_size_and_the_place_of_lines() {
        let mut title = TextPresentation::title();
        let mut text = "Раз два".to_owned();
        for edit in [
            TextEdit::Values(vec![(TextParameter::Size, 120.0)]),
            TextEdit::Align(TextAlignment::Left),
            TextEdit::Overflow(Overflow::Shrink),
            TextEdit::Values(vec![(TextParameter::Longest, 40.0)]),
        ] {
            title.edit(&mut text, edit).unwrap();
        }
        let room = title.style().room;
        for template in ready_templates() {
            title
                .edit(&mut text, TextEdit::Dress(Box::new(template.clone())))
                .unwrap();
            assert_eq!(title.style().format.size, 120.0, "{}", template.name);
            assert_eq!(title.style().format.alignment, TextAlignment::Left);
            assert_eq!(title.style().room, room);
            assert_eq!(title.style().look, template.style.look);
        }
    }

    #[test]
    fn ready_styles_have_different_names_and_looks() {
        let templates = ready_templates();
        for (index, one) in templates.iter().enumerate() {
            for other in &templates[index + 1..] {
                assert_ne!(one.name, other.name);
                assert!(one.style != other.style || one.motions != other.motions);
            }
        }
    }
}
