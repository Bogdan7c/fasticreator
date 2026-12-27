//! Свои плавности: ход, сохранённый под именем. Лежит рядом с настройками и виден во всех проектах.
//!
//! Меню ключа открывают из четырёх мест, и ни одно из них полкой не владеет. Поэтому просьбу
//! сохранить или забыть меню оставляет здесь, а приложение исполняет её после кадра.
use crate::{
    model::keyframe::Easing,
    personal_file::{KeepError, PersonalFile},
    project_file::pieces::{EasingFile, easing_file, easing_of},
};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, path::PathBuf};

const FILE_NAME: &str = "curves.json";

#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Default)]
pub struct CurveShelf {
    file: PersonalFile,
    saved: Vec<SavedCurve>,
    asked: RefCell<Vec<CurveRequest>>,
}

impl CurveShelf {
    /// Читает полку из папки настроек.
    pub fn load(folder: Option<PathBuf>) -> Self {
        let (file, saved) = PersonalFile::open(folder, FILE_NAME, decode);
        Self {
            file,
            saved: saved.unwrap_or_default(),
            asked: RefCell::default(),
        }
    }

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

    /// Прежняя плавность с тем же именем заменяется.
    pub fn save(&mut self, curve: SavedCurve) -> Result<(), KeepError> {
        let name = curve.name.trim().to_owned();
        if name.is_empty() {
            return Err(KeepError::NoName);
        }
        let curve = SavedCurve { name, ..curve };
        let mut next = self.saved.clone();
        match next.iter_mut().find(|known| known.name == curve.name) {
            Some(same) => *same = curve,
            None => next.push(curve),
        }
        self.replace(next)
    }

    pub fn forget(&mut self, name: &str) -> Result<(), KeepError> {
        let mut next = self.saved.clone();
        next.retain(|curve| curve.name != name);
        self.replace(next)
    }

    /// Сначала диск, потом память: окно не показывает того, что не сохранилось.
    fn replace(&mut self, next: Vec<SavedCurve>) -> Result<(), KeepError> {
        let curves = next.iter().map(|curve| CurveFile {
            name: curve.name.clone(),
            easing: easing_file(curve.easing),
        });
        self.file.write(&ShelfFile {
            curves: curves.collect(),
        })?;
        self.saved = next;
        Ok(())
    }
}

fn decode(file: ShelfFile) -> Result<Vec<SavedCurve>, String> {
    let curves = file.curves.into_iter().map(|curve| {
        let easing = easing_of(curve.easing).map_err(|error| format!("{error:?}"))?;
        Ok(SavedCurve {
            name: curve.name,
            easing,
        })
    });
    curves.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::keyframe::{EasingPreset, Spring},
        test_support::TempDir,
    };

    fn curve(name: &str, easing: Easing) -> SavedCurve {
        SavedCurve {
            name: name.to_owned(),
            easing,
        }
    }

    #[test]
    fn saved_curves_come_back_exactly_and_a_name_is_used_once() {
        let folder = TempDir::new("curves");
        let place = Some(folder.path().to_owned());
        let mut shelf = CurveShelf::load(place.clone());
        let spring = Easing::Spring(Spring::new(0.33).unwrap());
        shelf.save(curve(" Snappy ", Easing::Hold)).unwrap();
        shelf.save(curve("Snappy", spring)).unwrap();
        shelf.save(curve("Even", Easing::default())).unwrap();
        shelf
            .save(curve("Old", EasingPreset::SmoothBoth.easing()))
            .unwrap();
        shelf.forget("Old").unwrap();
        assert_eq!(
            shelf.save(curve("  ", Easing::Hold)),
            Err(KeepError::NoName)
        );
        let expected = [curve("Snappy", spring), curve("Even", Easing::default())];
        assert_eq!(CurveShelf::load(place).saved(), expected);
    }

    #[test]
    fn a_broken_file_is_never_overwritten() {
        let folder = TempDir::new("broken-curves");
        let file = folder.path().join(FILE_NAME);
        let broken = r#"{"curves":[{"name":"x","easing":{"spring":{"bounce":0.4,"part":[1,1]}}}]}"#;
        std::fs::write(&file, broken).unwrap();
        let mut shelf = CurveShelf::load(Some(folder.path().to_owned()));
        assert!(shelf.saved().is_empty());
        let refused = shelf.save(curve("New", Easing::Hold));
        assert!(matches!(refused, Err(KeepError::Unreadable(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
    }
}
