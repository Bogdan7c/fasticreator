//! Монтаж, собранный целиком и без окна: таким он ляжет в файл.
//!
//! Собирают его те, у кого нет служб окна: помощник, который рисует кадры впрок, и порт, который отдаёт кадры и звук
//! чужим программам. Готовое — пути камеры, копии без шума, маски — они берут с тех же полок, что и окно; чего там нет, того
//! в картинке пока нет.
use crate::{
    automation::{SoundAutomation, listen_to},
    ears::hear_for_motions,
    effect_trial::{HelperJudge, permits_now},
    frame_look::FrameLook,
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        project::{ClipContent, Project},
        time::{Time, TimeRange},
    },
    plan::{MontagePlan, PlaybackPlan, Purpose, SnapshotError},
    project_file::unresolved_sources,
    shelves::{Shelves, steady_shelf},
    solids::{SolidsWorks, Stock},
    steady_making::{ReadyPaths, found, needs_of},
    timeline::{build_timeline, build_timeline_in},
};
use media_engine::{Gpu, error::EngineError, steady::steady_known, timeline::Timeline};
use std::{collections::HashSet, sync::atomic::AtomicBool};

/// Что собрать.
pub(crate) struct Assembly<'a> {
    pub gpu: &'a Gpu,
    pub project: Project,
    pub knowledge: &'a Knowledge,
    /// Полки того, для кого собирают. Пути камеры на них кладут заново.
    pub shelves: Shelves,
    pub solids: &'a SolidsWorks,
    pub purpose: Purpose,
    pub show: Show,
    pub cancel: &'a AtomicBool,
}

/// Ради чего собирают.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Show {
    /// Ради кадров. Файлов под приглушение и чистку голоса не слушают.
    Picture(FrameLook),
    /// Ради звука: приглушение дорожек и чистка голоса считаются до первого отсчёта.
    Sound,
}

/// От чего зависит то, что просили: картинке нет дела до потерянной музыки, а звуку — до потерянного кадра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// То, что видно, и звуки, под которые оно движется.
    Picture,
    /// То, что слышно, и картинка, на удары которой отвечают инструменты.
    Sound,
    /// Готовый ролик: и то, и другое.
    Both,
}

impl Show {
    const fn side(&self) -> Side {
        match self {
            Self::Picture(_) => Side::Picture,
            Self::Sound => Side::Sound,
        }
    }
}

/// Собранный монтаж.
pub(crate) struct WholeMontage {
    pub plan: PlaybackPlan,
    pub timeline: Timeline,
    side: Side,
    /// Чьих файлов нет на месте.
    offline: HashSet<MediaId>,
    /// Чей путь камеры ещё не посчитан: такой клип показан, как он снят.
    unsteady: HashSet<MediaId>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum AssemblyError {
    #[error("The sound cannot be heard: {0}")]
    Unheard(#[from] EngineError),
    #[error("The project cannot be read: {0:?}")]
    Unreadable(#[from] SnapshotError),
}

impl WholeMontage {
    pub fn assemble(assembly: Assembly<'_>) -> Result<Self, AssemblyError> {
        let Assembly {
            gpu,
            project,
            knowledge,
            shelves,
            solids,
            purpose,
            show,
            cancel,
        } = assembly;
        let (wanted, needs): (Vec<_>, Vec<_>) = needs_of(&project).into_iter().unzip();
        // За пределом полки следит тот, кто на неё кладёт.
        let (paths, _) = steady_known(&steady_shelf(u64::MAX), &needs);
        let unsteady = wanted.iter().zip(&paths);
        let unsteady = unsteady.filter(|(_, path)| path.is_none());
        let unsteady = unsteady.map(|(order, _)| order.source).collect();
        let ready = wanted.into_iter().zip(paths);
        let steadied: ReadyPaths = ready.map(|(order, path)| (order, found(path))).collect();
        let knowledge = knowledge.with_steady_pictures(steadied.pictures(&project));
        let (project, knowledge) = hear_for_motions(project, &knowledge, cancel)?;
        let offline: HashSet<MediaId> = unresolved_sources(&project).into_iter().collect();
        let shelves = Shelves {
            steadied,
            ..shelves
        };
        let permits = permits_now(&HelperJudge::new(gpu), &project);
        let stock = Stock {
            offline: offline.clone(),
            shelves: shelves.clone(),
            permits: permits.clone(),
            purpose,
        };
        let worlds = Some(solids.maker(stock));
        let plan = PlaybackPlan::snapshot_with(&project, &knowledge, worlds)?;
        let side = show.side();
        let timeline = match show {
            Show::Picture(look) => build_timeline_in(look, &plan, &offline, &shelves, &permits),
            Show::Sound => {
                let automation = SoundAutomation::of(&plan, &listen_to(&plan, cancel)?);
                build_timeline(&plan, &offline, &automation, &shelves, &permits)
            }
        };
        Ok(Self {
            plan,
            timeline,
            side,
            offline,
            unsteady,
        })
    }

    /// Нет ли на месте файла, от которого этот отрезок зависит.
    pub fn misses_files(&self, within: TimeRange) -> bool {
        self.uses(within, &self.offline)
    }

    /// Есть ли в отрезке клип, которому ещё не посчитали путь камеры. На звук он не влияет.
    pub fn is_unsteady(&self, within: TimeRange) -> bool {
        self.side != Side::Sound && self.uses(within, &self.unsteady)
    }

    fn uses(&self, within: TimeRange, sources: &HashSet<MediaId>) -> bool {
        let mut is_used = false;
        if !sources.is_empty() {
            let montage = self.plan.montage();
            sources_within(&self.plan, montage, within, self.side, &mut |source| {
                is_used |= sources.contains(&source);
            });
        }
        is_used
    }
}

/// Называет каждый материал отрезка, от которого зависит эта сторона монтажа, спускаясь и в составные клипы. Внутри
/// составного смотрим всё содержимое: переход и смена скорости заглядывают и за показанный кусок.
pub(crate) fn sources_within(
    plan: &PlaybackPlan,
    montage: &MontagePlan,
    range: TimeRange,
    side: Side,
    visit: &mut dyn FnMut(MediaId),
) {
    let visual = (side != Side::Sound).then(|| montage.visual());
    let audio = (side != Side::Picture).then(|| montage.audio());
    let clips = visual
        .into_iter()
        .chain(audio)
        .flat_map(|branch| branch.tracks())
        .filter(|track| track.contributes_to_output())
        .flat_map(|track| track.clips())
        .filter(|clip| clip.enabled() && clip.timeline().intersects(range));
    for clip in clips {
        // О готовом ролике спрашивают иначе: в нём звук, под который движутся, и так слышен.
        if side != Side::Both {
            clip.listened_files().for_each(&mut *visit);
        }
        let answers_hits = clip.performance().is_some_and(|own| own.hits().is_some());
        if side == Side::Sound && answers_hits {
            // Удары считает физика, и началась она раньше отрезка.
            if let Ok(before) = TimeRange::new(Time::ZERO, range.end()) {
                sources_within(plan, montage, before, Side::Picture, visit);
            }
        }
        match clip.content() {
            ClipContent::Media(source) => visit(*source),
            ClipContent::Compound(compound) => {
                let Some(inner) = plan.compound(*compound) else {
                    continue;
                };
                // У пустого содержимого нет и материалов.
                if let Ok(whole) = TimeRange::new(Time::ZERO, inner.duration()) {
                    sources_within(plan, inner, whole, side, visit);
                }
            }
            // Картинку частицы держит сам клип: больше её взять негде.
            ClipContent::Simulation(simulation) => {
                simulation.media().into_iter().for_each(&mut *visit)
            }
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Matter
            | ClipContent::Instrument(_)
            | ClipContent::Force => {}
        }
    }
}
