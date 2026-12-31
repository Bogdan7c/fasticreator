//! Чего файлу не хватает: этот вопрос задают и экспорт, и помощник, который его готовит.
use crate::{
    cutouts::CutoutRecipe,
    mask_making::{FilmPart, masks_shown_in},
    model::{knowledge::Knowledge, project::Project},
    project_file::unresolved_sources,
    steady_making::ReadyPaths,
};
use media_engine::{
    cutouts::missing,
    timeline::{CutoutNeed, ShownTakes, VeilNeed},
};

/// Маски, которых файлу ещё не хватает.
pub(super) struct MaskNeeds {
    pub(super) veils: Vec<VeilNeed>,
    pub(super) cutouts: Vec<CutoutNeed>,
}

/// Маски остального монтажа файла не касаются: сверять их долго, а порча вдали от него сорвала бы и целый файл. `steadied` — готовые пути камеры: накидка лежит в выправленном кадре. Готовые маски читают и сверяют покадрово; `None` — об этом передумали.
pub(super) fn masks_to_make(
    part: FilmPart,
    project: &Project,
    steadied: ReadyPaths,
    recipe: &CutoutRecipe,
    is_wanted: &dyn Fn() -> bool,
) -> Result<Option<MaskNeeds>, String> {
    // Маска едет за выправленным кадром: пути, которые увидит картинка, обязаны знать и клипы.
    let knowledge = Knowledge::default().with_steady_pictures(steadied.pictures(project));
    let offline = unresolved_sources(project).into_iter().collect();
    let shown = masks_shown_in(part, project, &knowledge, &offline, recipe)?;
    let cutouts = shown.cutouts.iter().flat_map(ShownTakes::needs).collect();
    let cutouts = missing(cutouts, is_wanted);
    Ok(cutouts.map(|cutouts| MaskNeeds {
        veils: shown.veils,
        cutouts,
    }))
}

/// Надо ли просить помощника о масках. `None` — передумали.
pub(crate) fn lacks_masks(
    part: FilmPart,
    project: &Project,
    steadied: ReadyPaths,
    recipe: &CutoutRecipe,
    is_wanted: &dyn Fn() -> bool,
) -> Result<Option<bool>, String> {
    let needs = masks_to_make(part, project, steadied, recipe, is_wanted)?;
    Ok(needs.map(|needs| !needs.veils.is_empty() || !needs.cutouts.is_empty()))
}
