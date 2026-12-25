//! Готовые кадры монтажа: помощник собирает тот же таймлайн, что и окно, и рисует его впрок.
use super::{
    helper::{Failure, Orders},
    task::{FramesShelf, FramesTask, OpenMontage, WeighTask},
};
use crate::{
    effect_trial::{HelperJudge, permits_now},
    engine::{
        automation::SoundAutomation,
        build_timeline,
        cache_care::CacheKind,
        cache_folder::cache_folder,
        ears::hear_for_motions,
        frame_costs::{Footage, FrameCosts, SeenAs},
        plan::PlaybackPlan,
        shelves::{Shelves, clean_shelf, detail_shelf, proxy_shelf, steady_shelf},
        steady_making::{ReadyPaths, needs_of},
    },
    project_file::unresolved_sources,
};
use media_engine::{
    Gpu,
    stacks::{ShownAs, StackShelf, Survey, make_stack, weigh_parts},
    steady::steady_known,
    timeline::{PixelSize, Timeline},
};
use std::{path::PathBuf, sync::atomic::AtomicBool};

impl FramesShelf {
    pub(crate) fn folder(self) -> PathBuf {
        cache_folder(match self {
            Self::Playback => CacheKind::Frames.folder(),
            Self::Originals => CacheKind::Originals.folder(),
        })
    }
}

pub(super) fn make(
    gpu: &Gpu,
    task: &FramesTask,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let timeline = timeline_of(gpu, &task.montage, &orders.is_cancelled)?;
    let shelf = StackShelf::open(task.shelf.folder());
    // Ролик меньшего размера на полке уже может лежать: он работу не отменяет.
    shelf.accept_from_width(task.order().size.width);
    let cancel = &orders.is_cancelled;
    Ok(make_stack(
        gpu,
        &shelf,
        &timeline,
        &task.order(),
        cancel,
        report,
    )?)
}

/// Кладёт цены туда, где их ждёт окно.
pub(super) fn weigh(
    gpu: &Gpu,
    task: &WeighTask,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let timeline = timeline_of(gpu, &task.montage, &orders.is_cancelled)?;
    let survey = Survey::of(&timeline);
    let mut costs = FrameCosts::of_card(&gpu.card());
    let shown = ShownAs {
        size: PixelSize {
            width: task.width,
            height: task.height,
        },
        proxies: task
            .proxies
            .as_ref()
            .map(|used| proxy_shelf(used.scale).without(&used.without)),
    };
    let seen = SeenAs {
        width: task.width,
        footage: match task.proxies {
            Some(_) => Footage::Proxies,
            None => Footage::Originals,
        },
    };
    let mut done = 0;
    let mut note = |part: i64, cost| {
        let surveyed = survey.parts.iter().find(|surveyed| surveyed.number == part);
        if let Some(print) = surveyed.and_then(|surveyed| surveyed.whole()) {
            costs.weighed(print, seen, cost);
        }
        done += 1;
        report(done as f32 / task.parts.len() as f32);
    };
    let cancel = &orders.is_cancelled;
    weigh_parts(gpu, &timeline, &task.parts, &shown, cancel, &mut note)?;
    costs.save_weighed();
    Ok(())
}

/// Тот же таймлайн, что собрало окно. Чего на диске ещё нет, того нет и в кадре: тогда отпечаток не
/// сойдётся, и работа не начнётся.
fn timeline_of(gpu: &Gpu, montage: &OpenMontage, cancel: &AtomicBool) -> Result<Timeline, Failure> {
    let mut project = montage.project()?;
    let (wanted, needs): (Vec<_>, Vec<_>) = needs_of(&project).into_iter().unzip();
    let (paths, _) = steady_known(&steady_shelf(u64::MAX), &needs);
    let ready = wanted.into_iter().zip(paths);
    let steadied: ReadyPaths = ready
        .filter_map(|(order, path)| Some((order, path?)))
        .collect();
    project.show_steady_pictures(steadied.pictures());
    hear_for_motions(&mut project, cancel)
        .map_err(|error| format!("The sound cannot be heard: {error}"))?;
    let plan = PlaybackPlan::snapshot(&project)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    let offline = unresolved_sources(&project).into_iter().collect();
    let shelves = Shelves {
        steadied,
        recipe: montage.recipe(),
        smooth: montage.smooth().shelf(),
        clean: clean_shelf(montage.noise()),
        detail: detail_shelf(montage.detail()),
        ..Shelves::of_system()
    };
    let permits = permits_now(&HelperJudge::new(gpu), &project);
    // Звука в этих роликах нет.
    let automation = SoundAutomation::default();
    Ok(build_timeline(
        &plan,
        &offline,
        &automation,
        &shelves,
        &permits,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::effect_permits::EffectPermits,
        model::fixtures::{Fixture, FixtureId},
        model::project::Project,
    };

    fn survey(project: &Project) -> Survey {
        let plan = PlaybackPlan::snapshot(project).unwrap();
        let (offline, permits) = (Default::default(), EffectPermits::default());
        let shelves = Shelves::within("/nonexistent");
        let automation = SoundAutomation::default();
        Survey::of(&build_timeline(
            &plan,
            &offline,
            &automation,
            &shelves,
            &permits,
        ))
    }

    #[test]
    fn the_helper_sees_the_same_montage_as_the_window() {
        for id in FixtureId::ALL {
            let project = Fixture::load(id).into_project();
            let known = survey(&project);
            // Второй раз из тех же данных: в отпечатке нет ничего случайного.
            assert_eq!(survey(&project), known, "{id:?}");
            let handed = OpenMontage::of(&project, &Shelves::of_system())
                .unwrap()
                .project()
                .unwrap();
            assert_eq!(survey(&handed), known, "{id:?}");
        }
    }
}
