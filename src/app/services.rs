//! Сборка того, что приложению даёт движок: проигрыватель, разбор файлов и показ картинок.
use super::frame_desk::{FrameDesk, Surveying};
use super::originals::OriginalsDesk;
use super::sample_desk::SampleDesk;
use super::scope_desk::ScopeDesk;
use super::{
    effect_tiles::{EffectTiles, GpuTilePainter},
    presentation::PictureLoader,
};
use crate::engine::ahead::{CardNotes, KnownProxies, NotesOfCard};
use crate::engine::detail_pace::DetailPace;
#[cfg(test)]
use crate::engine::file_paces::FilePaces;
use crate::engine::format_trials::FormatTrials;
use crate::workspace::ProxySettings;
use crate::{
    cache_making::{CacheMaker, FramesShelf, ProcessMaker},
    config::AppConfig,
    engine::{
        cache_care::CacheCare,
        cache_folder::cache_home,
        cutout_making::{CutoutMaking, GpuCutoutMaking},
        face_finding::{FaceFinding, GpuFaceFinding},
        frame_costs::FrameCosts,
        made_sounds::MadeSounds,
        models::{ModelLibrary, StoredModels},
        object_finding::{GpuObjectFinding, ObjectFinding},
        object_tracking::{GpuObjectTracking, ObjectTracking},
        playback::{EnginePlayback, PlaybackDevice},
        provider::{EngineMediaProvider, ProviderSettings},
        recorder::{SystemMicrophone, VoiceInput},
        shelves::{FootageLooks, Shelves, steady_shelf},
        solids::SolidsWorks,
        sound_graphs::{SoundChoices, SoundGraphs},
        speech::{GpuSpeech, SpeechListening},
        steady_making::{GpuSteadyMaking, SteadyMaking},
        surface_finding::{GpuSurfaceFinding, SurfaceFinding},
        veil_making::{GpuVeilMaking, VeilMaking},
        voice_cleaning::{GpuVoiceCleaning, VoiceCleaning},
    },
    export::{ExportRunner, HelperProcess},
    gpu_textures::GpuSession,
    media::provider::MediaProvider,
    personal_home::{drafts_home, models_home},
    session::{
        services::ahead::Makers,
        works::{DraftBook, Examine, examine_files},
    },
    ui::left_library::TILE_RATIO,
};
use anyhow::{Context, Result};
use media_engine::{
    stacks::{StackShelf, Surveyor},
    timeline::PixelSize,
};
use std::sync::Arc;

pub(super) struct EngineServices {
    pub(super) playback: Box<dyn PlaybackDevice>,
    pub(super) media: Box<dyn MediaProvider>,
    pub(super) pictures: PictureLoader,
    pub(super) exports: Box<dyn ExportRunner>,
    /// Видеокарта окна и очередь её нейросетей для клиентов ядра и служб. `None` — считать не на чем.
    pub(super) card: Option<(media_engine::Gpu, media_engine::Neural)>,
    pub(super) microphone: Box<dyn VoiceInput>,
    pub(super) voices: Box<dyn VoiceCleaning>,
    pub(super) veils: Box<dyn VeilMaking>,
    pub(super) cutouts: Box<dyn CutoutMaking>,
    pub(super) objects: Box<dyn ObjectFinding>,
    pub(super) steady: Box<dyn SteadyMaking>,
    pub(super) shelves: Shelves,
    pub(super) made_sounds: MadeSounds,
    /// Физика. `None` — считать не на чем.
    pub(super) solids: Option<SolidsWorks>,
    pub(super) cache_care: CacheCare,
    pub(super) format_trials: FormatTrials,
    /// Как быстро видеокарта прибавляет детали.
    pub(super) detail_pace: DetailPace,
    pub(super) frames_ahead: FrameDesk,
    pub(super) originals: OriginalsDesk,
    /// Каким файлам нужны лёгкие копии: это помнят и окно, и службы.
    pub(super) proxies: KnownProxies,
    pub(super) tracker: Box<dyn ObjectTracking>,
    pub(super) surfaces: Box<dyn SurfaceFinding>,
    pub(super) faces: Box<dyn FaceFinding>,
    /// Кто пробует эффекты и пишет плёнки кеша для служб.
    pub(super) makers: Makers,
    pub(super) effect_tiles: EffectTiles,
    pub(super) scopes: ScopeDesk,
    pub(super) samples: SampleDesk,
    pub(super) speech: Box<dyn SpeechListening>,
    /// Каталог моделей. Он один на программу: им же работают службы.
    pub(super) models: Arc<dyn ModelLibrary>,
    /// Как читают файл, который просят у служб.
    pub(super) examine: Examine,
    /// Где помечают черновики файлов, которые пишут службы.
    pub(super) drafts: DraftBook,
    #[cfg(test)]
    pub(super) fake_playback: Option<crate::engine::fake::FakePlayback>,
    #[cfg(test)]
    pub(super) fake_exports: crate::export::fake::FakeRunner,
    #[cfg(test)]
    pub(super) fake_microphone: crate::engine::recorder::fake::FakeMicrophone,
    #[cfg(test)]
    pub(super) fake_voices: crate::engine::voice_cleaning::fake::FakeVoiceCleaning,
    #[cfg(test)]
    pub(super) fake_tracker: crate::engine::object_tracking::fake::FakeObjectTracking,
    #[cfg(test)]
    pub(super) fake_faces: crate::engine::face_finding::fake::FakeFaceFinding,
    #[cfg(test)]
    pub(super) fake_surfaces: crate::engine::surface_finding::fake::FakeSurfaceFinding,
    #[cfg(test)]
    pub(super) fake_veils: crate::engine::veil_making::fake::FakeVeilMaking,
    #[cfg(test)]
    pub(super) fake_cutouts: crate::engine::cutout_making::fake::FakeCutoutMaking,
    #[cfg(test)]
    pub(super) fake_objects: crate::engine::object_finding::fake::FakeObjectFinding,
    #[cfg(test)]
    pub(super) fake_steady: crate::engine::steady_making::fake::FakeSteadyMaking,
    #[cfg(test)]
    pub(super) fake_judge: crate::effect_trial::fake::FakeJudge,
    #[cfg(test)]
    pub(super) fake_speech: crate::engine::speech::fake::FakeSpeech,
    #[cfg(test)]
    pub(super) fake_models: crate::engine::models::fake::FakeModels,
    /// Кто считает впрок в отдельном процессе.
    pub(super) cache_maker: Box<dyn CacheMaker>,
    #[cfg(test)]
    pub(super) fake_cache_maker: crate::cache_making::fake::FakeMaker,
}

impl EngineServices {
    /// Настоящий движок на видеокарте окна. `cache_limit` — сколько байт можно занять всему кешу:
    /// общий предел держит [`CacheCare`], а каждая полка не растёт дальше него сама. `looks` — как человек
    /// просил улучшать кадры, `sound` — как считать графы звука.
    pub(super) fn on_gpu(
        gpu: GpuSession,
        config: &AppConfig,
        cache_limit: u64,
        looks: FootageLooks,
        sound: SoundChoices,
    ) -> Result<Self> {
        let still_duration = config.media.still_time()?;
        let settings = ProviderSettings { still_duration };
        let media = EngineMediaProvider::new(gpu.gpu.clone(), gpu.wake.clone(), settings)
            .context("Не удалось запустить потоки разбора файлов")?;
        let exports = HelperProcess::new(gpu.wake.clone());
        let microphone = SystemMicrophone::new(gpu.wake.clone());
        // Очередь к видеокарте у всех нейросетей одна: только так срочное обгоняет фоновое, а
        // память моделей считается вместе. О каждом её шаге окну знать незачем: будит его
        // готовый кусок работы.
        let neural = media_engine::Neural::start(gpu.gpu.clone(), || {})
            .context("Не удалось запустить поток нейросетей")?;
        let wake = gpu.wake.clone();
        let voices = GpuVoiceCleaning::new(neural.clone(), cache_limit, move || wake())
            .context("Не удалось запустить очистку голоса")?;
        let wake = gpu.wake.clone();
        let speech = GpuSpeech::new(neural.clone(), move || wake())
            .context("Не удалось запустить распознавание речи")?;
        let models = StoredModels::new(models_home()).context("Не прочитан каталог моделей")?;
        let wake = gpu.wake.clone();
        let veils = GpuVeilMaking::new(gpu.gpu.clone(), cache_limit, move || wake())
            .context("Не удалось запустить счёт накидок")?;
        let wake = gpu.wake.clone();
        let shelf = steady_shelf(cache_limit);
        let steady = GpuSteadyMaking::new(gpu.gpu.clone(), shelf, move || wake())
            .context("Не удалось запустить стабилизацию")?;
        let wake = gpu.wake.clone();
        let cutouts = GpuCutoutMaking::new(gpu.gpu.clone(), neural.clone(), move || wake())
            .context("Не удалось запустить вырезание предметов")?;
        let wake = gpu.wake.clone();
        let objects = GpuObjectFinding::new(gpu.gpu.clone(), neural.clone(), move || wake())
            .context("Не удалось запустить поиск предметов под мышью")?;
        let wake = gpu.wake.clone();
        let faces = GpuFaceFinding::new(gpu.gpu.clone(), neural.clone(), {
            let wake = gpu.wake.clone();
            move || wake()
        })
        .context("Не удалось запустить поиск лиц")?;
        let surfaces = GpuSurfaceFinding::new(gpu.gpu.clone(), neural.clone(), move || wake())
            .context("Не удалось запустить поиск поверхностей")?;
        let tracker = GpuObjectTracking::new(gpu.gpu.clone(), neural.clone())
            .context("Не удалось запустить слежение за предметами")?;
        let tile = PixelSize {
            width: config.layout.effect_tile_width,
            height: (config.layout.effect_tile_width as f32 * TILE_RATIO) as u32,
        };
        let painter = Box::new(GpuTilePainter::new(gpu.gpu.clone(), tile));
        let effect_tiles = EffectTiles::start(painter, gpu.wake.clone())
            .context("Не удалось запустить рисование плиток")?;
        let wake = gpu.wake.clone();
        let cache_care = CacheCare::start(cache_home().clone(), move || wake())
            .context("Не удалось запустить уход за кешем")?;
        let format_trials = FormatTrials::of_card(&gpu.gpu.card());
        let detail_pace = DetailPace::of_card(&gpu.gpu.card());
        let surveyor =
            Surveyor::start(gpu.wake.clone()).context("Не удалось запустить разбор монтажа")?;
        let shelf = |shelf: FramesShelf| StackShelf::open(shelf.folder());
        let costs = FrameCosts::of_card(&gpu.gpu.card());
        let surveying = Surveying::Thread(surveyor);
        let frames_ahead = FrameDesk::new(surveying, shelf(FramesShelf::Playback), costs);
        let originals = OriginalsDesk::new(shelf(FramesShelf::Originals));
        let trials = format_trials.clone();
        let notes: NotesOfCard = Arc::new(move || Some(CardNotes::beside(trials.clone())));
        let proxies = KnownProxies::of_system(ProxySettings::default().scale(), notes);
        let cache_maker = Box::new(ProcessMaker::new(gpu.wake.clone()));
        let scopes = ScopeDesk::on_gpu(&gpu);
        let samples = SampleDesk::on_gpu(&gpu);
        let solids = SolidsWorks::new(gpu.gpu.clone(), gpu.wake.clone())
            .context("Не удалось запустить физику")?;
        let sounds = SoundGraphs::of_window(gpu.gpu.clone(), gpu.wake.clone(), sound);
        let made_sounds = MadeSounds::new(gpu.wake.clone());
        let card = (gpu.gpu.clone(), neural);
        let playback = EnginePlayback::new(gpu.gpu, gpu.wake)
            .context("Не удалось запустить потоки воспроизведения")?;
        Ok(Self {
            playback: Box::new(playback),
            media: Box::new(media),
            pictures: PictureLoader::new(gpu.textures),
            exports: Box::new(exports),
            card: Some(card),
            microphone: Box::new(microphone),
            voices: Box::new(voices),
            veils: Box::new(veils),
            cutouts: Box::new(cutouts),
            objects: Box::new(objects),
            steady: Box::new(steady),
            shelves: Shelves {
                sounds,
                ..Shelves::of_system(looks)
            },
            made_sounds,
            solids: Some(solids),
            cache_maker,
            cache_care,
            format_trials,
            detail_pace,
            frames_ahead,
            originals,
            proxies,
            tracker: Box::new(tracker),
            surfaces: Box::new(surfaces),
            faces: Box::new(faces),
            makers: Makers::of_helpers(),
            effect_tiles,
            scopes,
            samples,
            speech: Box::new(speech),
            models: Arc::new(models),
            examine: examine_files(still_duration),
            drafts: DraftBook::at(drafts_home()),
            #[cfg(test)]
            fake_playback: None,
            #[cfg(test)]
            fake_exports: Default::default(),
            #[cfg(test)]
            fake_microphone: Default::default(),
            #[cfg(test)]
            fake_voices: Default::default(),
            #[cfg(test)]
            fake_tracker: Default::default(),
            #[cfg(test)]
            fake_faces: Default::default(),
            #[cfg(test)]
            fake_surfaces: Default::default(),
            #[cfg(test)]
            fake_veils: Default::default(),
            #[cfg(test)]
            fake_cutouts: Default::default(),
            #[cfg(test)]
            fake_objects: Default::default(),
            #[cfg(test)]
            fake_steady: Default::default(),
            #[cfg(test)]
            fake_judge: Default::default(),
            #[cfg(test)]
            fake_speech: Default::default(),
            #[cfg(test)]
            fake_models: Default::default(),
            #[cfg(test)]
            fake_cache_maker: Default::default(),
        })
    }

    /// Управляемые исполнители: интерфейс проверяется без видеокарты и без ожиданий.
    #[cfg(test)]
    pub(super) fn for_tests() -> Self {
        let playback = crate::engine::fake::FakePlayback::default();
        let exports = crate::export::fake::FakeRunner::default();
        let microphone = crate::engine::recorder::fake::FakeMicrophone::default();
        let voices = crate::engine::voice_cleaning::fake::FakeVoiceCleaning::default();
        let tracker = crate::engine::object_tracking::fake::FakeObjectTracking::default();
        let faces = crate::engine::face_finding::fake::FakeFaceFinding::default();
        let surfaces = crate::engine::surface_finding::fake::FakeSurfaceFinding::default();
        let veils = crate::engine::veil_making::fake::FakeVeilMaking::default();
        let cutouts = crate::engine::cutout_making::fake::FakeCutoutMaking::default();
        let objects = crate::engine::object_finding::fake::FakeObjectFinding::default();
        let steady = crate::engine::steady_making::fake::FakeSteadyMaking::default();
        let speech = crate::engine::speech::fake::FakeSpeech::default();
        // Пока тест не решил иначе, любой эффект исправен.
        let judge = crate::effect_trial::fake::FakeJudge::passing();
        let painter = Box::new(super::effect_tiles::fake::NoPainter);
        let effect_tiles = EffectTiles::start(painter, std::sync::Arc::new(|| {}))
            .expect("поток плиток обязан запуститься");
        let models = crate::engine::models::fake::FakeModels::default();
        let cache_maker = crate::cache_making::fake::FakeMaker::default();
        let fake_maker = cache_maker.clone();
        let nowhere = std::path::PathBuf::from("/nonexistent");
        let format_trials = FormatTrials::within(nowhere.clone(), "test card");
        let proxies = {
            let scale = ProxySettings::default().scale();
            let shelf = media_engine::proxies::ProxyShelf::open(nowhere.clone(), scale);
            let trials = format_trials.clone();
            let notes = move || {
                Some(CardNotes {
                    trials: trials.clone(),
                    paces: FilePaces::within(nowhere.clone(), "test card"),
                })
            };
            KnownProxies::new(shelf, Arc::new(notes))
        };
        Self {
            playback: Box::new(playback.clone()),
            media: Box::new(crate::media::MockMediaProvider::new(
                crate::media::MockScenario::default(),
            )),
            pictures: PictureLoader::default(),
            exports: Box::new(exports.clone()),
            card: None,
            microphone: Box::new(microphone.clone()),
            voices: Box::new(voices.clone()),
            veils: Box::new(veils.clone()),
            cutouts: Box::new(cutouts.clone()),
            objects: Box::new(objects.clone()),
            steady: Box::new(steady.clone()),
            shelves: Shelves::within("/nonexistent"),
            made_sounds: MadeSounds::new(std::sync::Arc::new(|| {})),
            solids: None,
            cache_maker: Box::new(cache_maker.clone()),
            fake_cache_maker: cache_maker,
            format_trials,
            detail_pace: DetailPace::within("/nonexistent".into(), "test card"),
            frames_ahead: FrameDesk::new(
                Surveying::Absent,
                StackShelf::open("/nonexistent".into()),
                FrameCosts::within("/nonexistent".into(), "test card"),
            ),
            originals: OriginalsDesk::new(StackShelf::open("/nonexistent".into())),
            proxies,
            cache_care: CacheCare::start("/nonexistent".into(), || {}).unwrap(),
            tracker: Box::new(tracker.clone()),
            surfaces: Box::new(surfaces.clone()),
            faces: Box::new(faces.clone()),
            makers: Makers {
                judging: crate::session::works::fake::judging(&judge),
                making: crate::session::works::fake::making(&fake_maker),
            },
            effect_tiles,
            scopes: ScopeDesk::absent(),
            samples: SampleDesk::default(),
            speech: Box::new(speech.clone()),
            models: Arc::new(models.clone()),
            examine: crate::session::works::fake::examine_by_name(),
            drafts: DraftBook::at("/nonexistent/drafts".into()),
            fake_playback: Some(playback),
            fake_exports: exports,
            fake_microphone: microphone,
            fake_voices: voices,
            fake_tracker: tracker,
            fake_faces: faces,
            fake_surfaces: surfaces,
            fake_veils: veils,
            fake_cutouts: cutouts,
            fake_objects: objects,
            fake_steady: steady,
            fake_judge: judge,
            fake_speech: speech,
            fake_models: models,
        }
    }
}
