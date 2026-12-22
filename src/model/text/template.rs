//! Готовый вид титра: то, что надевают на любой текст одним щелчком.
//!
//! Размер букв и выравнивание остаются за титром: это часть компоновки кадра, а не стиля.
use super::{
    MovePreset, PlateShape, SpokenShape, TextColor, TextFont, TextLayer, TextLook, TextMotion,
    TextParameter, TextPresentation, TextStyle, TextUnit,
};
use crate::model::time::Time;

/// Именованный вид. Готовые приходят с редактором, остальные сохраняет пользователь.
#[derive(Debug, Clone, PartialEq)]
pub struct TextTemplate {
    pub name: String,
    pub style: TextStyle,
    /// Пустая анимация не снимает ту, что уже есть у титра.
    pub motion: TextMotion,
}

impl TextTemplate {
    /// Вид титра в момент `local` его шкалы.
    pub fn of(name: String, title: &TextPresentation, local: Time) -> Self {
        Self {
            name,
            style: title.style_at(local),
            motion: *title.motion(),
        }
    }
}

impl TextPresentation {
    /// Надевает вид. Анимация прежних ручек снимается: иначе она тут же перекрыла бы новый вид.
    /// Анимация размера остаётся вместе с самим размером.
    pub(crate) fn wear(&mut self, template: &TextTemplate) {
        let format = &self.style.format;
        let (size, alignment) = (format.size, format.alignment);
        self.style = template.style.clone();
        self.style.format.size = size;
        self.style.format.alignment = alignment;
        self.keyframes
            .retain(|parameter| parameter == TextParameter::Size);
        if !template.motion.is_still() {
            self.motion = template.motion;
        }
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
        motion: movement.map_or_else(TextMotion::default, |preset| {
            let entrance = preset.movement();
            // Печатная машинка уходит целиком: стирать по букве никто не просит.
            let mut exit = MovePreset::Fade.movement();
            exit.unit = TextUnit::Whole;
            TextMotion {
                entrance: Some(entrance),
                exit: Some(exit),
                cycle: None,
            }
        }),
    }
}

/// Правки, после которых титр получает стиль целиком, вместе с размером и выравниванием.
#[cfg(test)]
pub(crate) fn whole_style(style: TextStyle) -> [super::TextEdit; 3] {
    use super::TextEdit;
    let (size, alignment) = (style.format.size, style.format.alignment);
    let template = TextTemplate {
        name: String::new(),
        style,
        motion: TextMotion::default(),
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
    use crate::model::text::{TextAlignment, TextEdit};

    #[test]
    fn a_style_changes_the_look_and_keeps_the_size_and_the_place_of_lines() {
        let mut title = TextPresentation::title();
        let mut text = "Раз два".to_owned();
        for edit in [
            TextEdit::Values(vec![(TextParameter::Size, 120.0)]),
            TextEdit::Align(TextAlignment::Left),
        ] {
            title.edit(&mut text, edit).unwrap();
        }
        for template in ready_templates() {
            title
                .edit(&mut text, TextEdit::Dress(Box::new(template.clone())))
                .unwrap();
            assert_eq!(title.style().format.size, 120.0, "{}", template.name);
            assert_eq!(title.style().format.alignment, TextAlignment::Left);
            assert_eq!(title.style().look, template.style.look);
        }
    }

    #[test]
    fn a_still_style_does_not_remove_the_animation() {
        let mut title = TextPresentation::title();
        let templates = ready_templates();
        let named = |name: &str| templates.iter().find(|item| item.name == name).unwrap();
        title.wear(named("Headline"));
        let motion = *title.motion();
        assert!(!motion.is_still());
        title.wear(named("Bold"));
        assert_eq!(*title.motion(), motion);
    }

    #[test]
    fn ready_styles_have_different_names_and_looks() {
        let templates = ready_templates();
        for (index, one) in templates.iter().enumerate() {
            for other in &templates[index + 1..] {
                assert_ne!(one.name, other.name);
                assert!(one.style != other.style || one.motion != other.motion);
            }
        }
    }
}
