//! Свои плавности: ход, сохранённый под именем. Лежат рядом с настройками и видны во всех проектах.
//!
//! Здесь — как плавность записана и какие из них видит окно. Меняет файл один хозяин полок: [`crate::shelves`].
//!
//! Меню ключа открывают из четырёх мест, и ни одно из них полкой не владеет. Поэтому просьбу
//! сохранить или забыть меню оставляет здесь, а приложение передаёт её хозяину после кадра.
use crate::{
    model::keyframe::Easing,
    project_file::pieces::{EasingFile, easing_file, easing_of},
};
use operations::value_of;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::RefCell, sync::Arc};

#[derive(Debug, Deserialize)]
struct ShelfFile {
    curves: Vec<CurveFile>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CurveFile {
    name: String,
    /// Без записи ход ровный.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    easing: Option<EasingFile>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedCurve {
    pub name: String,
    pub easing: Easing,
}

/// Просьба из меню.
#[derive(Debug, Clone, PartialEq)]
pub enum CurveRequest {
    Save(SavedCurve),
    Forget { name: String },
}

/// Плавности глазами окна: снимок полки и просьбы к ней.
#[derive(Debug, Clone, Default)]
pub struct CurveShelf {
    saved: Arc<[SavedCurve]>,
    asked: RefCell<Vec<CurveRequest>>,
}

impl CurveShelf {
    /// В порядке сохранения.
    pub fn saved(&self) -> &[SavedCurve] {
        &self.saved
    }

    pub fn ask(&self, request: CurveRequest) {
        self.asked.borrow_mut().push(request);
    }

    /// Забирает просьбы кадра.
    pub fn take_asked(&mut self) -> Vec<CurveRequest> {
        std::mem::take(self.asked.get_mut())
    }

    /// Полка стала другой. Просьбы, которых ещё не забрали, остаются.
    pub fn show(&mut self, saved: Arc<[SavedCurve]>) {
        self.saved = saved;
    }
}

/// Читает файл полки. Ошибка — словами разбора: хоть одна негодная запись, и файл не принят целиком.
pub fn parse(file: &Value) -> Result<Arc<[SavedCurve]>, String> {
    let file = ShelfFile::deserialize(file).map_err(|error| error.to_string())?;
    let curves = file.curves.into_iter().map(|curve| {
        let easing = easing_of(curve.easing).map_err(|error| format!("{error:?}"))?;
        Ok(SavedCurve {
            name: curve.name,
            easing,
        })
    });
    curves.collect()
}

/// Плавность, какой она ложится в файл.
pub fn record(name: &str, easing: Easing) -> Value {
    value_of(&CurveFile {
        name: name.to_owned(),
        easing: easing_file(easing),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::keyframe::{EasingPreset, Spring};
    use serde_json::json;

    #[test]
    fn a_curve_comes_back_exactly() {
        for easing in [
            Easing::Spring(Spring::new(0.33).unwrap()),
            Easing::default(),
            Easing::Hold,
            EasingPreset::SmoothBoth.easing(),
        ] {
            let file = json!({ "curves": [record("Snappy", easing)] });
            let name = "Snappy".to_owned();
            assert_eq!(*parse(&file).unwrap(), [SavedCurve { name, easing }]);
        }
    }

    /// Числа записаны коротко, как человек их и видит: 0.33, а не 0.33000001311302185.
    #[test]
    fn numbers_are_written_as_they_are_seen() {
        let written = record("Snappy", Easing::Spring(Spring::new(0.33).unwrap()));
        assert!(written.to_string().contains("0.33,"), "{written}");
    }

    #[test]
    fn one_wrong_record_refuses_the_whole_file() {
        let wrong = json!({"name": "x", "easing": {"spring": {"bounce": 0.4, "part": [1, 1]}}});
        let file = json!({ "curves": [record("Good", Easing::Hold), wrong] });
        assert!(parse(&file).is_err());
    }
}
