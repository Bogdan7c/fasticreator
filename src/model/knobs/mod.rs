//! Описания числовых ручек клипа, маски и титра.
//!
//! Они написаны тем же текстом, что и ручки эффектов: название, пояснение, единица, ход ползунка
//! и пределы лежат в одном месте. Хранят значения и отвечают за свои правила по-прежнему владельцы.
use property::{Knob, KnobKind, NumberKnob, Span, description};
use std::sync::LazyLock;

pub static CLIP: LazyLock<[Number; 11]> = LazyLock::new(|| read(include_str!("clip.toml")));
pub static MASK: LazyLock<[Number; 20]> = LazyLock::new(|| read(include_str!("mask.toml")));
pub static TITLE: LazyLock<[Number; 20]> = LazyLock::new(|| read(include_str!("title.toml")));
pub static MOTION: LazyLock<[Number; 15]> = LazyLock::new(|| read(include_str!("motion.toml")));
pub static EAR: LazyLock<[Number; 6]> = LazyLock::new(|| read(include_str!("ear.toml")));

/// Место клипа одной ручкой.
pub static POSITION: LazyLock<Knob> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let knobs = description::read_list(include_str!("place.toml")).expect("место описано верно");
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let position = knobs.into_iter().next().expect("ручка в файле есть");
    position
});

/// Описание одной числовой ручки.
#[derive(Debug)]
pub struct Number {
    knob: Knob,
    number: NumberKnob,
}

impl Number {
    pub const fn knob(&self) -> &Knob {
        &self.knob
    }

    /// Ползунок, пределы, шаг и единица.
    pub const fn number(&self) -> &NumberKnob {
        &self.number
    }

    /// Имя в файле проекта. Менять нельзя: старые проекты потеряют значение.
    pub const fn key(&self) -> &'static str {
        self.knob.id().as_str()
    }

    pub const fn limits(&self) -> Span {
        self.number.limits()
    }
}

fn read<const COUNT: usize>(text: &str) -> [Number; COUNT] {
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let knobs = description::read_list(text).expect("ручки описаны верно");
    let numbers = knobs.into_iter().filter_map(|knob| match *knob.kind() {
        KnobKind::Number(number) => Some(Number { knob, number }),
        _ => None,
    });
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let all = numbers
        .collect::<Vec<_>>()
        .try_into()
        .expect("описаны все ручки, и каждая — число");
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        clip_style::ClipStyle,
        ear::EarParameter,
        keyframe::StyleParameter,
        mask::MaskParameter,
        motion::MotionParameter,
        sound_mix::Volume,
        text::{TextParameter, TextStyle},
    };
    use std::fmt::Debug;

    /// Ручку и её описание связывает только место в списке: перепутанная строка файла молча
    /// отдала бы масштабу пределы поворота.
    #[test]
    fn every_parameter_stands_at_its_own_description() {
        fn check<P: Debug + Copy>(all: &[P], described: &[Number]) {
            assert_eq!(all.len(), described.len());
            for (parameter, number) in all.iter().zip(described) {
                let words = format!("{parameter:?}");
                let mut key = String::new();
                for (index, letter) in words.char_indices() {
                    if letter.is_ascii_uppercase() && index > 0 {
                        key.push('_');
                    }
                    key.push(letter.to_ascii_lowercase());
                }
                assert_eq!(number.key(), key);
            }
        }
        assert_eq!(POSITION.id().as_str(), "position");
        check(&StyleParameter::ALL, &*CLIP);
        check(&MaskParameter::ALL, &*MASK);
        check(&TextParameter::ALL, &*TITLE);
        check(&MotionParameter::ALL, &*MOTION);
        check(&EarParameter::ALL, &*EAR);
    }

    /// Начальное значение задаёт стиль, а описание его повторяет: разойтись им нельзя.
    #[test]
    fn descriptions_agree_with_a_fresh_clip_and_title() {
        // Непрозрачность цвета хранится байтом, и в описании она округлена.
        let same = |described: &Number, own: f32| {
            let default = described.knob().default().number().unwrap();
            assert!((default - own).abs() < 0.06, "{}: {own}", described.key());
        };
        for parameter in StyleParameter::ALL {
            same(parameter.described(), parameter.read(&ClipStyle::default()));
        }
        for parameter in TextParameter::ALL {
            same(parameter.described(), parameter.read(&TextStyle::default()));
        }
    }

    /// Громкость клипа и громкость дорожки кончаются на одной отметке.
    #[test]
    fn a_clip_can_be_as_loud_as_the_scale_allows() {
        let most = StyleParameter::Volume.described().limits().most;
        assert!(most >= Volume::LOUDEST.percent());
        assert_eq!(Volume::from_percent(most), Volume::LOUDEST);
    }
}
