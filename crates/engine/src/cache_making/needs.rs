//! Чего монтажу не хватает: этот вопрос задают и экспорт, и помощник, который его готовит.
use crate::{
    cutouts::CutoutRecipe,
    mask_making::masks_shown,
    model::{knowledge::Knowledge, project::Project},
    project_file::unresolved_sources,
    steady_making::ReadyPaths,
};
use media_engine::{
    cutouts::missing,
    timeline::{CutoutNeed, ShownTakes, VeilNeed},
};

/// Маски, которых монтажу ещё не хватает.
pub(super) struct MaskNeeds {
    pub(super) veils: Vec<VeilNeed>,
    pub(super) cutouts: Vec<CutoutNeed>,
}

/// `steadied` — готовые пути камеры: накидка лежит в выправленном кадре.
pub(super) fn masks_to_make(
    project: &Project,
    steadied: ReadyPaths,
    recipe: &CutoutRecipe,
) -> Result<MaskNeeds, String> {
    // Маска едет за выправленным кадром: пути, которые увидит картинка, обязаны знать и клипы.
    let knowledge = Knowledge::default().with_steady_pictures(steadied.pictures(project));
    let offline = unresolved_sources(project).into_iter().collect();
    let shown = masks_shown(project, &knowledge, &offline, recipe)?;
    Ok(MaskNeeds {
        veils: shown.veils,
        cutouts: missing(shown.cutouts.iter().flat_map(ShownTakes::needs).collect()),
    })
}

/// Надо ли просить помощника о масках.
pub(crate) fn lacks_masks(
    project: &Project,
    steadied: ReadyPaths,
    recipe: &CutoutRecipe,
) -> Result<bool, String> {
    let needs = masks_to_make(project, steadied, recipe)?;
    Ok(!needs.veils.is_empty() || !needs.cutouts.is_empty())
}
