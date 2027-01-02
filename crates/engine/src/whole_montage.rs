//! Монтаж, собранный целиком и без окна: таким он ляжет в файл.
//!
//! Собирают его те, у кого нет служб окна: помощник, который рисует кадры впрок, и порт, который отдаёт кадры и звук
//! чужим программам. Готовое — пути камеры, копии без шума, маски — они берут с тех же полок, что и окно; чего там нет, того
//! в картинке пока нет.
use crate::{
    automation::{SoundAutomation, listen_to},
    broken_physics::PhysicsWatch,
    ears::hear_for_motions,
    effect_permits::EffectPermits,
    effect_trial::{HelperJudge, permits_now},
    frame_look::FrameLook,
    helpers::Alone,
    model::{
        ear::HeardSounds,
        ids::{ClipId, MediaId},
        knowledge::Knowledge,
        project::{ClipContent, Project},
        time::{Time, TimeRange},
    },
    plan::{MontagePlan, PlaybackPlan, Purpose, SnapshotError, track::PlaybackClip},
    project_file::unresolved_sources,
    shelves::{Shelves, steady_shelf},
    solids::{DocumentPrint, FinalBodies, NotWhole, SolidsWorks, Stock},
    steady_making::known_paths,
    timeline::{build_timeline, build_timeline_in},
};
use media_engine::{
    Gpu,
    error::EngineError,
    stacks::Absent,
    time::{Frames, MediaRange},
    timeline::Timeline,
};
use std::{
    collections::{BTreeSet, HashSet},
    sync::atomic::AtomicBool,
};
use trace::Causes;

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
    /// Из-за чего его собирают: журналу, чтобы пересчёт физики было с чем связать.
    pub because: Causes,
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
    /// Всё, что слышно движениям, если что-то из этого пришлось прослушать самим.
    pub heard: Option<HeardSounds>,
}

#[derive(Debug, thiserror::Error)]
pub enum AssemblyError {
    #[error("The sound cannot be heard: {0}")]
    Unheard(#[from] EngineError),
    #[error("The project cannot be read: {0:?}")]
    Unreadable(#[from] SnapshotError),
}

/// Монтаж, о котором узнали всё, от чего зависят и картинка, и звук, и физика.
struct Settled {
    project: Project,
    knowledge: Knowledge,
    /// [`WholeMontage::heard`].
    heard: Option<HeardSounds>,
    offline: HashSet<MediaId>,
    unsteady: HashSet<MediaId>,
    shelves: Shelves,
    permits: EffectPermits,
}

impl Settled {
    fn of(
        (gpu, shelves): (&Gpu, Shelves),
        project: Project,
        knowledge: &Knowledge,
        cancel: &AtomicBool,
    ) -> Result<Self, AssemblyError> {
        // За пределом полки следит тот, кто на неё кладёт.
        let steadied = known_paths(&project, knowledge, &steady_shelf(u64::MAX));
        let unsteady = steadied.waiting().map(|order| order.source).collect();
        let knowledge = knowledge.with_steady_pictures(steadied.pictures(&project));
        let known = knowledge.heard().clone();
        let (project, knowledge) = hear_for_motions(project, &knowledge, cancel)?;
        Ok(Self {
            heard: Some(knowledge.heard().clone()).filter(|heard| *heard != known),
            offline: unresolved_sources(&project).into_iter().collect(),
            unsteady,
            shelves: Shelves {
                steadied,
                ..shelves
            },
            permits: permits_now(&HelperJudge::new(gpu), &project, &Alone::until(cancel)),
            project,
            knowledge,
        })
    }
}

/// Что собралось для файла рядом с проектом.
pub enum ForFile {
    /// В монтаже никто не падает.
    Nobody,
    /// Не хватает вот этого: с ним падение будет другим, и писать пока нечего.
    NotYet(BTreeSet<Absent>),
    Whole(FinalBodies),
}

/// Тела монтажа, какими их увидит экспорт. Ни картинки, ни звука для этого не собирают. `document` — отпечаток того же падения по одному документу: `project` здесь
/// уже под звуком, и по нему этого отпечатка не узнать.
pub fn bodies_for_file(
    (gpu, shelves): (&Gpu, Shelves),
    solids: &SolidsWorks,
    (project, knowledge): (Project, &Knowledge),
    document: DocumentPrint,
    cancel: &AtomicBool,
) -> Result<ForFile, AssemblyError> {
    let settled = Settled::of((gpu, shelves), project, knowledge, cancel)?;
    let stock = Stock {
        offline: settled.offline,
        shelves: settled.shelves,
        permits: settled.permits,
        purpose: Purpose::Final,
    };
    let worlds = Some(solids.maker(stock));
    let plan = PlaybackPlan::snapshot_with(&settled.project, &settled.knowledge, worlds)?;
    let Some(bodies) = plan.bodies() else {
        return Ok(ForFile::Nobody);
    };
    Ok(match FinalBodies::of(solids, &bodies, document) {
        Ok(Some(bodies)) => ForFile::Whole(bodies),
        Ok(None) => ForFile::Nobody,
        Err(NotWhole(absent)) => ForFile::NotYet(absent),
    })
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
            because,
        } = assembly;
        let Settled {
            project,
            knowledge,
            heard,
            offline,
            unsteady,
            shelves,
            permits,
        } = Settled::of((gpu, shelves), project, knowledge, cancel)?;
        let stock = Stock {
            offline: offline.clone(),
            shelves: shelves.clone(),
            permits: permits.clone(),
            purpose,
        };
        let worlds = Some(solids.maker_because(stock, because));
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
            heard,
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

    /// На чью физику опирается отрезок: картинке нужны места предметов, а звуку — их удары, в том числе прежние, чей звон ещё слышен.
    pub fn physics_over(&self, within: MediaRange) -> PhysicsWatch {
        let frames = Frames::of_montage(within, self.timeline.frame_rate);
        match self.side {
            Side::Picture => PhysicsWatch::of_picture(&self.timeline, &frames),
            Side::Sound => PhysicsWatch::of_sound(&self.timeline, within),
            Side::Both => PhysicsWatch::of_film(&self.timeline, &frames, within),
        }
    }

    /// Сорвалась ли физика хоть где-нибудь в монтаже, пусть её и не видно: с тем же расчётом следующая просьба вышла бы не лучше.
    pub fn has_broken_physics(&self) -> bool {
        let mut worlds = self.plan.every_montage().filter_map(|montage| {
            let mut clips = montage.clips();
            clips.find_map(PlaybackClip::bodies)
        });
        worlds.any(|bodies| bodies.broken().is_some())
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
            sources_of_hits(plan, montage, range.end(), visit);
        }
        sources_of(plan, clip, side, visit);
    }
}

/// Материалы самого клипа.
fn sources_of(
    plan: &PlaybackPlan,
    clip: &PlaybackClip,
    side: Side,
    visit: &mut dyn FnMut(MediaId),
) {
    match clip.content() {
        ClipContent::Media(source) => visit(*source),
        ClipContent::Compound(compound) => {
            let Some(inner) = plan.compound(*compound) else {
                return;
            };
            // У пустого содержимого нет и материалов.
            if let Ok(whole) = TimeRange::new(Time::ZERO, inner.duration()) {
                sources_within(plan, inner, whole, side, visit);
            }
        }
        // Картинку частицы держит сам клип: больше её взять негде.
        ClipContent::Simulation(simulation) => simulation.media().into_iter().for_each(visit),
        ClipContent::Text { .. }
        | ClipContent::Shape(_)
        | ClipContent::Adjustment
        | ClipContent::Group { .. }
        | ClipContent::Matter
        | ClipContent::Instrument(_)
        | ClipContent::Force => {}
    }
}

/// Материалы, от которых зависят удары, слышные до момента `end`: физика началась раньше любого отрезка. Важны только те, кто
/// в ней участвует, и предметы, форму которых берёт вещество. Фон, мимо которого все падают, на удары не влияет.
fn sources_of_hits(
    plan: &PlaybackPlan,
    montage: &MontagePlan,
    end: Time,
    visit: &mut dyn FnMut(MediaId),
) {
    let Ok(before) = TimeRange::new(Time::ZERO, end) else {
        return;
    };
    let takes_part = |clip: &&PlaybackClip| clip.enabled() && clip.timeline().intersects(before);
    let tracks = montage.visual().tracks();
    let shown = tracks.iter().filter(|track| track.contributes_to_output());
    let shown = shown.flat_map(|track| track.clips()).filter(takes_part);
    let own: Vec<_> = shown.filter(|clip| clip.physics().is_some()).collect();
    // Сосуд и источник вещество видит и на скрытой дорожке.
    let poured = own.iter().filter_map(|clip| clip.physics());
    let poured = poured.filter(|physics| physics.comes_from().needs_object());
    let forms = poured.filter_map(|physics| physics.grips()[0].as_ref());
    let forms: HashSet<ClipId> = forms.flat_map(|grip| grip.pieces.iter().copied()).collect();
    let all = tracks.iter().flat_map(|track| track.clips());
    let forms = all.filter(|clip| forms.contains(&clip.id()));
    for clip in own.iter().copied().chain(forms) {
        clip.listened_files().for_each(&mut *visit);
        sources_of(plan, clip, Side::Picture, visit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::Physics,
        project::{ClipSpec, MediaPlace, NewTrackPlace, Speed},
    };
    use crate::music_tests::{after, clip_named, falling, falling_named, opened};
    use crate::solids::on_purpose;
    use crate::test_support::DirectEdits;
    use media_engine::time::MediaTime;
    use serde_json::json;
    use std::sync::Arc;

    /// Барабан ждёт ударов, а расчёт сорвался по-настоящему: о пропаже сказано, но не раньше, чем он сорвался. Без барабана и пропадать
    /// нечему.
    #[test]
    fn strikes_that_were_never_counted_are_missed_only_by_those_who_answer_them() {
        let lacks = |project: &Project, until: f64| {
            // Физика у каждого своя: досчитанное у соседа подошло бы и этому, и срываться было бы нечему.
            let gpu = media_engine::test_support::gpu();
            let works = SolidsWorks::new(gpu.clone(), Arc::new(|| {})).unwrap();
            let montage = WholeMontage::assemble(Assembly {
                gpu: &gpu,
                project: project.clone(),
                knowledge: &Knowledge::default(),
                shelves: Shelves::of_system(crate::shelves::FootageLooks::usual()),
                solids: &works,
                purpose: Purpose::Final,
                show: Show::Sound,
                cancel: &AtomicBool::new(false),
                because: Causes::UNKNOWN,
            });
            let montage = montage.unwrap();
            let whole = TimeRange::new(Time::ZERO, montage.plan.duration()).unwrap();
            let bodies = montage.plan.bodies().unwrap();
            // Удары ждут весь расчёт, чем бы он ни кончился.
            bodies.strikes_of(project.clips_everywhere().next().unwrap().id(), whole);
            let heard = MediaRange::new(MediaTime::ZERO, MediaTime::from_secs_f64(until));
            montage.physics_over(heard).has_broken()
        };
        assert!(!lacks(&opened(falling()), 6.0), "расчёт удался");
        // Шестьдесят шагов — одна секунда.
        let broken = opened(falling_named(&on_purpose::named(60)));
        assert!(lacks(&broken, 6.0));
        assert!(!lacks(&broken, 0.5), "до сбоя всё посчитано");
        let players =
            ["Барабан", "Капель"].map(|name| crate::music_tests::wire(clip_named(&broken, name)));
        let quiet = after(
            &broken,
            json!([{"op": "clip.delete", "input": {"clips": players}}]),
        );
        assert!(!lacks(&quiet, 6.0));
    }

    /// Ящик падает, барабан отвечает на удар, а рядом лежат два потерянных ролика. Звуку важен только тот, с которым ящик
    /// может столкнуться.
    #[test]
    fn hits_depend_only_on_those_who_collide() {
        let mut project = opened(falling());
        let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(6.0).unwrap()).unwrap();
        let mut lost = |name: &str| {
            let streams = MediaStreams::only(MediaKind::Video);
            let source = MediaSourceSpec::new(name, streams, range.end());
            let source = project.add_source(source).unwrap();
            let clip = ClipSpec::media(name, source, range, Time::ZERO, Speed::NORMAL);
            let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
            project.insert_media(clip, place).unwrap();
            source
        };
        let (_background, floor) = (lost("Фон"), lost("Пол"));
        let sources = |project: &Project, range| {
            let plan = PlaybackPlan::snapshot(project).unwrap();
            let mut found = Vec::new();
            let mut visit = |source| found.push(source);
            sources_within(&plan, plan.montage(), range, Side::Sound, &mut visit);
            found.dedup();
            found
        };
        assert_eq!(sources(&project, range), [], "никто из них не участвует");
        let clip = clip_named(&project, "Пол");
        let obstacle = Physics::default();
        project.set_clip_physics(clip, Some(obstacle)).unwrap();
        assert_eq!(sources(&project, range), [floor]);
        // Барабан молчит — и удары никому не нужны.
        let quiet = after(
            &project,
            json!([{"op": "clip.delete", "input": {"clips": [
                crate::music_tests::wire(clip_named(&project, "Барабан")),
                crate::music_tests::wire(clip_named(&project, "Капель")),
            ]}}]),
        );
        assert_eq!(sources(&quiet, range), []);
    }
}
