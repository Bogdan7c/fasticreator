//! Память замеров титров. Набор букв — самая дорогая часть замера, а меряют все титры монтажа при каждой
//! правке в другом формате кадра: с сотнями субтитров перетаскивание иначе дёргалось бы.
use super::letters::letters_on_frame;
use crate::model::{
    settings::FrameSize,
    text::{TextKind, TextParts, TextPresentation, TextStyle},
};
use lettering::{Fonts, Rect};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    sync::{Mutex, PoisonError},
};

/// Больше замеров разом не храним: этого хватает монтажу с тысячами титров, а место не растёт без конца.
/// Не настройка: на картинку предел не влияет.
const MOST_MEASURES: usize = 8_192;

/// Где буквы стоят в кадре, пока ручки клипа не тронуты: от левого верхнего угла кадра.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Letters {
    /// Вокруг всех букв. `None` — букв нет.
    pub(super) bounds: Option<Rect>,
    /// То же без хвостов под строкой.
    pub(super) letter_box: Option<Rect>,
    pub(super) origin: [f64; 2],
    /// Во сколько раз буквы ужаты, чтобы поместиться. Единица — стоят в свой размер.
    pub(super) scale: f32,
}

/// Всё, от чего зависит набор.
#[derive(Debug, PartialEq)]
struct Asked {
    text: String,
    style: TextStyle,
    parts: TextParts,
    kind: TextKind,
    frame: FrameSize,
}

#[derive(Default)]
struct Measures {
    /// Поколение шрифтов: после ввоза шрифта прежние замеры неверны.
    fonts: u64,
    count: usize,
    known: HashMap<u64, Vec<(Asked, Letters)>>,
}

impl Measures {
    fn get(
        &mut self,
        asked: Asked,
        fonts: u64,
        measure: impl FnOnce(&Asked) -> Letters,
    ) -> Letters {
        if self.fonts != fonts || self.count >= MOST_MEASURES {
            *self = Self {
                fonts,
                ..Self::default()
            };
        }
        let known = self.known.entry(asked.place()).or_default();
        if let Some((_, letters)) = known.iter().find(|(one, _)| *one == asked) {
            return *letters;
        }
        let letters = measure(&asked);
        known.push((asked, letters));
        self.count += 1;
        letters
    }
}

impl Asked {
    /// Место в таблице. Вид сюда не входит: у одного текста их бывает немного, и они сравниваются целиком.
    fn place(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.text.hash(&mut hasher);
        self.frame.width().hash(&mut hasher);
        self.frame.height().hash(&mut hasher);
        hasher.finish()
    }
}

pub(super) fn letters_of(
    text: &str,
    presentation: &TextPresentation,
    style: &TextStyle,
    frame: FrameSize,
) -> Letters {
    static KNOWN: Mutex<Option<Measures>> = Mutex::new(None);
    let asked = Asked {
        text: text.to_owned(),
        style: style.clone(),
        parts: presentation.parts().clone(),
        kind: presentation.kind(),
        frame,
    };
    // Паника во время замера таблицу не портит: запись добавляется последним шагом.
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let measures = known.get_or_insert_default();
    measures.get(asked, Fonts::shared().generation(), |asked| {
        let (set, origin) = letters_on_frame(&asked.text, presentation, &asked.style, frame);
        Letters {
            bounds: set.bounds(),
            letter_box: set.letter_box(),
            scale: set.scale(),
            origin,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(text: &str, size: f32) -> Asked {
        let presentation = TextPresentation::title();
        let mut style = presentation.style().clone();
        style.format.size = size;
        Asked {
            text: text.to_owned(),
            style,
            parts: presentation.parts().clone(),
            kind: presentation.kind(),
            frame: FrameSize::new(1920, 1080).unwrap(),
        }
    }

    const NOTHING: Letters = Letters {
        bounds: None,
        letter_box: None,
        origin: [0.0; 2],
        scale: 1.0,
    };

    #[test]
    fn a_title_is_measured_again_only_when_something_changed() {
        let mut measures = Measures::default();
        let mut runs = 0;
        let mut ask = |text: &str, size: f32, fonts: u64| {
            measures.get(asked(text, size), fonts, |_| {
                runs += 1;
                NOTHING
            });
            runs
        };
        assert_eq!(ask("Anna", 100.0, 0), 1);
        assert_eq!(ask("Anna", 100.0, 0), 1, "тот же титр");
        assert_eq!(ask("Anna", 120.0, 0), 2, "другой кегль");
        assert_eq!(ask("Olga", 100.0, 0), 3, "другие слова");
        assert_eq!(ask("Anna", 100.0, 1), 4, "ввезли шрифт");
    }

    #[test]
    fn the_table_does_not_grow_without_end() {
        let mut measures = Measures::default();
        for index in 0..MOST_MEASURES + 10 {
            measures.get(asked(&index.to_string(), 100.0), 0, |_| NOTHING);
        }
        assert!(measures.count <= MOST_MEASURES);
    }
}
