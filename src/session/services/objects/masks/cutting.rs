//! Чем и как вырезать предметы: выбор человека, снятый в миг заказа.
use crate::engine::{cutouts::CutoutRecipe, models::chosen};
use media_engine::cutouts::MakingOrder;
use model_store::{Catalogue, Model};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Cutting {
    /// Браться ли за маску сразу после щелчка. Иначе ждут, пока попросят.
    pub starts_at_once: bool,
    pub order: MakingOrder,
    /// Имя сети, которая держит предмет. `None` — первая из каталога.
    pub holder: Option<String>,
    /// Имя сети, которая рисует край.
    pub edge: Option<String>,
    /// Короткая сторона кадра, в котором смотрят на край.
    pub detail: u32,
    /// Ширина полосы у обычного края и у волос, в долях короткой стороны кадра.
    pub soft_reach: f32,
    pub hair_reach: f32,
    /// Чёткость режима Hard: от нуля до единицы.
    pub hardness: f32,
    /// Сколько секунд одна правка перетекает в соседнюю.
    pub fix_blend: f32,
}

impl Cutting {
    /// Сети, без которых не вырезать: сначала та, что держит предмет, потом та, что рисует край.
    pub fn networks(&self, catalogue: &Catalogue) -> [Model; 2] {
        [
            chosen(&catalogue.tracking, self.holder.as_deref()).clone(),
            chosen(&catalogue.matting, self.edge.as_deref()).clone(),
        ]
    }

    /// Рецепт. Он один у окна, служб, экспорта и кадров для программ: с другим нашлись бы другие маски. `folder` — где лежит сеть.
    pub fn recipe(
        &self,
        catalogue: &Catalogue,
        folder: impl Fn(&Model) -> PathBuf,
    ) -> CutoutRecipe {
        let [holder, edge] = self.networks(catalogue);
        CutoutRecipe {
            follower: folder(&holder),
            edge: folder(&edge),
            detail: self.detail,
            soft_reach: self.soft_reach,
            hair_reach: self.hair_reach,
            hardness: self.hardness,
            fix_blend: self.fix_blend,
        }
    }

    /// Тот же рецепт, где вместо папок имена сетей: им отличают одну маску от другой там, где до диска дела нет.
    pub(super) fn recipe_by_names(&self, catalogue: &Catalogue) -> CutoutRecipe {
        self.recipe(catalogue, |model| PathBuf::from(&model.id))
    }
}
