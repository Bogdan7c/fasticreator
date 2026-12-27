//! Готовые кадры монтажа: помощник собирает тот же таймлайн, что и окно, и рисует его впрок.
use super::{
    helper::{Failure, Orders},
    task::{FramesShelf, FramesTask, OpenMontage, WeighTask},
};
use crate::model::knowledge::Knowledge;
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
        shelves::{Shelves, proxy_shelf, steady_shelf},
        solids::{SolidsWorks, Stock},
        steady_making::{ReadyPaths, found, needs_of},
    },
    model::ids::MediaId,
    project_file::unresolved_sources,
};
use media_engine::{
    Gpu,
    stacks::{ShownAs, StackShelf, Survey, make_stack, weigh_parts},
    steady::steady_known,
    timeline::{PixelSize, Timeline},
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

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
pub(super) fn timeline_of(
    gpu: &Gpu,
    montage: &OpenMontage,
    cancel: &AtomicBool,
) -> Result<Timeline, Failure> {
    let project = montage.project()?;
    let (wanted, needs): (Vec<_>, Vec<_>) = needs_of(&project).into_iter().unzip();
    let (paths, _) = steady_known(&steady_shelf(u64::MAX), &needs);
    let ready = wanted.into_iter().zip(paths);
    let steadied: ReadyPaths = ready.map(|(order, path)| (order, found(path))).collect();
    let knowledge = Knowledge::default();
    let knowledge = knowledge.with_steady_pictures(steadied.pictures(&project));
    let (project, knowledge) = hear_for_motions(project, &knowledge, cancel)
        .map_err(|error| format!("The sound cannot be heard: {error}"))?;
    let offline: HashSet<MediaId> = unresolved_sources(&project).into_iter().collect();
    let shelves = Shelves {
        steadied,
        ..montage.shelves()
    };
    let permits = permits_now(&HelperJudge::new(gpu), &project);
    let solids = SolidsWorks::new(gpu.clone(), Arc::new(|| {}))
        .map_err(|error| format!("The physics cannot start: {error}"))?;
    let stock = Stock {
        offline: offline.clone(),
        shelves: shelves.clone(),
        permits: permits.clone(),
        purpose: crate::engine::plan::Purpose::Final,
    };
    let plan = PlaybackPlan::snapshot_with(&project, &knowledge, Some(solids.maker(stock)))
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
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
        cache_making::same_as_window_tests::every_choice_reaches_the_helper,
        engine::{effect_permits::EffectPermits, shelves::FootageLooks},
        model::fixtures::{Fixture, FixtureId},
        model::project::Project,
    };
    use media_engine::{
        render::{FrameRenderer, RenderPace},
        time::MediaTime,
    };
    use std::time::{Duration, Instant};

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

    /// С другими настройками помощник искал бы и клал не те готовые копии, что ждёт окно.
    #[test]
    fn the_helper_improves_footage_the_way_the_window_does() {
        let gpu = media_engine::test_support::gpu();
        every_choice_reaches_the_helper("frames-looks", |project, window| {
            let handed = OpenMontage::of(project, window).unwrap();
            let text = serde_json::to_string(&handed).unwrap();
            let heard: OpenMontage = serde_json::from_str(&text).unwrap();
            let timeline = timeline_of(&gpu, &heard, &AtomicBool::new(false)).unwrap();
            (timeline, heard.shelves())
        });
    }

    #[test]
    fn the_helper_sees_the_same_montage_as_the_window() {
        for id in FixtureId::ALL {
            let project = Fixture::load(id).into_project();
            let known = survey(&project);
            // Второй раз из тех же данных: в отпечатке нет ничего случайного.
            assert_eq!(survey(&project), known, "{id:?}");
            let handed = OpenMontage::of(&project, &Shelves::of_system(FootageLooks::usual()))
                .unwrap()
                .project()
                .unwrap();
            assert_eq!(survey(&handed), known, "{id:?}");
        }
    }

    /// Самые долгие кадры проекта, если рисовать их подряд: средняя цена куска прячет одиночную заминку.
    /// Проект — в `FASTICREATOR_COST_PROJECT`, запускать с `--release -- --ignored --nocapture`.
    #[test]
    #[ignore = "замер, а не проверка"]
    fn frame_by_frame_cost() {
        let path = std::env::var("FASTICREATOR_COST_PROJECT").unwrap();
        let project = crate::project_file::decode(&std::fs::read(path).unwrap()).unwrap();
        let montage =
            OpenMontage::of(&project, &Shelves::of_system(FootageLooks::usual())).unwrap();
        let gpu = media_engine::test_support::gpu();
        let timeline = timeline_of(&gpu, &montage, &AtomicBool::new(false));
        let Ok(timeline) = timeline else {
            panic!("монтаж не собрался");
        };
        let started = Instant::now();
        let parts = Survey::of(&timeline).parts.len();
        eprintln!("разбор {parts} кусков для кеша: {:?}", started.elapsed());
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let mut costs = Vec::new();
        for at in timeline_moments(&timeline) {
            let started = Instant::now();
            let frame = renderer.render(&timeline, at, timeline.canvas).unwrap();
            let prepared = started.elapsed();
            if let Some(submission) = frame.submission {
                gpu.wait(submission, Duration::from_secs(5)).unwrap();
            }
            costs.push((started.elapsed(), prepared, at));
        }
        let mean = costs.iter().map(|(whole, ..)| *whole).sum::<Duration>() / costs.len() as u32;
        eprintln!("в среднем {mean:?}, кадров {}", costs.len());
        costs.sort_by_key(|(whole, ..)| std::cmp::Reverse(*whole));
        for (whole, prepared, at) in costs.iter().take(16) {
            eprintln!(
                "{:.3} c: {whole:?}, из них процессор {prepared:?}",
                at.as_secs_f64()
            );
        }
    }

    /// Успевает ли показ: кадры рисуются в ритме проигрывания, и опоздавшие видны поимённо. Запускать так же, как замер
    /// выше; `FASTICREATOR_COST_FRAMES` — папка с готовыми кадрами, если показывать надо с ними.
    #[test]
    #[ignore = "замер, а не проверка"]
    fn frames_late_for_the_show() {
        let path = std::env::var("FASTICREATOR_COST_PROJECT").unwrap();
        let project = crate::project_file::decode(&std::fs::read(path).unwrap()).unwrap();
        let montage =
            OpenMontage::of(&project, &Shelves::of_system(FootageLooks::usual())).unwrap();
        let gpu = media_engine::test_support::gpu();
        let Ok(timeline) = timeline_of(&gpu, &montage, &AtomicBool::new(false)) else {
            panic!("монтаж не собрался");
        };
        let timeline = Arc::new(timeline);
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let moments = timeline_moments(&timeline);
        // Физику считают в фоне ещё до показа, и начало к нему уже вернулось.
        for at in [moments[moments.len() - 1], moments[0]] {
            renderer.render(&timeline, at, timeline.canvas).unwrap();
        }
        let stacks = std::env::var_os("FASTICREATOR_COST_FRAMES");
        let stacks = stacks.map(|folder| StackShelf::open(folder.into()));
        let mut stacked = 0;
        let started = Instant::now();
        let mut late = Vec::new();
        for at in moments {
            let due = Duration::from_secs_f64(at.as_secs_f64());
            std::thread::sleep(due.saturating_sub(started.elapsed()));
            let began = Instant::now();
            let frame = match &stacks {
                Some(stacks) => renderer.render_with_stacks(&timeline, at, timeline.canvas, stacks),
                None => renderer.render(&timeline, at, timeline.canvas),
            };
            let frame = frame.unwrap();
            stacked += usize::from(frame.stacked > 0);
            if let Some(submission) = frame.submission {
                gpu.wait(submission, Duration::from_secs(5)).unwrap();
            }
            let length = timeline.frame_rate.frame_start(1).as_secs_f64();
            if began.elapsed().as_secs_f64() > length {
                late.push((at.as_secs_f64(), began.elapsed()));
            }
        }
        eprintln!(
            "показ занял {:?}, со склейкой {stacked}, долгие кадры:",
            started.elapsed()
        );
        for (at, spent) in late {
            eprintln!("{at:.3} c: {spent:?}");
        }
    }

    fn timeline_moments(timeline: &Timeline) -> Vec<MediaTime> {
        let count = timeline.frame_rate.frame_index(timeline.duration);
        let frames = 0..count;
        frames
            .map(|frame| timeline.frame_rate.frame_start(frame))
            .collect()
    }
}
