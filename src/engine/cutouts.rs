//! Вырезанные предметы: заказ движку из того, что показал человек, и рецепта, которым считают.
use crate::model::mask::{ClueSide, MaskObject, MaskParameter, MaskValues, ObjectEdge};
use media_engine::{
    cutouts::{Clue, Hint, Reading, Side},
    timeline::{Band, Cutout, CutoutShelf, EdgeCare, Inside, ObjectMask},
};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

/// Чем и как подробно вырезать. Одинаков для всего монтажа и приходит из настроек; экспорт в своём процессе
/// получает его вместе с заданием, иначе искал бы другие маски.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct CutoutRecipe {
    /// Папка сети, которая держит предмет.
    pub(crate) follower: PathBuf,
    /// Папка сети мягкого края.
    pub(crate) edge: PathBuf,
    /// Короткая сторона кадра, в котором смотрят на край.
    pub(crate) detail: u32,
    /// Ширина полосы у чёткого и мягкого края и отдельно у волос, в долях короткой стороны кадра.
    pub(crate) soft_reach: f32,
    pub(crate) hair_reach: f32,
    /// Чёткость режима Hard: от нуля до единицы.
    pub(crate) hardness: f32,
}

/// Файл клипа, из которого вырезают.
#[derive(Clone, Debug)]
pub(super) struct Footage {
    pub(super) source: PathBuf,
    pub(super) profile: Option<color::Profile>,
    pub(super) recipe: Arc<CutoutRecipe>,
    pub(super) shelf: CutoutShelf,
}

impl Footage {
    /// Заказ на вырезанный предмет. `None` — подсказка из файла проекта испорчена: предмета она не называет.
    pub(super) fn cutout(&self, object: &MaskObject) -> Option<Cutout> {
        let recipe = &self.recipe;
        let (reach, inside) = match object.edge {
            ObjectEdge::Hard | ObjectEdge::Soft => (recipe.soft_reach, Inside::Solid),
            ObjectEdge::Hair => (recipe.hair_reach, Inside::Gaps),
        };
        Some(Cutout {
            source: self.source.clone(),
            profile: self.profile,
            at: super::timeline::to_media_time(object.shown_at),
            hint: hint_of(object)?,
            follower: recipe.follower.clone(),
            edge: Some(EdgeCare {
                model: recipe.edge.clone(),
                band: Band { reach, inside },
                detail: recipe.detail,
            }),
            shelf: self.shelf.clone(),
        })
    }

    /// Он же на экране: `values` — ручки маски. Их меняют, ничего не пересчитывая.
    pub(super) fn cut_out(&self, object: &MaskObject, values: &MaskValues) -> Option<ObjectMask> {
        let share = |parameter| f64::from(values.get(parameter)) / 100.0;
        Some(ObjectMask {
            cutout: Arc::new(self.cutout(object)?),
            crispness: match object.edge {
                ObjectEdge::Hard => f64::from(self.recipe.hardness),
                ObjectEdge::Soft | ObjectEdge::Hair => 0.0,
            },
            quiet: share(MaskParameter::CalmEdge),
            clean: share(MaskParameter::CleanColor),
        })
    }
}

/// Подсказка на языке сети. `None` — предмет не назван.
pub(crate) fn hint_of(object: &MaskObject) -> Option<Hint> {
    let clues: Vec<Clue> = object
        .clues
        .iter()
        .map(|clue| Clue {
            at: clue.at,
            side: match clue.side {
                ClueSide::Object => Side::Object,
                ClueSide::Extra => Side::Extra,
            },
        })
        .collect();
    let hint = Hint::new(object.frame, &clues)?;
    let reading = object.reading.and_then(Reading::from_number);
    Some(reading.map_or(hint, |reading| hint.read_as(reading)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{mask::ObjectClue, time::Time};

    /// Ползунки края меняют только показ: заказ на счёт от них не меняется, иначе сеть работала бы заново.
    #[test]
    fn edge_sliders_reach_the_picture_without_a_new_count() {
        let footage = Footage {
            source: "dog.mp4".into(),
            profile: None,
            recipe: Arc::default(),
            shelf: CutoutShelf::new(PathBuf::from("shelf")),
        };
        let clue = ObjectClue {
            at: [0.5; 2],
            side: ClueSide::Object,
        };
        let object = MaskObject {
            shown_at: Time::ZERO,
            frame: None,
            clues: vec![clue],
            reading: None,
            edge: ObjectEdge::Soft,
        };
        let usual = footage.cut_out(&object, &MaskValues::default()).unwrap();
        assert_eq!((usual.quiet, usual.clean), (1.0, 1.0));
        let values = MaskValues::default()
            .with(MaskParameter::CalmEdge, 30.0)
            .with(MaskParameter::CleanColor, 0.0);
        let tuned = footage.cut_out(&object, &values).unwrap();
        assert!((tuned.quiet - 0.3).abs() < 1e-6 && tuned.clean == 0.0);
        assert_eq!(tuned.cutout, usual.cutout);
    }
}
