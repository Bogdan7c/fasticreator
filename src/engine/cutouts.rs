//! Вырезанные предметы: заказ движку из того, что показал человек, и рецепта, которым считают.
use crate::model::mask::{ClueSide, MaskObject, ObjectEdge};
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
    /// `None` — подсказка из файла проекта испорчена: предмета она не называет.
    pub(super) fn cut_out(&self, object: &MaskObject) -> Option<ObjectMask> {
        let recipe = &self.recipe;
        let (reach, inside, crispness) = match object.edge {
            ObjectEdge::Hard => (recipe.soft_reach, Inside::Solid, recipe.hardness),
            ObjectEdge::Soft => (recipe.soft_reach, Inside::Solid, 0.0),
            ObjectEdge::Hair => (recipe.hair_reach, Inside::Gaps, 0.0),
        };
        Some(ObjectMask {
            cutout: Arc::new(Cutout {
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
            }),
            crispness: f64::from(crispness),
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
