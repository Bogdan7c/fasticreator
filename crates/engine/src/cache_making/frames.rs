//! Готовые кадры монтажа: помощник собирает тот же таймлайн, что и окно, и рисует его впрок.
use super::{
    helper::{Failure, Orders},
    task::{FramesTask, OpenMontage, WeighTask},
};
use crate::{
    broken_physics::{Halt, PhysicsGuard, PhysicsWatch},
    frame_costs::{Footage, FrameCosts, SeenAs},
    frame_look::FrameLook,
    helper_channel::Skipped,
    model::knowledge::Knowledge,
    plan::Purpose,
    refusal::EngineRefusal,
    shelves::{Shelves, proxy_shelf},
    solids::SolidsWorks,
    whole_montage::{Assembly, Show, WholeMontage},
};
use media_engine::{
    Gpu,
    error::EngineError,
    stacks::{ShownAs, StackGrid, StackMaker, StackShelf, Survey, SurveyedPart, weigh_parts},
    time::{MediaTime, TICKS_PER_SECOND},
    timeline::{PixelSize, Timeline},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Всё, что помощник держит, пока рисует отрезок: монтаж вместе с падениями, которые для него посчитаны, и один кодер на все куски. Состояние тел живёт в видеопамяти, и пока оно цело,
/// следующий кусок рисуют без нового счёта.
pub(super) struct Studio {
    // Порядок важен: сперва кодер, потом читатели файлов, потом сам монтаж.
    maker: StackMaker,
    montage: WholeMontage,
    shelves: Shelves,
    /// Сколько раз файл с готовым падением подвёл посреди дела.
    let_downs: usize,
    /// Первый кусок. Остальные обязаны лечь на ту же катушку.
    first: FramesTask,
}

/// Чем кончился кусок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    Whole,
    /// Файл с готовым падением подвёл, и его считают заново. Ролика нет, а монтаж надо собрать снова.
    FallIsAnother,
}

impl Studio {
    pub(super) fn of<'a>(
        gpu: &Gpu,
        task: &FramesTask,
        kept: &'a mut Option<Self>,
        orders: &Orders,
    ) -> Result<&'a mut Self, Failure> {
        let studio = match kept {
            Some(studio) => studio,
            None => {
                // Кодер — прежде всего: монтаж собирают вместе с физикой, а она открывает видео сама, чтобы снять силуэты.
                let maker = StackMaker::open(gpu, task.size(), task.style)?;
                kept.insert(Self::with(maker, gpu, task, orders)?)
            }
        };
        if studio.first.shares_a_coder_with(task) {
            Ok(studio)
        } else {
            // Второй кодер здесь не открывают никогда: просить об этом должны были другого помощника.
            Err("This helper is busy with another film.".to_owned().into())
        }
    }

    fn with(
        maker: StackMaker,
        gpu: &Gpu,
        task: &FramesTask,
        orders: &Orders,
    ) -> Result<Self, Failure> {
        let shelves = task.montage.shelves();
        Ok(Self {
            maker,
            montage: assembled_by(gpu, &task.montage, &shelves, orders)?,
            shelves,
            let_downs: 0,
            first: task.clone(),
        })
    }

    /// Собирает монтаж снова: прежний построен по падению, которому больше не верят. Кодер остаётся тем же, открывать второй здесь нельзя.
    fn assembles_again(&mut self, gpu: &Gpu, orders: &Orders) -> Result<(), Failure> {
        self.let_downs += 1;
        let shelves = self.shelves.after_let_downs(self.let_downs);
        self.montage = assembled_by(gpu, &self.first.montage, &shelves, orders)?;
        Ok(())
    }

    /// Закрывает кодер раньше, чем закроются читатели файлов.
    pub(super) fn finish(self) -> Result<(), Failure> {
        let Self { maker, montage, .. } = self;
        let finished = maker.finish();
        drop(montage);
        Ok(finished?)
    }

    /// То же, но пишет процессор.
    #[cfg(test)]
    pub(super) fn plain(gpu: &Gpu, task: &FramesTask, orders: &Orders) -> Result<Self, Failure> {
        let maker = StackMaker::plain(gpu, task.size(), task.style, "ffv1")?;
        Self::with(maker, gpu, task, orders)
    }

    /// Посчитана ли физика этого куска.
    #[cfg(test)]
    pub(super) fn is_counted(&self, part: i64) -> bool {
        let timeline = &self.montage.timeline;
        let part = StackGrid::of(timeline).range(part, timeline.duration);
        self.montage.physics_over(part).is_counted()
    }
}

/// `kept` — чем рисовали прошлый кусок.
pub(super) fn make(
    gpu: &Gpu,
    task: &FramesTask,
    kept: &mut Option<Studio>,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let studio = Studio::of(gpu, task, kept, orders)?;
    while studio.draws(task, orders, report)? == Drawn::FallIsAnother {
        studio.assembles_again(gpu, orders)?;
    }
    Ok(())
}

impl Studio {
    fn draws(
        &mut self,
        task: &FramesTask,
        orders: &Orders,
        report: &mut dyn FnMut(f32),
    ) -> Result<Drawn, Failure> {
        let Self { maker, montage, .. } = self;
        let timeline = &montage.timeline;
        let print = match task.print() {
            Some(print) => print,
            None => {
                let part = SurveyedPart::alone(timeline, task.part);
                if part.is_waiting() {
                    return Err(Failure::Skipped(Skipped::TooEarly));
                }
                let Some(print) = part.whole() else {
                    return Err(Failure::Skipped(Skipped::Empty));
                };
                print
            }
        };
        let order = task.order(print);
        let shelf = StackShelf::open(task.shelf.folder());
        // Ролик меньшего размера на полке уже может лежать: он работу не отменяет.
        shelf.accept_from_width(order.size.width);
        let part = StackGrid::of(timeline).range(order.part, timeline.duration);
        let physics = montage.physics_over(part);
        let cancel = &orders.is_cancelled;
        wait_for_fall(&physics, cancel, report);
        // Останавливает кусок и сторож, и человек. Флажок у куска свой: начатый заново не должен забыть о просьбе человека.
        let halt = AtomicBool::new(cancel.load(Ordering::Relaxed));
        // Кадр, где предметы повисли, лежал бы на полке и после того, как причина исчезла.
        let mut guard = PhysicsGuard::new(&physics, &halt);
        let made = if guard.may_go_on() {
            maker.make(&shelf, timeline, &order, &halt, &mut |done| {
                if cancel.load(Ordering::Relaxed) {
                    halt.store(true, Ordering::Relaxed);
                }
                if guard.may_go_on() {
                    report(done);
                }
            })
        } else {
            Err(EngineError::Cancelled)
        };
        match guard.halted() {
            Some(Halt::Broke) => Err(Failure::Broken(EngineRefusal::Physics.into())),
            Some(Halt::Recounted) if !cancel.load(Ordering::Relaxed) => Ok(Drawn::FallIsAnother),
            _ => Ok(made.map(|()| Drawn::Whole)?),
        }
    }
}

/// Столько секунд падения — уже признак, что расчёт идёт.
const COUNTED_STEP: MediaTime = MediaTime::from_ticks(TICKS_PER_SECOND);
/// Как часто на него смотрят.
const LOOKS_EVERY: Duration = Duration::from_millis(20);

/// Ждёт падения, на котором стоит кусок. Первый же кадр ждал бы его и сам, но молча: в конце долгого падения это минуты, и помощника сочли бы зависшим. Здесь он подаёт голос, пока
/// расчёт продвигается.
fn wait_for_fall(physics: &PhysicsWatch, cancel: &AtomicBool, report: &mut dyn FnMut(f32)) {
    let mut reached = MediaTime::ZERO;
    while !physics.is_counted() && !cancel.load(Ordering::Relaxed) {
        let next = reached.saturating_add(COUNTED_STEP);
        if physics.is_counted_until(next) {
            reached = next;
            report(0.0);
        } else {
            std::thread::sleep(LOOKS_EVERY);
        }
    }
}

/// Кладёт цены туда, где их ждёт окно.
pub(super) fn weigh(
    gpu: &Gpu,
    task: &WeighTask,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let timeline = timeline_of(gpu, &task.montage, orders)?;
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

pub(super) fn timeline_of(
    gpu: &Gpu,
    montage: &OpenMontage,
    orders: &Orders,
) -> Result<Timeline, Failure> {
    assembled(gpu, montage, orders).map(|whole| whole.timeline)
}

/// Тот же монтаж, что собрало окно. Чего на диске ещё нет, того нет и в кадре: тогда отпечаток не
/// сойдётся, и работа не начнётся.
pub(super) fn assembled(
    gpu: &Gpu,
    montage: &OpenMontage,
    orders: &Orders,
) -> Result<WholeMontage, Failure> {
    assembled_by(gpu, montage, &montage.shelves(), orders)
}

/// То же с этими полками: испорченные файлы помнят они.
fn assembled_by(
    gpu: &Gpu,
    montage: &OpenMontage,
    shelves: &Shelves,
    orders: &Orders,
) -> Result<WholeMontage, Failure> {
    let solids = SolidsWorks::new(gpu.clone(), Arc::new(|| {})).map_err(|error| {
        eprintln!("cache: физика не завелась: {error}");
        Failure::Broken(EngineRefusal::Physics.into())
    })?;
    orders.rule(solids.valve());
    let whole = WholeMontage::assemble(Assembly {
        gpu,
        project: montage.project()?,
        knowledge: &Knowledge::default(),
        shelves: shelves.clone(),
        solids: &solids,
        purpose: Purpose::Final,
        // Звука в этих роликах нет.
        show: Show::Picture(FrameLook::Finished),
        cancel: &orders.is_cancelled,
        because: trace::Causes::UNKNOWN,
    });
    Ok(whole.map_err(|error| error.to_string())?)
}

#[cfg(test)]
#[path = "studio_tests.rs"]
mod studio_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        automation::SoundAutomation,
        cache_making::same_as_window_tests::every_choice_reaches_the_helper,
        editor::{CompoundEdit, DocumentChange, EditorCommand, EditorController},
        effect_permits::EffectPermits,
        model::{
            fixtures::{Fixture, FixtureId},
            project::{FrameEdit, LinkPolicy, LookEdit, Place, Project, SequenceId},
            settings::FrameAspectPreset,
        },
        plan::PlaybackPlan,
        shelves::{FootageLooks, Shelves},
        timeline::build_timeline,
    };
    use media_engine::render::{FrameRenderer, RenderPace};
    use std::time::Instant;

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
            let timeline = timeline_of(&gpu, &heard, &Orders::default()).unwrap();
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

    /// Кадр в другом формате и графика в другом виде показаны в окне по-своему. Собери помощник основной вид — отпечатки не сошлись бы, и готовых кадров там не было бы никогда.
    #[test]
    fn the_helper_sees_the_look_and_the_format_that_are_open() {
        let mut editor = EditorController::new(Fixture::load(FixtureId::MixedMedia).into_project());
        let nothing = Knowledge::default();
        let clip = editor.document().tracks()[0].clips()[0].id();
        let fold = CompoundEdit::Fold {
            clips: vec![clip],
            links: LinkPolicy::IgnoreLinks,
            center: None,
        };
        let folded = editor.apply(Place::MAIN, EditorCommand::Compound(fold));
        assert!(folded.is_ok(), "{folded:?}");
        let compound = editor.document().compounds().last().unwrap().id();
        let look = CompoundEdit::Look {
            compound,
            edit: LookEdit::Add { like: None },
        };
        let added = editor.apply(Place::MAIN, EditorCommand::Compound(look));
        let DocumentChange::LookAdded { look } = *added.unwrap().change() else {
            panic!("вид должен появиться")
        };
        let inside = Place {
            sequence: SequenceId::Compound(compound),
            look: Some(look),
            format: None,
        };
        let seen = editor.document().seen_from(inside, &nothing).unwrap();
        let mut style = seen.clip(clip).unwrap().style().clone();
        style.opacity = 40.0;
        let fade = EditorCommand::SetClipStyle { clip, style };
        editor.apply(inside, fade).unwrap();
        let frame = FrameEdit::Add {
            size: FrameAspectPreset::Portrait.frame_size(),
            name: String::new(),
        };
        let added = editor.apply(Place::MAIN, EditorCommand::Frames(frame));
        let DocumentChange::FormatAdded { format } = *added.unwrap().change() else {
            panic!("формат должен появиться")
        };
        let vertical = Place {
            format: Some(format),
            ..Place::MAIN
        };
        let shelves = Shelves::of_system(FootageLooks::usual());
        for (place, usual) in [
            (
                inside,
                Place {
                    look: None,
                    ..inside
                },
            ),
            (vertical, Place::MAIN),
        ] {
            let seen = |place| editor.document().seen_from(place, &nothing).unwrap();
            let shown = seen(place);
            assert_ne!(survey(&shown), survey(&seen(usual)), "{place:?}");
            let handed = OpenMontage::of(&shown, &shelves).unwrap();
            assert_eq!(
                survey(&handed.project().unwrap()),
                survey(&shown),
                "{place:?}"
            );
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
        let timeline = timeline_of(&gpu, &montage, &Orders::default());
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
        let Ok(timeline) = timeline_of(&gpu, &montage, &Orders::default()) else {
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
