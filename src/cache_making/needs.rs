//! Чего монтажу не хватает: этот вопрос задают и экспорт, и помощник, который его готовит.
use crate::{
    engine::{
        automation::SoundAutomation,
        build_timeline,
        cutouts::CutoutRecipe,
        effect_permits::EffectPermits,
        plan::PlaybackPlan,
        shelves::{FootageLooks, Shelves},
        smooth_frames::SmoothRecipe,
        steady_making::ReadyPaths,
    },
    model::{knowledge::Knowledge, project::Project},
    project_file::unresolved_sources,
};
use media_engine::{
    cutouts::missing,
    denoise::NoiseLook,
    detail::DetailLook,
    smooth::SmoothLook,
    timeline::{CutoutNeed, VeilNeed},
};
use std::sync::Arc;

/// Предметы вырезают из исходных кадров: как те чистят и сглаживают, на маски не влияет, и подойдёт любой
/// ответ.
fn looks_that_do_not_matter() -> FootageLooks {
    FootageLooks {
        noise: NoiseLook::default(),
        detail: DetailLook::default(),
        smooth: SmoothRecipe {
            look: SmoothLook::default(),
            shutter: 0.0,
        },
    }
}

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
    let plan = PlaybackPlan::snapshot_with(project, &knowledge, None)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    let offline = unresolved_sources(project).into_iter().collect();
    let shelves = Shelves {
        steadied,
        recipe: Arc::new(recipe.clone()),
        ..Shelves::of_system(looks_that_do_not_matter())
    };
    // Ни звук, ни проверка эффектов на накидки не влияют, а маска непроверенного эффекта досчитается зря, но верно.
    let (automation, permits) = (SoundAutomation::default(), EffectPermits::default());
    let timeline = build_timeline(&plan, &offline, &automation, &shelves, &permits);
    Ok(MaskNeeds {
        veils: timeline.veils_to_make(),
        cutouts: missing(timeline.cutouts_to_make()),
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
