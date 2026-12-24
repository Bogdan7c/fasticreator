//! Чего монтажу не хватает: этот вопрос задают и экспорт, и помощник, который его готовит.
use crate::{
    engine::{
        automation::SoundAutomation, build_timeline, effect_permits::EffectPermits,
        plan::PlaybackPlan, shelves::Shelves, steady_making::ReadyPaths,
    },
    model::project::Project,
    project_file::unresolved_sources,
};
use media_engine::timeline::VeilNeed;

/// Накидки, которых монтажу ещё не хватает. `steadied` — готовые пути камеры.
pub(crate) fn veils_to_make(
    project: &Project,
    steadied: ReadyPaths,
) -> Result<Vec<VeilNeed>, String> {
    let plan = PlaybackPlan::snapshot(project)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    let offline = unresolved_sources(project).into_iter().collect();
    let shelves = Shelves {
        steadied,
        ..Shelves::of_system()
    };
    // Ни звук, ни проверка эффектов на накидки не влияют.
    let (automation, permits) = (SoundAutomation::default(), EffectPermits::default());
    let timeline = build_timeline(&plan, &offline, &automation, &shelves, &permits);
    Ok(timeline.veils_to_make())
}
