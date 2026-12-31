//! Воспроизведение глазами приложения: переводит команды панелей проигрывателю,
//! а его ответы — в состояние плеера и кадр превью.
//!
//! Правки документа не останавливают проигрывание: новая версия монтажа передаётся
//! проигрывателю только когда меняется то, что видно или слышно.
use super::cutout_work::CutoutWork;
use super::shown_trail::ShownTrail;
use super::window_controller::SeenVersion;
use super::{
    EditorApp, frame_looks::WantedLook, presentation::FramePresentation,
    shortened::ShortenedMontage, sound_keeper::SoundKeeper, voice_recording::Heard,
};
use crate::engine::journal::{self as engine_journal, WhyRebuilt};
use crate::session::{
    screen::{Shows, WindowAwaits},
    window::Walk,
};
use crate::ui::inspector::LivePreview;
use crate::workspace::SmoothSettings;
use crate::{
    black_box::{self, Screen},
    editor::DocumentRevision,
    effect_trial::{EffectNews, EffectStanding, EffectTrials, unfamiliar_effects},
    engine::{
        TimelineBuilder,
        automation::SoundAutomation,
        broken_physics::PhysicsWatch,
        cutout_making::CutoutMaking,
        cutouts::CutoutRecipe,
        effect_permits::EffectPermits,
        plan::PlaybackPlan,
        playback::{DeviceFrame, DeviceStatus, PlaybackDevice},
        shelves::Shelves,
        smooth_frames::SmoothRecipe,
        solids::{
            KeepPlace, KeepReport, KeptShelf, KeptStanding, SolidsWorks, Stock, folder_beside,
        },
        steady_making::{ReadyPaths, SteadyMaking, need_of, needs_of, settled},
        to_media_time, to_project_time,
        veil_making::VeilMaking,
        voice_cleaning::VoiceCleaning,
    },
    model::{
        ear::HeardSounds,
        ids::{ClipId, MediaId, TrackId},
        knowledge::{Knowledge, Told},
        project::Project,
        steadiness::{SteadyOrder, SteadyPictures},
        time::Time,
        window_view::PreviewQuality,
    },
    state::{
        levels::PlaybackLevels,
        player::{
            ClockSnapshot, ClockState, PlayOrder, PlayRate, PlayerState, PreviewFramePresence,
            PreviewStatus, ShuttleDirection, TransportAction,
        },
    },
    ui::notices,
};
use effect_catalog::Effect;
use kernel::reasons;
use media_engine::{
    cleaning::CleaningProgress,
    denoise::{CleanShelf, NoiseLook},
    detail::{DetailLook, DetailShelf},
    error::EngineError,
    playback::{PaceNews, PictureSources, PlaybackPhase, Programme, SideView, SourcesChange},
    render::LayerIssue,
    smooth::SmoothShelf,
    snaps::FrameSnaps,
    time::{Frames, MediaTime},
    timeline::{PixelSize, Timeline},
};
use media_engine::{
    steady::{EdgePart, Steadied, SteadyNeed, SteadyProgress},
    veils::VeilProgress,
};
use protocol::{Refusal, RefusalCode};
use std::{cell::OnceCell, collections::HashSet, path::Path, sync::Arc, time::Instant};
use trace::{Causes, FrameTrace, PlanTrace, RevisionId};

/// Документ, каким он виден в окне, и то, что о нём посчитано.
#[derive(Clone, Copy)]
struct Known<'a> {
    seen: &'a Project,
    /// Документ это или правка, которую ещё держат рукой.
    shows: Shows,
    version: SeenVersion,
    /// Номер версии документа: по нему кадр в окне находит правку, из-за которой нарисован.
    revision: DocumentRevision,
    /// Тот же документ, каким он хранится: на нём примеряют правки.
    stored: &'a Project,
    knowledge: &'a Knowledge,
}

/// Что показать вместо документа и рядом с ним.
#[derive(Default)]
struct Shown<'a> {
    preview: Option<&'a LivePreview>,
    looks: Vec<WantedLook>,
    detail: Detail,
}

/// В каком размере рисовать кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    /// Как выбрано в плеере.
    Chosen(PreviewQuality),
    /// Весь кадр проекта: так его увидит экспорт.
    Whole,
}

impl Default for Detail {
    fn default() -> Self {
        Self::Chosen(PreviewQuality::default())
    }
}

/// Что проигрыватель уже получил.
struct Loaded {
    /// Что показано вместо документа.
    preview: Option<LivePreview>,
    /// Виды кадра, которые он рисует рядом.
    looks: Vec<WantedLook>,
    detail: Detail,
    version: SeenVersion,
    /// Версия документа, которую при этом показывали.
    revision: DocumentRevision,
    offline: HashSet<MediaId>,
    permits: EffectPermits,
    /// Сколько накидок было готово.
    veils: usize,
    /// Сколько раз прибавлялись вырезанные кадры и чем их вырезали.
    cutouts: u64,
    recipe: Arc<CutoutRecipe>,
    /// Какие плавные кадры были готовы и как их рисуют.
    smooth: (SmoothShelf, u64),
    /// То же с файлами без шума.
    clean: (CleanShelf, u64),
    /// И с прибавленными деталями.
    detailed: (DetailShelf, u64),
    /// Какие пути камеры были готовы.
    steady: SteadyPictures,
    /// Услышанное в файлах: под него движутся клипы.
    heard: HeardSounds,
    /// Какая посчитанная физика лежала на диске.
    kept_physics: u64,
    plan: Arc<PlaybackPlan>,
    /// Расчёты, на которых стоит этот монтаж. Собраны по первому вопросу и уходят вместе с монтажом: пока их кто-то держит, поток физики
    /// считает и тот мир, на который уже не смотрят.
    physics: OnceCell<PhysicsWatch>,
    /// Вместо документа звучит он же без вырезанных мест.
    trial: Option<Arc<ShortenedMontage>>,
}

impl Loaded {
    /// На экране сам документ, а не правка под мышью и не проба.
    const fn is_document(&self) -> bool {
        self.preview.is_none() && self.trial.is_none()
    }

    /// Из-за чего этот монтаж устарел: для журнала, одной причиной — самой сильной.
    fn is_outdated_by(
        &self,
        preview: Option<&LivePreview>,
        (version, revision): (SeenVersion, DocumentRevision),
        (looks, detail): (&[WantedLook], Detail),
    ) -> WhyRebuilt {
        if self.preview.as_ref() != preview {
            WhyRebuilt::UnderHand
        } else if self.revision != revision {
            WhyRebuilt::Edited
        } else if self.version != version {
            WhyRebuilt::Answered
        } else if self.looks != looks || self.detail != detail {
            WhyRebuilt::Viewed
        } else {
            WhyRebuilt::Shelved
        }
    }

    /// Место документа, которое звучит на месте `at` проигрывателя.
    fn in_document(&self, at: MediaTime) -> Time {
        let at = to_project_time(at);
        let trial = self.trial.as_ref();
        trial.map_or(at, |trial| trial.document_place(at))
    }
}

/// Монтаж, который сейчас у проигрывателя, вместе с тем, что нужно для поиска речи в нём.
pub(super) struct PlayedMontage<'a> {
    pub(super) plan: &'a Arc<PlaybackPlan>,
    pub(super) automation: &'a Arc<SoundAutomation>,
    /// Материалы, файлов которых нет на месте.
    pub(super) offline: &'a HashSet<MediaId>,
    pub(super) position: Time,
}

pub(super) struct PlaybackBridge {
    /// Пусто только после закрытия приложения.
    device: Option<Box<dyn PlaybackDevice>>,
    loaded: Option<Loaded>,
    /// Последний собранный монтаж и размер, в котором его показывают.
    built: Option<(Arc<Timeline>, PixelSize)>,
    sources: PictureSources,
    /// Облегчён ли кадр на экране.
    is_rough: bool,
    /// Как шли кадры документа, пока их никто не спросил.
    pace: PaceNews,
    /// Что слушают вместо документа. Пробный монтаж всегда звучит: остановить его — значит
    /// вернуться к документу.
    trial: Option<Arc<ShortenedMontage>>,
    builder: TimelineBuilder,
    voices: Box<dyn VoiceCleaning>,
    /// Что проходит перед поверхностями и закрывает лежащее на них.
    veils: Box<dyn VeilMaking>,
    /// Вырезанные предметы.
    cutouts: CutoutWork,
    /// Пути камеры без тряски.
    steady: Box<dyn SteadyMaking>,
    /// Для какой версии документа и какого ответа о них спрашивали последний раз.
    steady_seen: Option<(SeenVersion, u64)>,
    shelves: Shelves,
    /// Физика. `None` — считать не на чем: так бывает в проверках без видеокарты.
    solids: Option<SolidsWorks>,
    /// Растёт, когда на диске появляется или пропадает посчитанная физика.
    kept_physics: u64,
    /// Пробы незнакомых эффектов: до итога эффекта в кадре нет.
    trials: EffectTrials,
    phase: PlaybackPhase,
    rate: f64,
    position: MediaTime,
    /// Когда измерено `position`.
    measured_at: Option<Instant>,
    /// Где остановиться, если проигрывается выделенный отрезок.
    stop_at: Option<MediaTime>,
    /// Момент последнего кадра текущей версии монтажа.
    shown_at: Option<MediaTime>,
    /// Какой кадр посчитан и какой на экране.
    trail: ShownTrail,
    /// Путь камеры какого-то клипа ещё ищут.
    awaits_steady: bool,
    /// Кадр получен, но ещё не показан: команда пришла посреди рисования панелей.
    arrived: Option<DeviceFrame>,
    /// Метка кадра, отданного на показ, пока окно не забрало её с собой.
    to_carry: Option<FrameTrace>,
    /// Снимки нового кадра, пока вывод не принял кадр окна с ним. Внутри пусто — его не снимали.
    to_capture: Option<Option<Arc<FrameSnaps>>>,
    /// О чём пользователю уже сказано: одна поломка — одно сообщение.
    reported: Vec<EngineError>,
    unreported: Vec<EngineError>,
}

impl PlaybackBridge {
    /// Тот же мост, который умеет считать физику.
    #[must_use]
    pub(super) fn with_physics(self, solids: Option<SolidsWorks>) -> Self {
        Self { solids, ..self }
    }

    pub(super) fn new(
        device: Box<dyn PlaybackDevice>,
        voices: Box<dyn VoiceCleaning>,
        veils: Box<dyn VeilMaking>,
        cutouts: Box<dyn CutoutMaking>,
        steady: Box<dyn SteadyMaking>,
        shelves: Shelves,
        trials: EffectTrials,
    ) -> Self {
        Self {
            device: Some(device),
            loaded: None,
            built: None,
            sources: PictureSources::default(),
            is_rough: false,
            pace: PaceNews::default(),
            trial: None,
            builder: TimelineBuilder::default(),
            voices,
            veils,
            cutouts: CutoutWork::new(cutouts),
            steady,
            steady_seen: None,
            shelves,
            solids: None,
            kept_physics: 0,
            trials,
            phase: PlaybackPhase::Paused,
            rate: 1.0,
            position: MediaTime::ZERO,
            measured_at: None,
            stop_at: None,
            shown_at: None,
            trail: ShownTrail::default(),
            awaits_steady: false,
            arrived: None,
            to_carry: None,
            to_capture: None,
            reported: Vec::new(),
            unreported: Vec::new(),
        }
    }

    /// Останавливает потоки проигрывателя и возвращает видеокарте все кадры.
    pub(super) fn shutdown(&mut self) {
        self.device = None;
        // Начатая минута бросается на полпути: закрытие её не ждёт.
        self.voices.want(Vec::new());
        self.veils.want(Vec::new());
        self.cutouts.allow(None);
        self.steady.want(Vec::new());
        self.arrived = None;
        self.to_carry = None;
        self.to_capture = None;
        self.phase = PlaybackPhase::Paused;
    }

    /// Следующая синхронизация откроет документ как новый проект.
    pub(super) fn replace_document(&mut self) {
        self.built = None;
        self.trail.forget();
        self.pace = PaceNews::default();
        self.loaded = None;
        self.trial = None;
        self.steady_seen = None;
        self.reported.clear();
        self.unreported.clear();
        // Показ прежнего проекта кончился вместе с ним: новый стоит в начале, с обычной скоростью и без чужой границы.
        self.rate = 1.0;
        self.stop_at = None;
        self.position = MediaTime::ZERO;
        self.measured_at = None;
        self.phase = PlaybackPhase::Paused;
    }

    /// Кеш очистили: нужное проекту просим заново, с чистого листа.
    pub(super) fn forget_ready_work(&mut self) {
        self.voices.want(Vec::new());
        self.veils.want(Vec::new());
        self.cutouts.allow(None);
        self.steady.want(Vec::new());
        self.shelves.steadied = ReadyPaths::default();
        self.shelves.smooth.look_again();
        self.shelves.clean.look_again();
        self.shelves.detail.look_again();
        self.steady_seen = None;
        self.loaded = None;
    }

    /// Просит пути камеры для этого документа. Отдаёт ответы, если с прошлого раза что-то
    /// могло измениться. Пока новый путь считается, на экране стоит прежний: такой ответ помечен, и подтвердить по нему
    /// правку нельзя.
    fn steady_pictures(
        &mut self,
        project: &Project,
        version: SeenVersion,
    ) -> Option<SteadyPictures> {
        let seen = Some((version, self.steady.edition()));
        if self.steady_seen == seen {
            return None;
        }
        self.steady_seen = seen;
        let needs = needs_of(project);
        self.steady
            .want(needs.iter().map(|(_, need)| need.clone()).collect());
        self.awaits_steady = needs.iter().any(|(_, need)| {
            let progress = self.steady.progress(need);
            matches!(progress, Some(SteadyProgress::Working(_)))
        });
        let shown = needs.into_iter();
        let told = shown.map(|(order, need)| (order, self.told_of(&need)));
        self.shelves.steadied = told.collect::<ReadyPaths>();
        Some(self.shelves.steadied.pictures(project))
    }

    fn told_of(&self, need: &SteadyNeed) -> Told<Arc<Steadied>> {
        match self.steady.progress(need) {
            Some(SteadyProgress::Ready(path)) => settled(Some(path)),
            Some(SteadyProgress::Failed(_)) => settled(None),
            Some(SteadyProgress::Working(_)) | None => {
                let earlier = self.steady.shown(need);
                earlier.map_or(Told::NotReady, Told::Rough)
            }
        }
    }

    /// Как идёт работа над клипом. `None`: о ней не просили или файла нет на месте.
    pub(super) fn steady_progress(
        &self,
        project: &Project,
        order: &SteadyOrder,
    ) -> Option<SteadyProgress> {
        self.steady.progress(&need_of(project, order)?)
    }

    /// Куски краёв, без которых стабилизация приближает картинку сильнее.
    pub(super) fn lacking_edges(&self) -> Vec<EdgePart> {
        self.steady.lacking_edges()
    }

    /// Все куски краёв, которые нужны клипу с такой просьбой.
    pub(super) fn edges_of(&self, project: &Project, order: &SteadyOrder) -> Vec<EdgePart> {
        let fill = need_of(project, order).and_then(|need| need.fill);
        fill.map_or_else(Vec::new, |filmed| EdgePart::covering(&filmed))
    }

    /// Кусок краёв лёг на диск.
    pub(super) fn edges_arrived(&self, part: &EdgePart) {
        self.steady.edges_arrived(part);
    }

    /// Включает пробный монтаж с места документа, где стоит плейхед, или меняет его на ходу.
    pub(super) fn try_out(&mut self, montage: ShortenedMontage) {
        self.trial = Some(Arc::new(montage));
        self.stop_at = None;
    }

    pub(super) fn trial(&self) -> Option<&ShortenedMontage> {
        self.trial.as_deref()
    }

    /// Возвращает документ. Плейхед остаётся там, где дослушали. Отвечает, было ли что возвращать.
    pub(super) fn end_trial(&mut self) -> bool {
        self.trial.take().is_some()
    }

    pub(super) fn is_running(&self) -> bool {
        matches!(
            self.phase,
            PlaybackPhase::Playing | PlaybackPhase::Buffering
        )
    }

    /// Показ пущен, но кадр или звук ещё не готовы.
    pub(super) fn awaits_picture_or_sound(&self) -> bool {
        self.phase == PlaybackPhase::Buffering
    }

    /// Ждём ли кадр для места, где стоит плейхед.
    pub(super) fn awaits_frame(&self) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        let rate = loaded.plan.settings().frame_rate();
        let duration = loaded.plan.duration();
        if self.is_running() || duration <= Time::ZERO {
            return false;
        }
        // В самом конце монтажа показывается последний кадр.
        let last_tick = Time::from_ticks(duration.ticks() - 1);
        let frame_of = |at| rate.frame_index_at(to_project_time(at).min(last_tick));
        self.shown_at.map(frame_of) != Some(frame_of(self.position))
    }

    /// Передаёт проигрывателю новую версию монтажа, если она выглядит или звучит иначе. Отдаёт набор ответов вместе с
    /// телами показанного монтажа, если план пришлось собрать заново.
    fn sync(
        &mut self,
        document: Known<'_>,
        offline: &[MediaId],
        shown: Shown<'_>,
        sound: &mut SoundKeeper,
        player: &mut PlayerState,
    ) -> Option<Knowledge> {
        let Known {
            seen,
            shows,
            version,
            revision,
            stored,
            knowledge,
        } = document;
        let Shown {
            preview,
            looks,
            detail,
        } = shown;
        // Документ изменили: пробовали уже не его.
        if self.trial().is_some_and(|trial| !trial.is_current(version)) {
            self.end_trial();
        }
        let offline: HashSet<MediaId> = offline.iter().copied().collect();
        let smooth = (self.shelves.smooth.clone(), self.shelves.smooth.edition());
        let clean = (self.shelves.clean.clone(), self.shelves.clean.edition());
        let detailed = (self.shelves.detail.clone(), self.shelves.detail.edition());
        let known_trial = self
            .loaded
            .as_ref()
            .and_then(|loaded| loaded.trial.as_ref());
        let is_same_trial = match (known_trial, &self.trial) {
            (Some(known), Some(trial)) => Arc::ptr_eq(known, trial),
            (known, trial) => known.is_none() && trial.is_none(),
        };
        if is_same_trial
            && let Some(loaded) = &self.loaded
            && loaded.version == version
            && loaded.offline == offline
            && loaded.permits == *self.trials.permits()
            && loaded.preview.as_ref() == preview
            && loaded.looks == looks
            && loaded.detail == detail
            // Накидка досчиталась уже после правки: монтаж прежний, а картинка другая.
            && loaded.veils == self.veils.ready_count()
            && loaded.cutouts == self.cutouts.edition()
            && loaded.recipe == self.shelves.recipe
            && loaded.smooth == smooth
            && loaded.clean == clean
            && loaded.detailed == detailed
            && loaded.kept_physics == self.kept_physics
            && loaded.steady == *knowledge.steady_pictures()
            && loaded.heard == *knowledge.heard()
            && !sound.has_news()
            && !self.builder.is_outdated(&self.shelves)
        {
            return None;
        }
        let is_outdated = self.builder.is_outdated(&self.shelves);
        let why = self.loaded.as_ref().map_or(WhyRebuilt::Opened, |loaded| {
            loaded.is_outdated_by(preview, (version, revision), (&looks, detail))
        });
        let device = self.device.as_mut()?;
        let version_shown = RevisionId::new(revision.value());
        let plan_trace = PlanTrace::fresh().caused_by(version_shown);
        let rebuilding = engine_journal::rebuilding(why, plan_trace, version_shown);
        let trial = self.trial.clone();
        let (stored, seen) = trial.as_ref().map_or((stored, seen), |trial| {
            (trial.rehearsal().document(), trial.seen())
        });
        let previewed = preview.map(|preview| preview.applied_to(stored, seen.place(), knowledge));
        let project = previewed.as_ref().unwrap_or(seen);
        let stock = || Stock {
            offline: offline.clone(),
            shelves: self.shelves.clone(),
            permits: self.trials.permits().clone(),
            purpose: crate::engine::plan::Purpose::Editing,
        };
        let revision_id = RevisionId::new(revision.value());
        let because = Causes::UNKNOWN.with(revision_id);
        let solids = self.solids.as_ref();
        let worlds = solids.map(|solids| solids.maker_because(stock(), because));
        let plan = match PlaybackPlan::snapshot_with(project, knowledge, worlds) {
            Ok(plan) => Arc::new(plan),
            Err(error) => {
                self.unreported
                    .push(EngineError::InvalidRequest(error.to_string()));
                player.mark_preview_failed();
                return None;
            }
        };
        // Рамкам и ручкам ждать расчёт нельзя: они берут последнее, что готово.
        let bodies = plan.bodies().map(|bodies| bodies.unhurried());
        let told = knowledge.with_bodies(project, bodies);
        // Окно смотрит из одного места, и другие миры держали бы видеопамять зря.
        let told = told.watching_only(&[project.place()]);
        self.trials.want(unfamiliar_effects(project));
        let previous = self.loaded.replace(Loaded {
            version,
            revision,
            offline: offline.clone(),
            permits: self.trials.permits().clone(),
            veils: self.veils.ready_count(),
            cutouts: self.cutouts.edition(),
            recipe: self.shelves.recipe.clone(),
            smooth: smooth.clone(),
            clean: clean.clone(),
            detailed: detailed.clone(),
            steady: knowledge.steady_pictures().clone(),
            heard: knowledge.heard().clone(),
            kept_physics: self.kept_physics,
            preview: preview.cloned(),
            looks: looks.clone(),
            detail,
            plan: plan.clone(),
            physics: OnceCell::new(),
            trial: self.trial.clone(),
        });
        // Маркеры, выделение и блокировка дорожек на картинку не влияют.
        let same = is_same_trial
            && previous.as_ref().is_some_and(|old| {
                old.offline == offline
                    && old.looks == looks
                    && old.detail == detail
                    && old.permits == *self.trials.permits()
                    && old.kept_physics == self.kept_physics
                    // Готовая накидка меняет картинку того же монтажа.
                    && old.veils == self.veils.ready_count()
                    && old.cutouts == self.cutouts.edition()
                    && old.recipe == self.shelves.recipe
                    && old.smooth == smooth
                    && old.clean == clean
                    && old.detailed == detailed
                    && old.plan.has_same_playback_as(&plan)
            });
        if same && !sound.has_news() && !is_outdated {
            rebuilding.is_the_same();
            return Some(told);
        }
        // Новый файл мог ничего не изменить: тогда и проигрывателю сообщать нечего.
        let retuned = sound.consider(&plan);
        if same && !retuned && !is_outdated {
            rebuilding.is_the_same();
            return Some(told);
        }
        let settings = plan.settings();
        let size = match detail {
            Detail::Chosen(quality) => quality.frame_size(settings.frame_size()),
            Detail::Whole => settings.frame_size(),
        };
        let output = PixelSize {
            width: size.width(),
            height: size.height(),
        };
        let timeline = Arc::new(self.builder.build(
            &plan,
            &offline,
            sound.automation(),
            &self.shelves,
            self.trials.permits(),
        ));
        self.built = Some((timeline.clone(), output));
        self.voices.want(timeline.voices_to_clean(self.position));
        self.veils.want(timeline.veils_to_make());
        // Показ без масок — на минуту: из-за него начатое бросать незачем.
        if preview.is_none_or(LivePreview::keeps_masks) {
            self.cutouts.need(timeline.cutouts_to_make());
        }
        let views = looks.into_iter().filter_map(|wanted| {
            let permits = self.trials.permits();
            let (tag, pace) = (wanted.purpose.tag(), wanted.pace());
            let timeline =
                self.builder
                    .build_look(wanted.look, permits, &offline, &self.shelves)?;
            let timeline = Arc::new(timeline);
            Some(SideView {
                tag,
                timeline,
                pace,
            })
        });
        let programme = Programme {
            timeline,
            views: views.collect(),
        }
        .planned(plan_trace);
        let shows = match (&self.trial, preview) {
            (Some(_), _) => Shows::WithoutGaps,
            (None, Some(_)) => Shows::Attempt,
            (None, None) => shows,
        };
        self.trail.send(plan_trace.plan, revision, shows);
        self.shown_at = None;
        self.reported.clear();
        if let Some(previous) = previous {
            let heard = previous.in_document(self.position);
            if is_same_trial {
                device.update(programme, output);
            } else {
                // Места у монтажей разные: сначала тишина, потом новый монтаж и прежнее место.
                device.pause();
                device.update(programme, output);
                let trial = self.trial.as_ref();
                let place = trial.map_or(heard, |trial| trial.shortened_place(heard));
                device.seek(to_media_time(place));
                if trial.is_some() {
                    self.rate = 1.0;
                    device.play(self.rate);
                }
            }
        } else {
            self.arrived = None;
            device.open(programme, output);
            device.set_muted(!player.monitor_audio);
        }
        rebuilding.is_handed_over();
        self.observe(player);
        Some(told)
    }

    /// Забирает у проигрывателя всё новое. Вызывать можно в любой момент кадра.
    fn observe(&mut self, player: &mut PlayerState) {
        let Some(device) = &mut self.device else {
            return;
        };
        let DeviceStatus {
            position,
            measured_at,
            phase,
            frame,
            levels,
            sound_issues,
            device_error,
            pace,
        } = device.poll();
        // На другой скорости и на пробном монтаже кадры стоят иначе.
        if self.rate == 1.0 && self.loaded.as_ref().is_some_and(Loaded::is_document) {
            self.pace.costs.extend(pace.costs);
            self.pace.missed.extend(pace.missed);
        }
        self.position = position;
        self.measured_at = Some(measured_at);
        self.phase = phase;
        let loaded = self.loaded.as_ref();
        player.observe_clock(ClockSnapshot {
            position: loaded.map_or_else(
                || to_project_time(position),
                |loaded| loaded.in_document(position),
            ),
            state: match phase {
                PlaybackPhase::Paused => ClockState::Paused,
                PlaybackPhase::Buffering => ClockState::Buffering,
                PlaybackPhase::Playing => ClockState::Playing,
                PlaybackPhase::Ended => ClockState::Ended,
            },
            rate: self.rate,
        });
        let loudness = levels.loudness;
        let levels = PlaybackLevels::new(
            levels.output,
            levels.reduction_db,
            levels
                .tracks
                .iter()
                .map(|level| (TrackId::from_value(level.track), level.peaks)),
        );
        player.observe_levels(levels.with_loudness(loudness.short_term, loudness.integrated));
        self.collect_issues(&sound_issues);
        match device_error {
            Some(reason) => self.report(EngineError::AudioDevice(reason)),
            // Карта вернулась: следующий её отказ — новая поломка, о нём тоже надо сказать.
            None => self
                .reported
                .retain(|error| !matches!(error, EngineError::AudioDevice(_))),
        }
        if let Some(frame) = frame {
            self.shown_at = Some(frame.at);
            self.collect_issues(&frame.issues);
            self.is_rough = frame.is_rough;
            self.trail.arrive(&frame);
            self.arrived = Some(frame);
        }
        self.stop_at_range_end(player);
    }

    /// Новый кадр превью, который уйдёт на экран вместе с этим кадром окна.
    pub(super) fn take_frame_to_carry(&mut self) -> Option<FrameTrace> {
        self.to_carry.take()
    }

    /// Что на экране с прошлого вопроса сменилось и сменится ли само: по этому чёрный ящик решает, каких кадров ему ждать. Спрашивают, когда
    /// вывод принял кадр окна: до того снимки остаются здесь, и вместе с ними на экран попадёт тот же кадр или следующий.
    pub(super) fn take_picture_to_capture(&mut self) -> (black_box::Shows, Screen) {
        use black_box::Shows::{New, TheSame};
        let shows = self.to_capture.take().map_or(TheSame, New);
        let screen = if self.is_empty() {
            Screen::Blank
        } else if self.is_running() {
            Screen::Moves
        } else {
            Screen::Stands
        };
        (shows, screen)
    }

    /// Показывать нечего: проекта нет или в нём ни одного клипа.
    fn is_empty(&self) -> bool {
        self.loaded
            .as_ref()
            .is_none_or(|loaded| loaded.plan.duration() <= Time::ZERO)
    }

    /// Какое место монтажа слышно и когда это измерено. `None` — сейчас не звучит ничего.
    pub(super) fn heard(&self) -> Option<Heard> {
        let is_heard = self.phase == PlaybackPhase::Playing && self.rate == 1.0;
        let at = self.measured_at.filter(|_| is_heard)?;
        let position = to_project_time(self.position);
        Some(Heard { position, at })
    }

    /// Монтаж документа и размер кадра в окне. `None` — на экране сейчас что-то другое.
    pub(super) fn document_montage(&self) -> Option<(&Arc<Timeline>, PixelSize)> {
        self.loaded.as_ref().filter(|loaded| loaded.is_document())?;
        self.built.as_ref().map(|(montage, size)| (montage, *size))
    }

    /// Подкладывает монтаж, у которого файлы на самом деле лежат на диске.
    /// Настоящий проигрыватель вместо подставного.
    #[cfg(test)]
    pub(super) fn use_device(&mut self, device: Box<dyn PlaybackDevice>) {
        self.device = Some(device);
        self.loaded = None;
        self.built = None;
        // Новому проигрывателю ещё не сказали, откуда брать картинку.
        self.sources = PictureSources::default();
    }

    #[cfg(test)]
    pub(super) fn replace_montage(&mut self, montage: Timeline) {
        if let Some((built, _)) = &mut self.built {
            *built = Arc::new(montage);
        }
    }

    /// Как шли кадры документа с прошлого вопроса.
    pub(super) fn take_pace(&mut self) -> PaceNews {
        std::mem::take(&mut self.pace)
    }

    /// Ищут ли ещё путь камеры: с ним картинка станет другой.
    pub(super) fn is_steadying(&self, project: &Project) -> bool {
        let needs = needs_of(project).into_iter();
        needs
            .map(|(_, need)| self.steady.progress(&need))
            .any(|progress| matches!(progress, Some(SteadyProgress::Working(_))))
    }

    pub(super) const fn trail(&self) -> &ShownTrail {
        &self.trail
    }

    /// Система показа приняла окно. `true` — кадр в нём новый.
    pub(super) fn reach_screen(&mut self, now: Instant) -> bool {
        self.trail.reach_screen(now)
    }

    /// На экране кадр последнего монтажа и нынешнего мига. На ходу это последний кадр, до которого дошёл показ.
    pub(super) fn is_screen_current(&self) -> bool {
        self.trail.is_latest_on_screen() && !self.awaits_frame()
    }

    /// Чего ждут, прежде чем картинка станет окончательной.
    pub(super) fn awaits(&self) -> Vec<WindowAwaits> {
        [
            (self.awaits_frame(), WindowAwaits::Frame),
            (
                self.phase == PlaybackPhase::Buffering,
                WindowAwaits::Playback,
            ),
            (self.trials.is_checking(), WindowAwaits::EffectTrial),
            (self.awaits_steady, WindowAwaits::SteadyPath),
            (self.awaits_physics(), WindowAwaits::Physics),
            (self.awaits_voice(), WindowAwaits::CleanVoice),
        ]
        .into_iter()
        .filter_map(|(is_so, what)| is_so.then_some(what))
        .collect()
    }

    /// Не хватает ли физики кадру под плейхедом. Сорвавшуюся не ждут: о ней говорит сам кадр. Спрашивают дважды за кадр окна, поэтому прошлое
    /// монтажа здесь не обходят.
    fn awaits_physics(&self) -> bool {
        self.built.as_ref().is_some_and(|(montage, _)| {
            let shown = Frames::around(self.position, montage.frame_rate);
            !montage.is_known_for(&shown)
        })
    }

    /// Кончился ли расчёт физики всего монтажа, чем бы он ни кончился.
    pub(super) fn is_physics_counted(&self) -> bool {
        self.physics().is_none_or(PhysicsWatch::is_counted)
    }

    /// Звучит ли под плейхедом голос, который ещё не вычистили. Спрашивают ту же очередь очистки, что и инспектор.
    fn awaits_voice(&self) -> bool {
        let is_noisy = |clip: &u64| {
            let progress = self.voices.progress(ClipId::from_value(*clip));
            progress.is_some_and(|progress| progress != CleaningProgress::Ready)
        };
        let montage = self.built.as_ref().map(|(montage, _)| montage);
        montage.is_some_and(|own| own.voices_at(self.position).iter().any(is_noisy))
    }

    /// Размер кадра монтажа, по которому рисуют.
    pub(super) fn canvas(&self) -> Option<PixelSize> {
        self.built.as_ref().map(|(montage, _)| montage.canvas)
    }

    pub(super) const fn is_rough(&self) -> bool {
        self.is_rough
    }

    pub(super) const fn position(&self) -> MediaTime {
        self.position
    }

    /// Проигрывание остановится в этом месте.
    pub(super) fn stop_at(&mut self, at: MediaTime) {
        self.stop_at = Some(at);
    }

    fn draw_from(&mut self, sources: PictureSources) {
        if self.sources != sources
            && let Some(device) = &mut self.device
        {
            if device.draw_from(sources.clone()) == SourcesChange::Redraws {
                // Кадр на экране нарисован по прежнему правилу.
                self.shown_at = None;
            }
            self.sources = sources;
        }
    }

    /// Как идёт очистка голоса клипа. `None`: клип о ней не просил.
    pub(super) fn cleaning_progress(&self, clip: ClipId) -> Option<CleaningProgress> {
        self.voices.progress(clip)
    }

    /// Забирает итоги проб и отдаёт отказы. Разрешённые эффекты появятся в кадре при ближайшей
    /// синхронизации.
    pub(super) fn take_effect_news(&mut self) -> Vec<EffectNews> {
        self.trials.poll()
    }

    /// Просит проверить эффекты, которых в монтаже ещё нет: в библиотеку они войдут после пробы.
    pub(super) fn try_effects(&mut self, effects: Vec<Arc<Effect>>) {
        self.trials.want(effects);
    }

    /// `None`: эффекту проба не нужна.
    pub(super) fn effect_standing(&self, effect: &Effect) -> Option<&EffectStanding> {
        self.trials.standing(effect)
    }

    #[cfg(test)]
    pub(super) fn is_checking_effects(&self) -> bool {
        self.trials.is_checking()
    }

    pub(super) fn effect_permits(&self) -> &EffectPermits {
        self.trials.permits()
    }

    pub(super) fn check_effect_again(&mut self, effect: Arc<Effect>) {
        self.trials.try_again(effect);
    }

    /// Рядом с каким файлом проекта искать закреплённую физику.
    pub(super) fn look_for_kept_beside(&mut self, project: Option<&Path>) {
        self.shelves.physics = KeptShelf {
            beside_project: project.map(folder_beside),
            ..self.shelves.physics.clone()
        };
        self.take_kept_physics();
    }

    /// На диске появилась или пропала посчитанная физика: монтаж берут заново.
    pub(super) const fn take_kept_physics(&mut self) {
        self.kept_physics += 1;
    }

    /// Меняется вместе с монтажом и с тем, что лежит на диске.
    pub(super) fn physics_edition(&self) -> (Option<SeenVersion>, u64) {
        let version = self.loaded.as_ref().map(|loaded| loaded.version);
        (version, self.kept_physics)
    }

    /// Что из физики открытого монтажа уже лежит на диске.
    pub(super) fn kept_physics(&self) -> KeptStanding {
        let bodies = self.loaded.as_ref().and_then(|loaded| loaded.plan.bodies());
        let standing = bodies.and_then(|own| SolidsWorks::kept_of(&own, &self.shelves.physics));
        standing.unwrap_or_default()
    }

    /// Начинает писать физику открытого монтажа на диск, в том качестве, в каком её увидит экспорт.
    pub(super) fn keep_physics(
        &self,
        (project, knowledge): (&Project, &Knowledge),
        place: KeepPlace,
    ) -> Result<Arc<KeepReport>, String> {
        let nothing = || "there is nothing to calculate here".to_owned();
        let solids = self.solids.as_ref().ok_or_else(nothing)?;
        let offline = self.loaded.as_ref().map(|loaded| loaded.offline.clone());
        let stock = Stock {
            offline: offline.unwrap_or_default(),
            shelves: self.shelves.clone(),
            permits: self.trials.permits().clone(),
            purpose: crate::engine::plan::Purpose::Final,
        };
        let plan = PlaybackPlan::snapshot_with(project, knowledge, Some(solids.maker(stock)));
        let plan = plan.map_err(|error| error.to_string())?;
        let bodies = plan.bodies().ok_or_else(nothing)?;
        let report = solids.keep(&bodies, &self.shelves.physics, place);
        report.ok_or_else(|| "save the project first".to_owned())
    }

    /// Где лежит посчитанное впрок.
    pub(super) fn shelves(&self) -> &Shelves {
        &self.shelves
    }

    /// Чем вырезать предметы. Другой рецепт — другие маски.
    pub(super) fn set_cutout_recipe(&mut self, recipe: CutoutRecipe) {
        if *self.shelves.recipe != recipe {
            self.shelves.recipe = Arc::new(recipe);
        }
    }

    /// Полка в папке проверки: обычная лежит там, куда писать нельзя.
    #[cfg(test)]
    pub(super) fn keep_smooth_frames_in(&mut self, folder: std::path::PathBuf) {
        let recipe = SmoothRecipe::of(&self.shelves.smooth);
        self.shelves.smooth = SmoothShelf::open(folder, recipe.look, recipe.shutter);
    }

    /// Как чистить шум. Другая чистка — другой материал.
    pub(super) fn set_noise_look(&mut self, look: NoiseLook) {
        if self.shelves.clean.look() != look {
            self.shelves.clean = self.shelves.clean.with_look(look);
        }
    }

    /// Как прибавлять детали.
    pub(super) fn set_detail_look(&mut self, look: DetailLook) {
        if self.shelves.detail.look() != look {
            self.shelves.detail = self.shelves.detail.with_look(look);
        }
    }

    /// То же, что `keep_smooth_frames_in`, для файлов с деталями.
    #[cfg(test)]
    pub(super) fn keep_detailed_footage_in(&mut self, folder: std::path::PathBuf) {
        self.shelves.detail = DetailShelf::open(folder, self.shelves.detail.look());
    }

    /// То же, что `keep_smooth_frames_in`, для файлов без шума.
    #[cfg(test)]
    pub(super) fn keep_clean_footage_in(&mut self, folder: std::path::PathBuf) {
        self.shelves.clean = CleanShelf::open(folder, self.shelves.clean.look());
    }

    /// Как рисовать плавные кадры. Другой взгляд — другие кадры.
    pub(super) fn set_smooth_look(&mut self, settings: SmoothSettings) {
        let recipe = SmoothRecipe {
            look: settings.look(),
            shutter: settings.shutter(),
        };
        if SmoothRecipe::of(&self.shelves.smooth) != recipe {
            self.shelves.smooth = self.shelves.smooth.seen_by(recipe.look, recipe.shutter);
        }
    }

    pub(super) const fn cutouts(&self) -> &CutoutWork {
        &self.cutouts
    }

    pub(super) const fn cutouts_mut(&mut self) -> &mut CutoutWork {
        &mut self.cutouts
    }

    /// Готовы ли накидки клипа. `None`: клип о них не просил.
    pub(super) fn veil_progress(&self, clip: ClipId) -> Option<VeilProgress> {
        self.veils.progress(clip)
    }

    /// `None`: проигрыватель ещё ничего не получил или играет пробный монтаж.
    pub(super) fn montage<'a>(
        &'a self,
        automation: &'a Arc<SoundAutomation>,
    ) -> Option<PlayedMontage<'a>> {
        let loaded = self
            .loaded
            .as_ref()
            .filter(|loaded| loaded.trial.is_none())?;
        Some(PlayedMontage {
            plan: &loaded.plan,
            automation,
            offline: &loaded.offline,
            position: to_project_time(self.position),
        })
    }

    /// Проигрывание кто-то остановил посреди монтажа.
    pub(super) fn is_paused(&self) -> bool {
        self.phase == PlaybackPhase::Paused
    }

    /// Монтаж доиграл до конца сам.
    pub(super) fn has_ended(&self) -> bool {
        self.phase == PlaybackPhase::Ended
    }

    fn stop_at_range_end(&mut self, player: &mut PlayerState) {
        let is_backward = self.rate < 0.0;
        let is_reached = |stop: &MediaTime| match is_backward {
            true => self.position <= *stop,
            false => self.position >= *stop,
        };
        let Some(stop) = self.stop_at.filter(is_reached) else {
            return;
        };
        self.stop_at = None;
        if let Some(device) = &mut self.device {
            // Между опросами часы успевают уйти чуть дальше: возвращаемся ровно на край.
            device.pause();
            device.seek(stop);
            self.observe(player);
        }
    }

    fn collect_issues(&mut self, issues: &[LayerIssue]) {
        for issue in issues {
            self.report(issue.error.clone());
        }
    }

    /// Номера сбоев физики, из-за которых в этом монтаже стоят предметы.
    pub(super) fn physics_breaks(&self) -> impl Iterator<Item = u64> {
        self.physics().into_iter().flat_map(PhysicsWatch::breaks)
    }

    /// Расчёты, на которых стоит этот монтаж. Ради них его обходят один раз.
    fn physics(&self) -> Option<&PhysicsWatch> {
        let (loaded, (timeline, _)) = self.loaded.as_ref().zip(self.built.as_ref())?;
        let watch = || PhysicsWatch::of_whole(timeline);
        Some(loaded.physics.get_or_init(watch))
    }

    fn report(&mut self, error: EngineError) {
        if !self.reported.contains(&error) {
            self.reported.push(error.clone());
            self.unreported.push(error);
        }
    }

    /// Показывает готовый кадр и обновляет подпись превью.
    fn turn(
        &mut self,
        context: &egui::Context,
        frames: &mut FramePresentation,
        player: &mut PlayerState,
    ) {
        self.observe(player);
        let arrived = self.arrived.take();
        if self.is_empty() {
            // Пустой монтаж — это отсутствие картинки, а не чёрный кадр. Кадру, который вывод так и не принял, на экран уже не попасть.
            frames.clear();
            self.trail.clear();
            self.to_capture = None;
        } else if let Some(frame) = arrived {
            self.trail.present();
            self.to_carry = Some(frame.trace);
            self.to_capture = Some(frame.snaps.clone());
            frames.present(context, frame);
        }
        player.observe_preview_status(self.preview_status(frames, player));
    }

    fn preview_status(&self, frames: &FramePresentation, player: &PlayerState) -> PreviewStatus {
        let Some(loaded) = &self.loaded else {
            return PreviewStatus::NoFrame;
        };
        if loaded.plan.duration() <= Time::ZERO {
            return PreviewStatus::NoFrame;
        }
        let at = to_project_time(self.position);
        if loaded.plan.shows_any_of(&loaded.offline, at) {
            return PreviewStatus::Offline;
        }
        let presence = if frames.current().is_some() {
            PreviewFramePresence::Retained
        } else {
            PreviewFramePresence::Missing
        };
        if self.awaits_frame() {
            return player.pending_status(presence);
        }
        if self.phase == PlaybackPhase::Buffering {
            return PreviewStatus::Buffering;
        }
        match frames.current() {
            Some(frame) if !frame.issues().is_empty() => PreviewStatus::Failed,
            _ => PreviewStatus::Ready,
        }
    }

    /// Чего человек хочет клавишей: что играет — остановить, что стоит — пустить. Пробный монтаж всегда звучит.
    fn resolved(&self, action: TransportAction) -> TransportAction {
        match action {
            TransportAction::TogglePlayback if self.is_running() || self.trial.is_some() => {
                TransportAction::Pause
            }
            TransportAction::TogglePlayback => TransportAction::Play(PlayOrder::FROM_HERE),
            other => other,
        }
    }

    /// Как считать место показа между кадрами. `None` — плейхед стоит или ждёт кадра, либо идёт проба: место документа в ней
    /// прыгает через вырезанное.
    pub(super) fn walk(&self) -> Option<Walk> {
        if self.phase != PlaybackPhase::Playing || self.trial.is_some() {
            return None;
        }
        let montage_end = if self.rate < 0.0 {
            Time::ZERO
        } else {
            self.loaded.as_ref()?.plan.duration()
        };
        Some(Walk {
            from: to_project_time(self.position),
            since: self.measured_at?,
            rate: self.rate,
            end: self.stops_at().unwrap_or(montage_end),
        })
    }

    /// Звук вывести некуда: показ идёт молча. Вернётся карта — вернётся и звук.
    pub(super) fn has_no_sound_device(&self) -> bool {
        let mut reported = self.reported.iter();
        reported.any(|error| matches!(error, EngineError::AudioDevice(_)))
    }

    /// Где показ сам остановится раньше конца монтажа.
    pub(super) fn stops_at(&self) -> Option<Time> {
        self.stop_at.map(to_project_time)
    }

    fn transport(&mut self, action: TransportAction, player: &mut PlayerState) {
        player.apply_view_action(action);
        let is_running = self.is_running();
        // Уже играет, и ничего другого не просят: перезапуск был бы слышен заминкой.
        if is_running && action == TransportAction::Play(PlayOrder::FROM_HERE) {
            return;
        }
        let (Some(device), Some(loaded)) = (&mut self.device, &self.loaded) else {
            return;
        };
        // Любая другая команда проигрывания отменяет остановку на краю отрезка.
        if !changes_view_only(action) {
            self.stop_at = None;
        }
        match action {
            TransportAction::FitToView | TransportAction::SetPreviewZoom(_) => return,
            TransportAction::ToggleAudioMonitoring => device.set_muted(!player.monitor_audio),
            TransportAction::TogglePlayback => {
                let resolved = self.resolved(action);
                return self.transport(resolved, player);
            }
            TransportAction::Play(PlayOrder { from, until, rate }) => {
                let usual = if is_running { self.rate } else { 1.0 };
                self.rate = rate.map_or(usual, PlayRate::value);
                let is_at_the_end = self.position >= to_media_time(loaded.plan.duration());
                match from {
                    Some(from) => device.seek(to_media_time(from)),
                    // В конце монтажа играть нечего: начинаем с начала, как все проигрыватели.
                    None if is_at_the_end && self.rate > 0.0 => device.seek(MediaTime::ZERO),
                    None => {}
                }
                device.play(self.rate);
                self.stop_at = until.map(to_media_time);
            }
            TransportAction::Pause if is_running => device.pause(),
            TransportAction::Pause => return,
            TransportAction::Shuttle(direction) => {
                match shuttle_rate(is_running.then_some(self.rate), direction) {
                    Some(rate) => {
                        self.rate = rate;
                        device.play(rate);
                    }
                    None => device.pause(),
                }
            }
            TransportAction::GoToStart => {
                device.pause();
                device.seek(MediaTime::ZERO);
            }
            TransportAction::GoToEnd => {
                device.pause();
                device.seek(to_media_time(loaded.plan.duration()));
            }
            TransportAction::StepFrames(frames) => {
                device.pause();
                let rate = loaded.plan.settings().frame_rate();
                let position = to_project_time(device.poll_position());
                device.seek(to_media_time(step_frames(rate, position, frames)));
            }
            TransportAction::Seek(at)
            | TransportAction::BeginScrub {
                at,
                pause_playback: true,
            } => {
                device.pause();
                device.seek(to_media_time(at));
            }
            TransportAction::BeginScrub { at, .. }
            | TransportAction::UpdateScrub(at)
            | TransportAction::EndScrub(at) => device.seek(to_media_time(at)),
        }
        self.observe(player);
    }
}

/// Относится ли команда к просмотру, а не к проигрыванию.
pub(super) const fn changes_view_only(action: TransportAction) -> bool {
    matches!(
        action,
        TransportAction::FitToView
            | TransportAction::SetPreviewZoom(_)
            | TransportAction::ToggleAudioMonitoring
    )
}

/// Правило клавиш J, K, L: повтор в ту же сторону удваивает скорость,
/// встречное направление начинает с обычной. `None` — остановиться.
fn shuttle_rate(current: Option<f64>, direction: ShuttleDirection) -> Option<f64> {
    let sign = match direction {
        ShuttleDirection::Stop => return None,
        ShuttleDirection::Forward => 1.0,
        ShuttleDirection::Backward => -1.0,
    };
    Some(match current {
        Some(rate) if rate * sign > 0.0 => {
            (rate * 2.0).clamp(-PlayRate::FASTEST, PlayRate::FASTEST)
        }
        _ => sign,
    })
}

/// Начало кадра, отстоящего на `frames` от того, где стоит плейхед.
fn step_frames(rate: crate::model::settings::FrameRate, from: Time, frames: i32) -> Time {
    let index = i64::try_from(rate.frame_index_at(from)).unwrap_or(i64::MAX);
    let ratio = rate.ratio();
    let rate = media_engine::time::FrameRate {
        numerator: u32::try_from(ratio.numerator()).unwrap_or(u32::MAX),
        denominator: u32::try_from(ratio.denominator()).unwrap_or(u32::MAX),
    };
    to_project_time(rate.frame_start(index.saturating_add(i64::from(frames)).max(0)))
}

impl EditorApp {
    pub(super) fn pump_playback(&mut self, context: &egui::Context) {
        self.sync_playback_plan();
        self.playback
            .turn(context, &mut self.frames, &mut self.state.player);
        // Пробный монтаж доиграл до конца: дальше снова документ.
        if self.playback.has_ended() && self.playback.end_trial() {
            self.sync_playback_plan();
        }
        for error in std::mem::take(&mut self.playback.unreported) {
            eprintln!("Playback: {error}");
            self.state.notify(notices::engine_error_text(&error));
        }
        self.tell_broken_physics();
    }

    /// Смотрит, что с показом сейчас: доиграть он мог и без единого кадра окна. Отказ говорит, почему играть нечем.
    pub(super) fn look_at_player(&mut self) -> Result<(), Refusal> {
        self.sync_playback_plan();
        self.playback.observe(&mut self.state.player);
        if self.playback.device.is_none() {
            let refusal = Refusal::new(RefusalCode::Unavailable);
            return Err(refusal.because(reasons::PLAYER_NO_DEVICE));
        }
        if self.playback.loaded.is_none() {
            let refusal = Refusal::new(RefusalCode::NotReady);
            return Err(refusal.because(reasons::PLAYER_NOT_LOADED));
        }
        Ok(())
    }

    pub(super) fn route_playback_transport(&mut self, action: TransportAction) {
        // Доиграть монтаж мог и без единого кадра окна: прежде чем решать, смотрят, что с показом сейчас.
        self.playback.observe(&mut self.state.player);
        let action = self.playback.resolved(action);
        let was_on_trial = !changes_view_only(action) && self.playback.end_trial();
        self.sync_playback_plan();
        // «Стоп» уже исполнен: документ стоит на месте, где дослушали.
        if was_on_trial && action == TransportAction::Pause {
            return;
        }
        self.playback.transport(action, &mut self.state.player);
        self.keep_within_check(action);
    }

    /// Показывает правку под мышью. Документ, история и автосохранение о нём не знают.
    pub(super) fn show_live_preview(
        &mut self,
        preview: Option<LivePreview>,
        context: &egui::Context,
    ) {
        if self.preview != preview {
            self.preview = preview;
            context.request_repaint();
        }
    }

    pub(super) fn sync_playback_plan(&mut self) {
        self.leave_outdated_check();
        let document = self.controller.document();
        let version = self.controller.seen_version();
        if let Some(pictures) = self.playback.steady_pictures(document, version) {
            let known = self.controller.knowledge();
            self.controller.learn(known.with_steady_pictures(pictures));
        }
        self.playback.draw_from(self.picture_sources());
        let detail = if self.checks_originals() {
            Detail::Whole
        } else {
            Detail::Chosen(self.controller.view().preview_quality())
        };
        let looks = self.wanted_looks();
        let for_picking = self
            .picture_for_tracking()
            .or_else(|| self.picture_for_objects());
        let told = self.playback.sync(
            Known {
                seen: self.controller.document(),
                shows: if self.controller.gesture_active() {
                    Shows::Attempt
                } else {
                    Shows::Document
                },
                version: self.controller.seen_version(),
                revision: self.controller.revision(),
                stored: self.controller.stored_document(),
                knowledge: self.controller.knowledge(),
            },
            self.save.unresolved_sources(),
            Shown {
                preview: self.preview.as_ref().or(for_picking.as_ref()),
                looks,
                detail,
            },
            &mut self.sound,
            &mut self.state.player,
        );
        if let Some(told) = told {
            self.controller.learn(told);
        }
    }
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod tests;
