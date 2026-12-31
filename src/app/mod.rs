//! Владелец интерфейса: собирает панели и хранит состояние.

mod instrument_desk;
mod instrument_sounds;
#[cfg(test)]
mod instrument_sounds_tests;
/// Очередь нажатий: стирающая клавиша читается после того, как выбранное к ней показано.
mod keys_in_turn;
#[cfg(test)]
mod music_handle_tests;
#[cfg(test)]
mod note_tests;
#[cfg(test)]
mod open_field_tests;
mod playback_bridge;
mod row_desk;
mod sequences;
mod services;
mod shortened;
mod sound_keeper;
mod transcript;
/// Поток, который сравнивает ветки и примеряет приём работы.
mod variant_comparer;
/// Хозяин веток в окне.
mod variant_desk;
/// Сравнение ядра готовыми строками панели.
mod variant_reading;

use crate::library::CreativeEntry;
use egui::{Key, Modifiers, ViewportCommand};

use crate::black_box::BlackBox;
use crate::config::{AppConfig, AppTheme};
use crate::editor::CompoundEdit;
use crate::engine::{cache_care::CacheCare, cache_folder::choose_cache_home};
use crate::model::project::SequenceId;
use crate::personal_home::usual_cache;
use crate::state::effect_note::EffectSubject;
use crate::theme::ThemeMode;
// Импортируем владельца документа, действия интерфейса и итоги истории правок:
// интерфейс меняет проект только ими.
use crate::editor::{
    CommandOutcome, DocumentChange, DocumentRevision, EditorAction, GestureOutcome,
};
// Импортируем контракт медиасервисов: службу очереди, события, часы и управляемый мок.
use crate::media::{MediaClock, MediaEvent, MediaIntent, MediaPath, MediaService};
// Импортируем возможности медиасервиса: по ним интерфейс показывает доступность разбора.
use crate::media::capability::{Capability, MediaFeature};
// Импортируем библиотеку: очередь импорта, её строку и адрес карточки.
use crate::library::{CardKey, ImportId, ImportQueue};
// Импортируем команду монтажа: импорт и удаление источника идут через владельца документа.
use crate::editor::EditorCommand;
// Импортируем owner export snapshots и intents его модального UI.
use crate::export::{ExportDesk, ExportJobId, ExportNews, ExportRequest, ExportValidationError};
// Импортируем описание источника, адрес его содержимого и политику удаления: импорт и библиотека.
use crate::model::media::{MediaRemovalPolicy, PictureKey};
use crate::model::project::TableEdit;
// Идентификатор source нужен re-link маршруту: действие адресует источник, не карточку.
// Импортируем намерения панели библиотеки: их исполняет приложение.
use crate::ui::left_library::LibraryAction;
use crate::ui::source_color::ColorChoice;
// Импортируем наборы данных и модель проекта: документ замещается целиком.
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::project::{ClipClipboard, Project};
use crate::state::{
    UiState,
    client_view::Seat,
    last_choice::{ChoiceTurn, LastChoice},
    variants::Naming,
};
#[cfg(test)]
use crate::{editor::DocumentOrigin, model::window_view::WindowView};
// Импортируем надписи: панели получают тексты отсюда, а не сочиняют их сами.
use crate::ui::{export as export_ui, notices, timeline, top_bar};
// Импортируем доступность контролов: кнопки истории гаснут, когда отменять нечего.
use crate::widgets::control::Availability;
// Импортируем владельца настроек рабочего пространства: компоновка окна принадлежит ему.
use crate::shelves::{ShelfPlaces, ShelvesHome, ShelvesPort};
use crate::workspace::{
    SettingsHome, SettingsKeeper, SettingsPort, Workspace, WorkspaceStore, as_asked, chosen_in,
    complaint_detail, complaint_text,
};

// Подмодуль адаптера представления: он владеет текстурами кадров, а не контракт.
mod presentation;
// Подмодуль результатов thumbnail и waveform для карточек библиотеки.
pub(crate) mod library_media;
// Импортируем адаптер представления кадров.
use presentation::FramePresentation;
// Импортируем кэш library media presentation.
use library_media::LibraryMediaPresentation;
// Подмодуль выбора файла проекта: системный диалог и подставной выбор в тестах.
mod balance_actions;
mod black_box_desk;
mod copy_desk;
mod drawing_desk;
mod effect_actions;
mod effect_checks;
mod effect_preview;
mod effect_tiles;
pub(crate) use black_box_desk::{black_box_settings, start_black_box};
#[cfg(test)]
mod black_box_tests;
mod file_dialogs;
mod file_requests;
#[cfg(test)]
mod neighbour_export_tests;
#[cfg(test)]
mod neighbour_tests;
mod originals;
mod own_effects;
#[cfg(test)]
mod particle_meeting_tests;
mod particle_picture;
mod particle_silhouettes;
mod physics_desk;
mod physics_trouble;
mod picker;
mod proxy_desk;
mod record_desk;
mod relink;
mod smooth_desk;
mod table_desk;
mod template_desk;
// Подмодуль потока работы с файлом: путь, запись, чтение и вопросы пользователю.
mod save_flow;
// Подмодуль компоновки окна: панели собираются по плану настроек рабочего пространства.
mod close;
mod ending;
mod inspector_panel;
mod kept_work;
mod layout;
#[cfg(test)]
mod platform_input_tests;
mod range_actions;
mod root;
#[cfg(test)]
mod root_tests;
mod sample_desk;
mod scope_desk;
mod scope_mask;
mod screen_desk;
mod shown_trail;
// Оправа панелей: зазоры, отступы окна и скруглённые углы; размеры панелей считает workspace.
mod panel_chrome;
// Подмодуль потока импорта: от выбранного файла до источника документа.
mod caption_actions;
mod import_flow;
mod speech_actions;
mod speech_gaps;
/// С чего начинает редактор.
mod start;
// Маршрут creative provider actions к controller без разрастания центрального app-модуля.
mod chart_desk;
mod choice_trace;
mod creative_actions;
mod delete_desk;
#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod last_choice_tests;
// Подмодуль app-owned preview pipeline: snapshot документа, transport и gate свежих кадров.
mod aim_desk;
mod aim_effect;
mod color_hand;
mod color_probe;
mod cutout_work;
mod door_desk;
#[cfg(test)]
mod door_tests;
mod draw_keys;
/// Маска: клавиши и открытие из инспектора.
mod mask_actions;
#[cfg(test)]
mod matter_tests;
mod needed_models;
mod object_desk;
mod object_fix_desk;
mod pin_actions;
mod preview;
#[cfg(test)]
mod ripple_tests;
mod settings_desk;
mod settings_hand;
mod shelf_desk;
mod steadiness;
mod surface_desk;
mod title_actions;
mod tracking_desk;
mod tracking_network;
mod tracking_repair;
mod veils;
mod voice_actions;
mod voice_cleaning;
mod voice_recording;
// Общий маршрут кнопок, shortcut-ов и context menu к существующим владельцам состояния.
pub(crate) mod cache_desk;
mod edit_operations;
mod editor_actions;
mod families;
mod filmstrip;
mod history_steps;
/// Окно как клиент документа: своё место и готовое чтение.
mod window_controller;
/// Окно для чужих программ.
mod window_desk;
mod works_desk;

// Импортируем системный выбор файла: им пользуется приложение по умолчанию.
use file_dialogs::FilePurpose;
#[cfg(test)]
use picker::FilePicker;
use picker::SystemFilePicker;
// Импортируем поток работы с файлом и его события.
use crate::project_file::FileTrouble;
use crate::saving::{SaveEvent, UnsavedChoice};
use save_flow::{Replacement, SaveFlow};
// Импортируем кодирование файла проекта: запись идёт через исполнителя.
use crate::project_file::AtomicProjectWriter;
#[cfg(test)]
use crate::project_file::{OwnFile, ProjectWriter};
// Импортируем меню файла и подтверждение потери правок.
use crate::ui::{confirm, file_menu::FileMenuChoice};
// Импортируем ответ пользователя в подтверждении.
use confirm::UnsavedAnswer;
// Импортируем pipeline, который владеет последним RequestId preview.
use crate::gpu_textures::GpuSession;
use crate::ui::project_settings::{self, ProjectSettingsWindow};
use editor_actions::EditorActionRequest;
pub(crate) use ending::Farewell;
use export_ui::{ExportUiAction, ExportUiState};
use services::EngineServices;
pub(crate) use start::StartRequest;
use window_controller::WindowController;

use crate::engine::ports::{LentCard, exports::Finished};
use crate::session::{
    EnginePorts, Keeper, ProgramPorts,
    door::{DoorDesk, OwnerIs},
    project::{Errands, KeptCopy, Next, ProjectActions, ProjectFile, ProjectHome, SafePlaces},
    screen::ScreenPort,
    window::WindowPort,
    works::{ModelShelf, Tools, attention::Attention},
};
use kernel::{Opened, Parting, Refused, reasons};
use lettering::Fonts;
use media_engine::export::IfTaken;
use protocol::Refusal;
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
};

pub struct EditorApp {
    close: close::CloseState,
    /// Последняя запись, если закроет окно система.
    last_work: ending::LastWork,
    /// Что осталось с прошлых запусков: о копиях и о пропавшем человеку ещё не сказали.
    left_over: kept_work::LeftOver,
    /// Система просит закончить, а работу не положить никуда: что с ней делать, решает человек.
    homeless: Option<crate::ending::NotSafe>,
    /// Версия всей работы, при которой об этом спросили впервые.
    homeless_asked_at: Option<u64>,
    /// Проигрыватель проверок: тест двигает его часы временем кадра.
    #[cfg(test)]
    fake_playback: Option<crate::engine::fake::FakePlayback>,
    /// Владелец проигрывателя; панели видят только его отражение в состоянии.
    playback: playback_bridge::PlaybackBridge,
    /// Что услышано в файлах и какие кривые громкости из этого вышли.
    sound: sound_keeper::SoundKeeper,
    /// Послушанные инструменты.
    made_sounds: crate::engine::made_sounds::MadeSounds,
    /// Баланс, который заказали из окна.
    balance: Option<balance_actions::AwaitedBalance>,
    /// Речь монтажа текстом и модели для неё.
    transcript: transcript::TranscriptDesk,
    gaps: speech_gaps::GapDesk,
    /// Поиски предметов, за которыми поедут титры и маски.
    tracking: tracking_desk::TrackingDesk,
    tracking_network: tracking_network::TrackingNetwork,
    objects: object_desk::ObjectDesk,
    surfaces: surface_desk::SurfaceDesk,
    /// Броски на картинку.
    aim: aim_desk::AimDesk,
    microphone: Box<dyn crate::engine::recorder::VoiceInput>,
    /// Идущая запись голоса.
    voice: Option<voice_recording::VoiceRecording>,
    /// Движение, которое сейчас ведут рукой.
    hand: record_desk::Hand,
    #[cfg(test)]
    fake_microphone: crate::engine::recorder::fake::FakeMicrophone,
    #[cfg(test)]
    fake_voices: crate::engine::voice_cleaning::fake::FakeVoiceCleaning,
    #[cfg(test)]
    fake_tracker: crate::engine::object_tracking::fake::FakeObjectTracking,
    #[cfg(test)]
    fake_faces: crate::engine::face_finding::fake::FakeFaceFinding,
    #[cfg(test)]
    fake_surfaces: crate::engine::surface_finding::fake::FakeSurfaceFinding,
    #[cfg(test)]
    fake_veils: crate::engine::veil_making::fake::FakeVeilMaking,
    #[cfg(test)]
    fake_cutouts: crate::engine::cutout_making::fake::FakeCutoutMaking,
    #[cfg(test)]
    fake_objects: crate::engine::object_finding::fake::FakeObjectFinding,
    #[cfg(test)]
    fake_steady: crate::engine::steady_making::fake::FakeSteadyMaking,
    #[cfg(test)]
    fake_judge: crate::effect_trial::fake::FakeJudge,
    #[cfg(test)]
    fake_speech: crate::engine::speech::fake::FakeSpeech,
    #[cfg(test)]
    fake_models: crate::engine::models::fake::FakeModels,
    /// Правка под мышью: просмотр показывает его, документ о нём не знает.
    preview: Option<crate::ui::inspector::LivePreview>,
    /// Личные полки: снимок, просьбы к их хозяину и ответы.
    shelves: shelf_desk::ShelfDesk,
    /// Папка эффектов, какой её в последний раз взяла библиотека.
    effects_seen: Arc<crate::effect_library::Snapshot>,
    effect_tiles: effect_tiles::EffectTiles,
    drawings: drawing_desk::DrawingDesk,
    tables: table_desk::TableDesk,
    /// Физика, посчитанная впрок и закреплённая за проектом.
    physics: physics_desk::PhysicsDesk,
    /// О каких сбоях физики человеку уже сказано.
    told_breaks: BTreeSet<u64>,
    /// Рабочие ветки проекта.
    variants: variant_desk::VariantDesk,
    /// Открыт ли в инспекторе список, где видны плитки эффектов.
    inspector_shows_tiles: bool,
    pictures: presentation::PictureLoader,
    /// Плитка эффекта или таблицы, на которой стоит мышь.
    hovered_tile: Option<crate::library::CreativeEntry>,
    lut_reading: Option<effect_preview::LutReading>,
    /// Показывает папку в проводнике. Подменяется в тестах: окон они не открывают.
    folder_opener: crate::desktop::OpensFolder,
    /// Папка программы: в ней лежат записи несохранённых проектов.
    data_folder: Option<std::path::PathBuf>,
    config: AppConfig,
    state: UiState,
    // Единственный владелец документа монтажа: панели получают его только на чтение.
    controller: WindowController,
    /// Сроки ядра и новости других клиентов. В проверках его нет: там время и кадры ведёт сама проверка.
    keeper: Option<Keeper>,
    /// Дверь для чужих программ и их просьбы, которые может исполнить только окно.
    door: DoorDesk,
    errands: Arc<Errands>,
    /// Что окно рассказывает о себе чужим программам.
    window_teller: window_desk::WindowTeller,
    /// Что на экране и что слышно, для чужих программ.
    screen_teller: screen_desk::ScreenTeller,
    // Очередь импорта: выбранные файлы, которые ещё не стали источниками документа.
    imports: ImportQueue,
    /// Картинка с диска, которую ждут частицы.
    awaited_picture: Option<particle_picture::AwaitedPicture>,
    // Медиасервисы: очередь запросов, их актуальность и ограничение очереди.
    media: MediaService,
    // Экспорт: снимки монтажа, ход задач и порядок запуска.
    exports: ExportDesk,
    /// Кадры, звук, экспорт и диагностика для клиентов ядра.
    engine_ports: EnginePorts,
    /// Причина последнего отказа правке: по ней проверки сравнивают окно с программой.
    #[cfg(test)]
    last_refusal: Option<String>,
    /// Видеокарта и полки, которыми окно делится с этими портами.
    lent_card: Arc<LentCard>,
    /// Прочитанная история ветки, пока раскрыт список чужих правок.
    known_past: Option<door_desk::KnownPast>,
    card: Option<(media_engine::Gpu, media_engine::Neural)>,
    /// Края кадров, которые достраивает отдельный процесс.
    cache_desk: cache_desk::CacheDesk,
    /// Готовые кадры монтажа.
    frames_ahead: frame_desk::FrameDesk,
    /// Проверка отрезка по исходникам.
    originals: originals::OriginalsDesk,
    /// Лёгкие копии тяжёлых файлов.
    proxies: proxy_desk::ProxyDesk,
    clean: copy_desk::CleanDesk,
    detail: copy_desk::DetailDesk,
    detail_wait: cache_desk::detail_wait::DetailWait,
    smooth: smooth_desk::SmoothDesk,
    /// Когда открыли проект: нужное ему уборка кеша не трогает.
    project_opened: std::time::SystemTime,
    #[cfg(test)]
    fake_cache_maker: crate::cache_making::fake::FakeMaker,
    #[cfg(test)]
    fake_exports: crate::export::fake::FakeRunner,
    // Draft modal относится к окну, а не к документу и не к export job.
    export_ui: ExportUiState,
    project_settings: ProjectSettingsWindow,
    // Адаптер представления: кадры сервиса становятся текстурами egui.
    frames: FramePresentation,
    /// Цветовые приборы.
    scopes: scope_desk::ScopeDesk,
    samples: sample_desk::SampleDesk,
    // Результаты thumbnail и waveform живут отдельно от единственной текстуры preview.
    library_media: LibraryMediaPresentation,
    /// Полоски кадров на клипах таймлайна.
    filmstrips: filmstrip::Filmstrips,
    // Адреса содержимого карточек, которые панель нарисовала в предыдущем кадре.
    //
    // Именно по ним подаются запросы: работа следует за видимой частью библиотеки,
    // а не за числом источников в документе.
    visible_library_media: Vec<PictureKey>,
    // Буфер запросов, ушедших из видимой части: переиспользуется между кадрами.
    offscreen_library_requests: Vec<crate::media::RequestId>,
    // Буфер событий кадра: переиспользуется, чтобы не выделять память на каждый кадр.
    media_events: Vec<MediaEvent>,
    // Буфер порции импорта: пары «строка, путь» перед отправкой на разбор.
    probe_batch: Vec<(ImportId, MediaPath)>,
    /// Замены потерянных файлов, которые ещё разбираются.
    relinks: Vec<relink::AwaitedRelink>,
    // Последние известные часы кадра: по ним медиасервис планирует сроки ответов.
    media_clock: MediaClock,
    // Поток работы с файлом проекта: путь, фоновая запись, autosave и вопросы пользователю.
    save: SaveFlow,
    // Буфер событий файла кадра: переиспользуется, чтобы не выделять память на каждый кадр.
    save_events: Vec<SaveEvent>,
    // Копия клипов между Copy/Paste: это model fragment, а не системные media bytes.
    clipboard: Option<ClipClipboard>,
    /// По чему видно, что выбрано по-прежнему то же самое.
    choice_trace: Option<choice_trace::ChoiceTrace>,
    /// Ход выбора, с которым начали жест.
    turn_before_gesture: ChoiceTurn,
    /// Идёт правка-ответ на просьбу этого хода, а человек с тех пор выбрал другое.
    late_answer_to: Option<ChoiceTurn>,
    /// В памяти виджетов ещё лежит недописанное в прежнем проекте.
    has_foreign_drafts: bool,
    // Настройки и память окна: размеры и видимость панелей, масштаб интерфейса.
    workspace: Workspace,
    /// Пишет настройки на диск и замечает чужие правки. В проверках его нет, пока проверка не заведёт сама.
    settings_keeper: Option<SettingsKeeper>,
    /// Подпись настроек, которую держит начатое движение руки.
    settings_hand: settings_hand::SettingsHand,
    /// Какая палитра уже отдана egui.
    applied_theme: Option<ThemeMode>,
    /// Команды файла, нажатые во время набора: выполняются, когда поле отдало значение.
    actions_after_typing: Vec<EditorActionRequest>,
    rows: row_desk::RowDesk,
    /// Что редактор помнит о себе.
    black_box: BlackBox,
    /// Выбранная в диалоге папка журнала, пока настройка её не приняла.
    picked_diagnostics_folder: Option<std::path::PathBuf>,
    /// Отчёт о происшествии, который собирают, выбирают или пишут.
    report: black_box_desk::ReportDesk,
    cache_care: CacheCare,
    /// Когда в последний раз смотрели, умещается ли кеш в предел.
    cache_checked_at: Option<f64>,
    /// Владелец попросил очистить кеш, и ответа ещё нет.
    is_clearing_cache: bool,
}

impl EditorApp {
    // Собираем приложение по запросу запуска: набор данных и место настроек компоновки.
    // Файл настроек указывают отдельно, когда проверка не должна менять настройки пользователя.
    pub fn start(
        config: AppConfig,
        request: StartRequest,
        gpu: GpuSession,
        // Заведён раньше всех: всё, что случилось при запуске видеокарты, уже в нём.
        black_box: BlackBox,
    ) -> anyhow::Result<Self> {
        black_box.describe_card(&gpu.gpu);
        // Без ключей открывается пустой проект; наборы данных нужны только разработке.
        let fixture = Fixture::load(request.fixture.unwrap_or(FixtureId::EmptyProject));
        // Место настроек компоновки: заданный файл или системный каталог настроек.
        let store = match request.workspace_path {
            // Разработчик указал файл настроек: приложение работает с ним.
            Some(path) => WorkspaceStore::at(path),
            // Пути нет: компоновка живёт в системном каталоге настроек.
            None => WorkspaceStore::from_system(),
        };
        // Набор отдаёт документ: источники материала лежат в нём же.
        let document = fixture.into_project();
        // Собираем приложение из выбранного документа, места настроек и движка.
        let wake = gpu.wake.clone();
        let home = SettingsHome::load(store, (&config.background).into());
        // Движок открывает кеш сразу, поэтому место выбирают раньше него.
        let settings = home.now();
        let storage = &settings.storage;
        choose_cache_home(storage.folder.clone().unwrap_or_else(usual_cache));
        let services = EngineServices::on_gpu(
            gpu,
            &config,
            storage.limit(),
            settings.footage_looks(),
            settings.sound_graphs.choices(),
        )?;
        let shelves = ShelvesHome::new(ShelfPlaces::of(&home), Fonts::shared().clone());
        let mut app = Self::build(config, document, (home, shelves), services)?;
        app.black_box = black_box;
        app.obey_settings(None);
        app.restore_key_panel();
        app.restore_notes();
        app.data_folder = crate::font_shelf::data_folder();
        app.keep_copies_in(SafePlaces::usual());
        app.start_drawings(wake.clone())?;
        app.start_tables(wake.clone())?;
        let host = app.controller.host().clone();
        let ear = app.controller.another_ear();
        let ear = ear.map_err(|refusal| anyhow::anyhow!(notices::core_refusal_text(&refusal)))?;
        app.door.wake_by({
            let wake = wake.clone();
            move || wake()
        });
        app.errands.wake_by({
            let wake = wake.clone();
            move || wake()
        });
        app.workspace.home().followed_by({
            let wake = wake.clone();
            move |_| wake()
        });
        app.shelves.home().followed_by({
            let wake = wake.clone();
            move |_| wake()
        });
        app.keep_settings()?;
        app.keep_shelves()?;
        app.engine_ports.follow(&app.black_box);
        app.black_box.watch_project(&host);
        let facts = crate::workspace::facts_for_report(app.workspace.settings());
        app.black_box.describe_settings(facts);
        app.black_box.captures().attach_window({
            let wake = wake.clone();
            move || wake()
        });
        app.engine_ports
            .carry_exports(&host, Finished::StaysListed)?;
        app.keeper = Some(Keeper::start(host, ear, move || wake())?);
        if let Some(path) = request.project_path {
            // Событие разберёт первый кадр окна — тем же путём, что и выбор в диалоге.
            app.save
                .open_file(path, &app.controller, &mut app.save_events);
        }
        Ok(app)
    }

    // Создаём приложение для тестов: набор по умолчанию и компоновка только в памяти.
    // Тесты не должны читать и менять настройки рабочего пространства живого пользователя.
    #[cfg(test)]
    pub fn for_tests(config: AppConfig) -> Self {
        // Набор по умолчанию отдаёт документ целиком.
        let document = Fixture::default_fixture().into_project();
        // Собираем приложение с набором по умолчанию и местом настроек без файла.
        Self::build(
            config,
            document,
            (SettingsHome::in_memory(), ShelvesHome::in_memory()),
            EngineServices::for_tests(),
        )
        .unwrap()
    }

    /// То же приложение с настройками из этого места.
    #[cfg(test)]
    pub fn for_tests_with_settings(config: AppConfig, settings: SettingsHome) -> Self {
        Self::for_tests_with_homes(config, settings, ShelvesHome::in_memory())
    }

    /// То же приложение с этими настройками и полками.
    #[cfg(test)]
    pub fn for_tests_with_homes(
        config: AppConfig,
        settings: SettingsHome,
        shelves: ShelvesHome,
    ) -> Self {
        let document = Fixture::default_fixture().into_project();
        let services = EngineServices::for_tests();
        Self::build(config, document, (settings, shelves), services).unwrap()
    }

    // Создаём приложение для тестов с выбранным набором данных.
    #[cfg(test)]
    pub fn for_tests_with_fixture(config: AppConfig, fixture: Fixture) -> Self {
        // Набор теста отдаёт документ целиком.
        let document = fixture.into_project();
        // Собираем приложение с набором теста и местом настроек без файла.
        Self::build(
            config,
            document,
            (SettingsHome::in_memory(), ShelvesHome::in_memory()),
            EngineServices::for_tests(),
        )
        .unwrap()
    }

    // Создаём приложение для тестов из готового документа.
    //
    // Нужно там, где сценарий требует своего документа: наборы данных описывают эталонный вид,
    // а проверка жеста — конкретные времена, скорости и пробелы между клипами.
    #[cfg(test)]
    pub fn for_tests_with_project(config: AppConfig, document: Project) -> Self {
        // Документ пришёл целиком: источники уже лежат в нём.
        Self::build(
            config,
            document,
            (SettingsHome::in_memory(), ShelvesHome::in_memory()),
            EngineServices::for_tests(),
        )
        .unwrap()
    }

    // Собираем приложение из конфига, документа и места настроек окна.
    fn build(
        config: AppConfig,
        document: Project,
        (settings_home, shelves_home): (SettingsHome, ShelvesHome),
        services: EngineServices,
    ) -> anyhow::Result<Self> {
        // Копируем имя проекта из конфига в начальное состояние.
        let name = config.copy.project_name.clone();
        let connectors_folder = settings_home.folder();
        // Настройки прочитаны до сборки интерфейса: панели строятся по ним.
        let workspace = Workspace::new(settings_home);
        let history = workspace.settings().history.limits();
        let black_box = BlackBox::absent(black_box_desk::recorder_settings(
            &workspace.settings().black_box,
        ));
        let home = ProjectHome::default();
        // Документ монтажа вместе с ревизией живёт у контроллера.
        let clients = workspace.settings().clients;
        let errands = Arc::<Errands>::default();
        let actions = Arc::new(ProjectActions::new(home.clone(), errands.clone()));
        let exports = ExportDesk::new(services.exports, clients.exports_kept());
        let lent_card = Arc::<LentCard>::default();
        let asked = as_asked(workspace.home(), lent_card.clone());
        let tools = Tools {
            workshop: Arc::new(asked),
            models: ModelShelf::new(services.models),
            examine: services.examine,
            drafts: services.drafts,
            afresh: Default::default(),
            heard: Default::default(),
            attention: {
                let attention = Attention::new(exports.clone());
                attention.listens_to(services.playback.sounding());
                attention
            },
        };
        let chosen = chosen_in(workspace.home());
        let mut engine_ports = EnginePorts::new(tools, chosen, exports.clone(), &clients);
        let opened = Opened::new(document);
        let settings_port = Arc::new(SettingsPort::new(workspace.home().clone()));
        let shelves_port = Arc::new(ShelvesPort::new(shelves_home.clone()));
        let window_teller = window_desk::WindowTeller::default();
        let window_port = WindowPort::new(window_teller.desk().clone(), errands.clone());
        let screen_teller = screen_desk::ScreenTeller::default();
        let screen_port = ScreenPort::new(screen_teller.desk().clone());
        let program = ProgramPorts::of(settings_port)
            .and(shelves_port)
            .and(Arc::new(window_port))
            .and_told_by(Arc::new(screen_port));
        let host =
            crate::session::start(opened, &clients, history, actions, &engine_ports, program)?;
        workspace.home().serve(&host);
        engine_ports.start_works(&host)?;
        shelves_home.serve(&host);
        // Список коннекторов лежит рядом с настройками. До первого кадра дверь закрыта.
        let nobody = OwnerIs::AtTheWindow(Arc::new(|| ()));
        let door = DoorDesk::closed(&host, connectors_folder.as_deref(), nobody);
        // Файл проекта пишется настоящей атомарной записью, а путь выбирает системный диалог.
        let save = SaveFlow::new(
            &host,
            &home,
            Box::new(AtomicProjectWriter::new()),
            Box::new(SystemFilePicker::default()),
        )?;
        save.save_itself(workspace.settings().autosaving());
        let controller = WindowController::new(host, home)?;
        engine_ports.known_models().tells(controller.waker());
        // Собираем приложение из конфига, состояния, контроллера и начинки.
        Ok(Self {
            door,
            errands,
            window_teller,
            screen_teller,
            keeper: None,
            close: close::CloseState::Open,
            last_work: ending::LastWork::of(
                controller.host().clone(),
                controller.home().clone(),
                (workspace.home().clone(), shelves_home.clone()),
                exports.clone(),
            ),
            left_over: Default::default(),
            homeless: None,
            homeless_asked_at: None,
            #[cfg(test)]
            fake_playback: services.fake_playback,
            playback: playback_bridge::PlaybackBridge::new(
                services.playback,
                services.voices,
                services.veils,
                services.cutouts,
                services.steady,
                services.shelves,
                services.trials,
            )
            .with_physics(services.solids),
            sound: sound_keeper::SoundKeeper::default(),
            made_sounds: services.made_sounds,
            balance: None,
            gaps: Default::default(),
            tracking: tracking_desk::TrackingDesk::new(services.tracker),
            tracking_network: tracking_network::TrackingNetwork::new(
                engine_ports.known_models().clone(),
                &workspace.settings().tracking,
            ),
            objects: object_desk::ObjectDesk::new(
                services.objects,
                engine_ports.known_models().clone(),
                workspace.settings().tracking.model.as_deref(),
                workspace.settings().object_masks.model.as_deref(),
            ),
            surfaces: surface_desk::SurfaceDesk::new(services.surfaces),
            aim: aim_desk::AimDesk::new(services.faces),
            transcript: transcript::TranscriptDesk::new(
                services.speech,
                engine_ports.known_models().clone(),
                workspace.settings().speech_model.as_deref(),
            ),
            microphone: services.microphone,
            voice: None,
            hand: record_desk::Hand::default(),
            #[cfg(test)]
            fake_microphone: services.fake_microphone,
            #[cfg(test)]
            fake_voices: services.fake_voices,
            #[cfg(test)]
            fake_tracker: services.fake_tracker,
            #[cfg(test)]
            fake_faces: services.fake_faces,
            #[cfg(test)]
            fake_surfaces: services.fake_surfaces,
            #[cfg(test)]
            fake_veils: services.fake_veils,
            #[cfg(test)]
            fake_cutouts: services.fake_cutouts,
            #[cfg(test)]
            fake_objects: services.fake_objects,
            #[cfg(test)]
            fake_steady: services.fake_steady,
            #[cfg(test)]
            fake_judge: services.fake_judge,
            #[cfg(test)]
            fake_speech: services.fake_speech,
            #[cfg(test)]
            fake_models: services.fake_models,
            preview: None,
            shelves: shelf_desk::ShelfDesk::new(shelves_home),
            effects_seen: Default::default(),
            hovered_tile: None,
            lut_reading: None,
            effect_tiles: services.effect_tiles,
            drawings: drawing_desk::DrawingDesk::default(),
            tables: table_desk::TableDesk::default(),
            physics: physics_desk::PhysicsDesk::default(),
            told_breaks: BTreeSet::new(),
            variants: variant_desk::VariantDesk::default(),
            inspector_shows_tiles: false,
            scopes: services.scopes,
            samples: services.samples,
            pictures: services.pictures.clone(),
            folder_opener: crate::desktop::open_folder,
            data_folder: None,
            // Конфиг темы, геометрии и подписей.
            config,
            // Начальное состояние интерфейса.
            state: UiState::with_project_name(name),
            controller,
            // Незавершённых импортов нет: очередь наполнится, когда пользователь выберет файлы.
            imports: ImportQueue::default(),
            awaited_picture: None,
            // Файлы разбирает и рисует медиадвижок.
            media: MediaService::new(services.media),
            exports,
            engine_ports,
            lent_card,
            #[cfg(test)]
            last_refusal: None,
            known_past: None,
            card: services.card,
            cache_desk: cache_desk::CacheDesk::new(services.cache_maker, services.format_trials),
            frames_ahead: services.frames_ahead,
            originals: services.originals,
            proxies: services.proxies,
            clean: copy_desk::CleanDesk::default(),
            detail: copy_desk::DetailDesk::default(),
            detail_wait: cache_desk::detail_wait::DetailWait::new(services.detail_pace),
            smooth: smooth_desk::SmoothDesk::default(),
            project_opened: std::time::SystemTime::now(),
            #[cfg(test)]
            fake_cache_maker: services.fake_cache_maker,
            #[cfg(test)]
            fake_exports: services.fake_exports,
            // Диалог закрыт до явного нажатия Export.
            export_ui: ExportUiState::default(),
            project_settings: ProjectSettingsWindow::default(),
            // Кадра пока нет: адаптер представления пуст.
            frames: FramePresentation::new(services.pictures.clone()),
            // Карточки библиотеки ещё не получили texture или форму волны.
            library_media: LibraryMediaPresentation::new(services.pictures.clone()),
            filmstrips: filmstrip::Filmstrips::new(services.pictures),
            // Видимой части библиотеки ещё нет: панель заполнит её первым же кадром.
            visible_library_media: Vec::new(),
            // Снимать пока нечего: незавершённых запросов нет.
            offscreen_library_requests: Vec::new(),
            // Буфер событий кадра пока пуст.
            media_events: Vec::new(),
            // Буфер порции импорта пока пуст: очередь наполнится выбором файлов.
            probe_batch: Vec::new(),
            relinks: Vec::new(),
            // До первого кадра окна часы стоят в начале отсчёта.
            media_clock: MediaClock::ZERO,
            save,
            // Буфер событий файла пока пуст.
            save_events: Vec::new(),
            // До Copy вставлять нечего; системный clipboard тяжёлых медиа не используется.
            clipboard: None,
            choice_trace: None,
            turn_before_gesture: ChoiceTurn::default(),
            late_answer_to: None,
            has_foreign_drafts: false,
            // Настройки рабочего пространства прочитаны из файла.
            workspace,
            settings_keeper: None,
            settings_hand: Default::default(),
            // Тема ещё не отдана контексту: это случится в первом кадре.
            applied_theme: None,
            actions_after_typing: Vec::new(),
            rows: row_desk::RowDesk::default(),
            black_box,
            picked_diagnostics_folder: None,
            report: black_box_desk::ReportDesk::default(),
            cache_care: services.cache_care,
            cache_checked_at: None,
            is_clearing_cache: false,
        })
    }
    /// Ставит на место проекта готовый документ, что бы в прежнем ни было.
    #[cfg(test)]
    pub fn replace_document(&mut self, document: Project, origin: DocumentOrigin) {
        let next = match origin {
            DocumentOrigin::New | DocumentOrigin::Rescued => Next::New(Box::new(document)),
            DocumentOrigin::File {
                written_at,
                identity,
            } => Next::File(Box::new(ProjectFile {
                // Записать сюда нельзя: такой папки нет.
                path: "/no-such-folder/opened.fcreator".into(),
                place: OwnFile::at("/no-such-folder/opened.fcreator".as_ref()).into(),
                document: document.into(),
                identity,
                view: WindowView::USUAL,
                written_at,
                lost: Vec::new(),
            })),
        };
        let parting = self.controller.host().parting_with_all();
        self.replace_project(next, parting).unwrap();
    }

    /// Открывает другой проект: документ, история и медиасессия начинаются заново. Документ заменяется целиком или не
    /// заменяется вовсе, и пока ядро не согласилось, в окне не меняется ничего.
    fn replace_project(&mut self, next: Next, parting: Parting) -> Result<(), Refusal> {
        let lost = match &next {
            Next::File(file) => file.lost.clone(),
            Next::New(_) => Vec::new(),
        };
        self.controller.replace_project(next, parting)?;
        self.save.is_settled(&self.controller, lost);
        // Всё, что человек выбрал и открыл, было в прежнем проекте.
        self.state.forget_project();
        self.preview = None;
        self.hand = Default::default();
        self.playback.replace_document();
        self.cache_desk.forget();
        self.clean.forget();
        self.detail.forget();
        self.smooth.forget();
        self.frames_ahead.forget_project();
        self.originals.close();
        self.proxies.forget_project();
        self.project_opened = std::time::SystemTime::now();
        self.sound.forget();
        self.transcript.forget_project();
        self.gaps.forget_project();
        self.tracking.forget_project();
        self.aim.forget_project();
        // Запись закончена раньше, вместе с просьбой открыть другой проект.
        self.voice = None;
        self.shelves.forget_project();
        self.samples.forget_project();
        // Расчёты прежнего проекта к новому не относятся: очередь начинается с нового поколения.
        // Часы берём последние известные: по ним исполнитель назначит подтверждения отмены.
        self.media.begin_session(self.media_clock);
        // Незавершённые импорты прежнего проекта к новому не относятся: их строки закрываются.
        //
        // Иначе ожидающие файлы встали бы в источники нового проекта, а строки в разборе
        // держали бы запросы отменённой сессии и вечно просили перерисовку.
        self.imports.clear();
        self.awaited_picture = None;
        // Номера таблиц у каждого проекта свои: открытая таблица и подставленная строка остались бы от чужой.
        self.rows = Default::default();
        self.tables.forget_project();
        self.variants.forget_project();
        self.drawings.forget_project();
        // Показанный кадр относился к прежнему проекту и переживать его не должен.
        self.frames.clear();
        // Текстуры и peaks библиотеки принадлежат старому документу и не переживают его.
        self.library_media.clear();
        self.filmstrips.clear();
        // Видимая часть библиотеки относится к прежним адресам содержимого.
        self.visible_library_media.clear();
        // Буфер снятых запросов тоже относился к прежнему проекту.
        self.offscreen_library_requests.clear();
        // Фрагмент мог ссылаться на источники прежнего документа, поэтому Paste не переносится
        // между проектами и не создаёт dangling media references.
        self.clipboard = None;
        self.has_foreign_drafts = true;
        Ok(())
    }

    /// Открыли другой проект: недописанное в полях панелей, выбранное внутри них мышью и отмена набора относились к прежнему.
    /// Лежит это не в [`UiState`], а в памяти виджетов, под номерами объектов, и в новом проекте те же номера у других вещей.
    /// Размеры панелей и прокрутку egui хранит отдельно: они остаются.
    fn forget_drafts(&mut self, context: &egui::Context) {
        if !std::mem::take(&mut self.has_foreign_drafts) {
            return;
        }
        egui::Popup::close_all(context);
        context.data_mut(|memory| {
            let drafts: Vec<_> = memory.temp_keys().collect();
            for draft in drafts {
                memory.remove_temp_raw(draft);
            }
            memory.remove_by_type::<egui::text_edit::TextEditState>();
        });
    }

    /// Новый кадр превью, который уйдёт на экран вместе с этим кадром окна: по его метке в журнале
    /// находится правка, из-за которой он нарисован.
    pub(crate) fn take_frame_to_carry(&mut self) -> Option<trace::FrameTrace> {
        self.playback.take_frame_to_carry()
    }

    /// Вывод принял кадр окна. Только теперь показанное можно засчитать съёмке: от кадра, от которого вывод отказался, на экране ничего не
    /// осталось, и его место займёт следующий.
    pub(crate) fn frame_is_queued(&mut self) {
        let (shows, screen) = self.playback.take_picture_to_capture();
        self.black_box.captures().window_shows(shows, screen);
    }

    // Подставляем свой поток работы с файлом: тесты не открывают системных диалогов.
    #[cfg(test)]
    pub fn attach_save_flow(
        &mut self,
        writer: Box<dyn ProjectWriter>,
        picker: Box<dyn FilePicker>,
    ) {
        // Заменяем поток целиком: выбор файла и исполнитель записи приходят из теста. Сам он не сохраняет, пока не попросят.
        let (host, home) = (self.controller.host(), self.controller.home());
        self.save = SaveFlow::new(host, home, writer, picker).unwrap();
        self.change_settings(|own| own.autosave = false);
    }

    /// Привязывает системные диалоги к окну: они остаются поверх редактора.
    pub(crate) fn show_dialogs_over(&mut self, window: std::sync::Arc<winit::window::Window>) {
        self.save
            .use_picker(Box::new(SystemFilePicker::over(window)));
    }

    // Отдаём проигрыватель проверок: по нему видно команды и время.
    #[cfg(test)]
    pub(crate) fn fake_playback(&self) -> &crate::engine::fake::FakePlayback {
        self.fake_playback
            .as_ref()
            .expect("приложение собрано для проверок")
    }

    // Отдаём поток работы с файлом: тесты проверяют его состояние и вопросы пользователю.
    #[cfg(test)]
    pub fn save_flow(&self) -> &SaveFlow {
        // Возвращаем поток без изменяемого доступа.
        &self.save
    }

    // Отдаём очередь импорта: тесты проверяют состояния файлов и разбор.
    #[cfg(test)]
    pub fn imports(&self) -> &ImportQueue {
        // Возвращаем очередь без изменяемого доступа.
        &self.imports
    }
    // Отдаём документ для проверок кадра: в самом приложении чтение идёт через контроллер.
    #[cfg(test)]
    pub fn document(&self) -> &crate::model::project::Project {
        // Возвращаем документ владельца без изменяемого доступа.
        self.controller.document()
    }

    // Отдаём настройки рабочего пространства: тесты сверяют размеры, видимость и масштаб.
    #[cfg(test)]
    pub fn workspace(&self) -> &Workspace {
        // Возвращаем владельца настроек без изменяемого доступа.
        &self.workspace
    }
    /// Держит палитру и стиль egui такими, как выбрано в меню.
    ///
    /// Стиль живёт в опциях контекста, поэтому без смены темы он не переустанавливается.
    fn ensure_theme(&mut self, ui: &mut egui::Ui) {
        let choice = self.workspace.settings().theme;
        let mode = choice.mode(ui.ctx().system_theme());
        if self.applied_theme == Some(mode) {
            return;
        }
        self.config.theme = AppTheme::of(mode);
        crate::theme::egui_style::install(ui.ctx(), &self.config.theme);
        // Корневой Ui создан до смены и держит прежний стиль: без замены первый кадр был бы
        // наполовину в старой теме.
        ui.set_style(ui.ctx().global_style());
        self.applied_theme = Some(mode);
    }
}

impl EditorApp {
    /// Собираем кадр в полном viewport независимо от рамки, добавленной host.
    /// Вызывать внутри `Context::run_ui` native host-а или headless harness.
    /// Host исполняет весь `FullOutput`: platform/viewport effects, repaint,
    /// textures и shapes. Headless caller явно обрабатывает или очищает deltas.
    pub(crate) fn compose(&mut self, ui: &mut egui::Ui) {
        let _composing = crate::state::journal::composing();
        root::show(ui.ctx(), |root| self.compose_content(root));
    }

    // Только эта функция собирает UI; host и harness не дублируют её логику.
    fn compose_content(&mut self, ui: &mut egui::Ui) {
        // После approval документ больше не принимает ввод и не создаёт новый runtime.
        // Окно закроется, как только исполнит уже отправленную команду.
        if self.close == close::CloseState::Complete {
            return;
        }
        #[cfg(test)]
        if let Some(fake) = &self.fake_playback {
            fake.advance_to(ui.input(|input| input.time));
        }
        keys_in_turn::install(ui.ctx());
        self.state.begin_frame();
        self.follow_settings_hand(ui.ctx());
        // Отдаём контексту тему и шаг раскладки: повторять их каждый кадр незачем.
        self.ensure_theme(ui);
        // Отдаём egui масштаб интерфейса: он же согласует минимальный размер окна.
        self.workspace.apply_scale(ui.ctx(), &self.config.layout);
        // Прокачиваем медиасервис до панелей: свежий кадр этого кадра смогут нарисовать (шаг 13).
        self.follow_others();
        self.follow_ended_works();
        self.follow_door(ui.ctx());
        self.follow_variants(ui.ctx());
        self.pump_media(ui);
        // Файлы, брошенные в окно снаружи, попадают в очередь импорта до отрисовки библиотеки.
        self.follow_dropped_files(ui);
        // Применяем ответы фоновой записи до панелей: подпись сохранения уже свежая.
        self.pump_save();
        // Ход экспорта и сообщение о готовом файле.
        self.pump_exports();
        self.follow_black_box(ui.ctx());
        self.follow_picked_files();
        // System close должен открыть modal в этом же кадре, а не после его отрисовки.
        if ui.input(|input| input.viewport().close_requested()) {
            self.request_close();
            ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if self.follow_close_approval(ui.ctx()) {
            return;
        }
        // Настройки мог сменить и не этот кадр: чужая программа, второе окно, правка файла руками.
        self.follow_settings();
        // Причину отказа настроек компоновки показываем словами, а не прячем.
        if let Some(error) = self.workspace.take_new_complaint() {
            let text = complaint_text(&error);
            match complaint_detail(&error) {
                Some(detail) => self.state.notify_with(text, detail),
                None => self.state.notify(text),
            }
        }
        // Читаем ввод жеста до отрисовки панелей: Escape отменяет жест, начатый раньше.
        self.follow_gesture_input(ui);
        self.follow_changes_key(ui);
        // Shortcut-ы проходят после Escape жеста, но до панелей: они не создают второй
        // монтажный путь и не получают события, удержанные TextEdit, modal или popup.
        self.follow_editor_shortcuts(ui);
        // Время кадра нужно часам воспроизведения, автосохранению и записи настроек.
        let frame_time = ui.input(|input| input.time);
        // Позиция и режим приходят от common clock; observation не создаёт seek.
        self.pump_playback(ui.ctx());
        self.follow_effect_trials();
        self.follow_drawings();
        self.follow_tables();
        self.follow_shelves();
        self.follow_rows(ui.ctx());
        self.follow_particle_picture();
        self.follow_effect_tiles(ui.ctx());
        self.follow_motion_sound();
        self.remember_key_panel();
        self.remember_notes();
        self.follow_curve_requests();
        self.follow_compare(ui.ctx());
        self.follow_scopes(ui.ctx());
        self.follow_voice_cleaning(ui.ctx());
        self.follow_veils(ui.ctx());
        self.follow_steadiness(ui.ctx());
        self.tell_attention(frame_time);
        self.follow_cache_making(ui.ctx());
        self.follow_tracking_network();
        self.follow_aim();
        self.follow_surfaces(ui.ctx());
        self.follow_objects(ui.ctx());
        self.follow_tracking(ui.ctx());
        self.follow_transcript(ui.ctx());
        self.follow_voice_recording(ui.ctx());
        self.follow_cache(frame_time);
        self.follow_kept_physics(ui.ctx());
        self.forget_drafts(ui.ctx());
        // Собираем панели по плану компоновки: их размеры и видимость задаёт пользователь.
        layout::show_panels(self, ui);
        self.follow_mask_wish();
        self.catch_up_scopes(ui.ctx());
        // Видимые карточки библиотеки получают каждый свою миниатюру или форму волны.
        //
        // Порядок обязателен именно такой: запросы подаются по той видимой части, которую панель
        // нарисовала в этом же кадре. Поэтому прокрутка библиотеки сразу меняет набор работы,
        // а не ждёт следующего кадра; бюджет кадра и снятие ушедших из вида запросов живут там же.
        let library_work = self.sync_library_media();
        self.follow_instrument_sounds();
        self.sync_filmstrips();
        // Пока provider не ответил, egui продолжает качать media clock без busy loop.
        // Панели могут запустить transport после pump_playback: следующий кадр
        // нужен уже здесь, иначе native окно останется ждать внешнего ввода.
        if self.playback.is_running() {
            // Плейхед и кадр меняются вместе с обновлением экрана.
            ui.ctx().request_repaint();
        } else if self.playback.awaits_frame() {
            // Готовый кадр сам разбудит окно; этот срок — страховка.
            ui.ctx()
                .request_repaint_after(self.config.background.poll_interval);
        }
        if self.library_media.has_pending()
            || self.filmstrips.has_pending()
            // Свежая работа этого кадра тоже требует следующего: иначе очередь встала бы.
            || library_work
        {
            // Кадр мока приходит быстро, а реальный provider не требует постоянной перерисовки.
            ui.ctx()
                .request_repaint_after(self.config.background.poll_interval);
        }
        if self.exports.queue().has_work() {
            ui.ctx()
                .request_repaint_after(self.config.background.export_check_interval);
        }
        // Поверх панелей показываем вопрос о несохранённых правках, если он есть.
        self.show_unsaved_question(ui);
        self.show_file_question(ui);
        self.show_homeless_question(ui);
        self.show_left_over(ui);
        // Export modal рисуется последним: он блокирует ввод в панели и показывает общий task list.
        self.show_export_dialog(ui);
        // Вопрос о закрытии стоит выше окна экспорта, из которого его могли вызвать.
        self.show_export_close_question(ui);
        // Справка shortcuts тоже является modal и потому рисуется выше обычных панелей.
        self.show_shortcuts_dialog(ui);
        self.show_settings(ui);
        self.show_project_settings(ui);
        self.show_effect_source(ui);
        self.show_dialog_wait(ui);
        self.show_door_question(ui);
        self.show_variant_questions(ui);
        self.show_drop_hint(ui);
        // Правки панелей уже в документе: видно, куда увела ручку рука.
        self.follow_recording(ui.ctx());
        // После панелей закрываем жест, который никто не подтвердил: объект мог исчезнуть из кадра.
        self.close_orphan_gesture(ui);
        // Просьба поставить живёт один кадр: чужой правке она не достанется.
        self.state.forget_placed();
        self.settle_choice();
        self.end_choice_put_out_of_sight();
        // Запись могла начаться прямо сейчас: применяем её последствия в этом же кадре.
        self.flush_save_events();
        if let Some(left) = self.state.fade_notice(frame_time) {
            ui.ctx().request_repaint_after(left);
        }
        // Результат file worker должен дойти до UI без нового пользовательского ввода.
        if self.controller.save_in_progress()
            || self.controller.is_counting()
            || self.save.is_waiting()
        {
            ui.ctx()
                .request_repaint_after(self.config.background.poll_interval);
        }
        // Панели этого кадра уже сделали всё, о чём их просили: чужим программам рассказывают о том, что вышло.
        self.tell_window(ui.ctx());
        self.tell_screen();
        // Только approval начинает teardown; Cancel и failed save сюда не попадают.
        self.follow_close_approval(ui.ctx());
    }

    // Исполняем действия шапки: меню файла, меню компоновки и кнопки окна.
    fn apply_top_bar_actions(
        &mut self,
        // Действия, собранные шапкой за кадр.
        actions: Vec<top_bar::TopBarAction>,
        // Контекст окна: им выполняются команды окна и читается его состояние.
        context: &egui::Context,
    ) {
        // Действия идут в порядке, в котором их собрала шапка.
        for action in actions {
            // Разбираем вид действия.
            match action {
                // Пункт меню File.
                top_bar::TopBarAction::File(choice) => {
                    // Save/Open из меню и с клавиатуры проходят один application action.
                    // New/Save As/autosave имеют отдельную семантику File menu и остаются там.
                    match choice {
                        FileMenuChoice::Save => {
                            self.invoke_editor_action(EditorActionRequest::SaveProject, context)
                        }
                        FileMenuChoice::Open => {
                            self.invoke_editor_action(EditorActionRequest::OpenProject, context)
                        }
                        FileMenuChoice::SaveAs => {
                            self.invoke_editor_action(EditorActionRequest::SaveProjectAs, context)
                        }
                        FileMenuChoice::New => {
                            self.invoke_editor_action(EditorActionRequest::NewProject, context)
                        }
                        other => self.apply_file_choice(other),
                    }
                }
                top_bar::TopBarAction::Variant(wish) => self.follow_variant_wish(wish),
                // Диалог берёт current document defaults и provider capabilities только при открытии.
                // Кнопка идёт тем же путём, что и клавиша: открытая обрезка сначала принимается.
                top_bar::TopBarAction::OpenExport => {
                    self.invoke_editor_action(EditorActionRequest::ExportVideo, context)
                }
                // Справка не меняет документ и не живёт в проектном файле.
                top_bar::TopBarAction::AskAboutFile => self.save.ask_about_file(),
                top_bar::TopBarAction::OpenShortcuts => self.state.set_shortcuts_open(true),
                // Действие меню компоновки: панели, масштаб интерфейса и возврат компоновки.
                top_bar::TopBarAction::Layout(action) => {
                    self.apply_workspace_action(action, context);
                }
                // Просьба закрыть окно: несохранённые правки сначала требуют ответа.
                top_bar::TopBarAction::RequestClose => self.request_close(),
                // Разворот или возврат окна: состояние окна знает система, а не панель.
                top_bar::TopBarAction::ToggleMaximize => {
                    // Читаем текущее состояние: развёрнутое окно возвращаем, обычное разворачиваем.
                    let maximized = context
                        .input(|input| input.viewport().maximized)
                        .unwrap_or(false);
                    // Просим окно о новом состоянии.
                    context.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                // Сворачивание окна.
                top_bar::TopBarAction::Minimize => {
                    // Просим окно свернуться.
                    context.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                // Перемещение окна за свободное место шапки.
                top_bar::TopBarAction::MoveWindow => {
                    // Просим систему вести перемещение до отпускания кнопки мыши.
                    context.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }
        }
        // Действие могло заменить документ: применяем события до отрисовки остальных панелей.
        self.flush_save_events();
    }

    /// Открывает окно экспорта с настройками документа и выделенным отрезком.
    fn open_export(&mut self) {
        self.keep_voice_take_now();
        // В файл уходит весь проект, а не содержимое составного клипа: длину и отрезок окно
        // должно показать его же.
        self.open_sequence(SequenceId::Root);
        let folder = self
            .save
            .location()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_owned)
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        self.export_ui.open(
            self.controller.document(),
            // Косая черта в названии проекта не должна превратиться в папку.
            &folder.join(self.state.project_name.trim().replace('/', "-")),
            self.selected_range(),
        );
    }

    /// То же окно для набора видео: по файлу на строку таблицы.
    fn open_export_of(&mut self, files: Vec<export_ui::RowFile>) {
        self.open_export();
        self.export_ui.take_rows(files);
    }

    /// Каждый запрос — свой файл. Начинаются либо все, либо ни один.
    fn start_export(&mut self, mut requests: Vec<ExportRequest>) {
        let known = requests.iter().map(|request| &request.output);
        // Ссылка в никуда тоже занимает имя.
        let taken = known.filter(|file| file.symlink_metadata().is_ok());
        let taken: Vec<_> = taken.cloned().collect();
        if taken.iter().any(|file| !self.export_ui.may_replace(file)) {
            self.export_ui.ask_to_replace(taken);
            return;
        }
        // Заменить можно только то, что человек видел и на что согласился. Появится файл позже — его не тронут.
        for request in &mut requests {
            request.publishing.if_taken = if taken.contains(&request.output) {
                IfTaken::Replace
            } else {
                IfTaken::Refuse
            };
        }
        // Отмена при открытом окне экспорта могла увести внутрь составного клипа.
        let project = match self
            .controller
            .confirmed_document()
            .opened_at(SequenceId::Root)
        {
            Ok(project) => project,
            Err(error) => return self.state.notify(notices::compound_error_text(error)),
        };
        let render_cache = self.workspace.settings().render_cache;
        let prepared = render_cache.style(self.cache_desk.trials());
        for request in &requests {
            let checked = self.exports.queue().check(request, &project);
            if let Err(error) = checked {
                return self.export_ui.refuse(error);
            }
        }
        let shelves = self.playback.shelves();
        for request in requests {
            // Формат могли удалить, пока окно открыто: тогда выводится основной кадр.
            let filled = match request
                .row
                .as_ref()
                .map(|row| project.with_row(row, self.controller.knowledge()))
            {
                Some(Err(error)) => return self.state.notify(notices::clip_error_text(error)),
                Some(Ok(filled)) => Some(filled),
                None => None,
            };
            let project = filled.as_ref().unwrap_or(&project);
            let framed = request
                .frame
                .and_then(|frame| project.in_format(frame, self.controller.knowledge()));
            let project = framed.as_ref().unwrap_or(project);
            let submitted = self
                .exports
                .queue()
                .submit(request, project, prepared, shelves);
            if let Err(error) = submitted {
                return self.export_ui.refuse(error);
            }
        }
        self.export_ui.accept();
        self.state.notify("Export started.");
        // Сразу, не дожидаясь следующего кадра: без событий окна его может и не быть.
        self.pump_exports();
    }

    /// Отдельным вызовом: очередь отпускают раньше, чем разбирают ответ.
    fn retry_export(&self, id: ExportJobId) -> Result<(), ExportValidationError> {
        self.exports.queue().retry(id)
    }

    /// Двигает очередь экспорта и рассказывает, чем закончились задачи.
    fn pump_exports(&mut self) {
        let news = self.exports.queue().poll();
        for news in news {
            self.state.notify(match news {
                ExportNews::Finished { file } => format!("Exported {file}"),
                ExportNews::Failed { file, reason } => {
                    self.black_box.note_failed_export();
                    let reason = notices::helper_failure_text(&reason);
                    format!("Export of {file} failed. {reason}")
                }
            });
        }
    }

    // Рисуем export modal после всех обычных панелей и исполняем собранные typed intents.
    fn show_export_dialog(&mut self, ui: &mut egui::Ui) {
        // Разделяем владельцев: modal видит документ и очереди только на чтение, а draft меняет сам.
        let actions = {
            let Self {
                export_ui,
                config,
                controller,
                exports,
                imports,
                ..
            } = self;
            export_ui::show(
                ui,
                export_ui,
                config,
                export_ui::ExportUiView {
                    project: controller.document(),
                    exports: &exports.queue(),
                    imports,
                },
            )
        };
        self.apply_export_actions(actions);
    }

    fn open_project_settings(&mut self) {
        let settings = self.controller.document().project_settings();
        self.project_settings.open(settings);
    }

    fn show_project_settings(&mut self, ui: &mut egui::Ui) {
        let window = &mut self.project_settings;
        if let Some(edits) = project_settings::show(ui, window, &self.config) {
            self.apply_command(EditorCommand::EditProjectSettings { edits });
        }
    }

    // Показываем shortcut table последним: modal перехватывает фокус и блокирует документный ввод.
    fn show_shortcuts_dialog(&mut self, ui: &mut egui::Ui) {
        if !self.state.shortcuts_open() {
            return;
        }
        if crate::ui::shortcuts::show(ui, &self.config) {
            self.state.set_shortcuts_open(false);
        }
    }

    // Исполняем действия modal: UI не получает mutable Project и не вызывает provider напрямую.
    fn apply_export_actions(&mut self, actions: Vec<ExportUiAction>) {
        for action in actions {
            match action {
                ExportUiAction::Start(request) => self.start_export(request),
                ExportUiAction::ChooseFile { suggested } => {
                    self.ask_for_file(FilePurpose::ExportVideo { suggested });
                }
                ExportUiAction::ChooseFolder => self.ask_for_file(FilePurpose::ExportFolder),
                ExportUiAction::RetryExport(id) => match self.retry_export(id) {
                    Ok(()) => {
                        self.export_ui.accept();
                        self.pump_exports();
                    }
                    Err(error) => self.export_ui.refuse(error),
                },
                ExportUiAction::CancelExport(id) => self.exports.queue().cancel(id),
                // Import пользуется тем же task list, но его lifecycle остаётся владельцем ImportQueue.
                ExportUiAction::CancelImport(import) => {
                    self.apply_library_actions(vec![LibraryAction::CancelImport { import }]);
                }
                ExportUiAction::RetryImport(import) => {
                    self.apply_library_actions(vec![LibraryAction::RetryImport { import }]);
                }
            }
        }
    }

    // Исполняем выбранный пункт меню File.
    fn apply_file_choice(&mut self, choice: FileMenuChoice) {
        // Имя проекта нужно только для предложенного имени файла.
        let project_name = self.state.project_name.clone();
        if matches!(
            choice,
            FileMenuChoice::New | FileMenuChoice::Open | FileMenuChoice::OpenRecent(_)
        ) {
            // Дубль должен попасть в проект до вопроса о несохранённых правках.
            self.keep_voice_take_now();
        }
        // События файла собираются в буфер кадра и применяются в конце обработки.
        match choice {
            // Новый проект: правки сначала требуют ответа пользователя.
            FileMenuChoice::New => self
                .save
                .request_new(&mut self.controller, &mut self.save_events),
            // Открытие проекта из файла.
            FileMenuChoice::Open => self
                .save
                .request_open(&mut self.controller, &mut self.save_events),
            FileMenuChoice::OpenRecent(path) => {
                self.save
                    .request_open_file(path, &mut self.controller, &mut self.save_events);
            }
            FileMenuChoice::ClearRecent => self.workspace.clear_recent_projects(),
            // Сохранение по известному пути или с выбором имени файла.
            FileMenuChoice::Save => {
                self.save
                    .request_save(&project_name, &mut self.controller, &mut self.save_events)
            }
            // Сохранение под выбранным именем файла.
            FileMenuChoice::SaveAs => self.save.request_save_as(
                &project_name,
                &mut self.controller,
                &mut self.save_events,
            ),
            // Переключатель автоматического сохранения.
            FileMenuChoice::ToggleAutosave => {
                self.change_settings(|own| own.autosave = !own.autosave);
                if self.save.autosave_enabled() && !self.save.has_file() {
                    self.state
                        .notify("Autosave starts after you save the project once.");
                }
            }
            FileMenuChoice::NewVariant => {
                self.state.variants.naming = Some(Naming::new_variant());
            }
            FileMenuChoice::OpenProjectSettings => self.open_project_settings(),
            FileMenuChoice::OpenSettings => self.open_settings(),
        }
        // Применяем последствия выбора в этом же кадре.
        self.flush_save_events();
    }

    // Показываем вопрос о несохранённых правках и исполняем ответ пользователя.
    fn show_unsaved_question(&mut self, ui: &mut egui::Ui) {
        // Рисование и решение разделены: тесты проверяют решение без окна.
        let Some(answer) = self.draw_unsaved_question(ui) else {
            // Пользователь ещё не ответил.
            return;
        };
        // Применяем выбор пользователя.
        self.apply_unsaved_answer(answer);
    }

    // Рисуем вопрос о несохранённых правках, если он ждёт ответа.
    fn draw_unsaved_question(&mut self, ui: &mut egui::Ui) -> Option<UnsavedAnswer> {
        // Версия всей работы, какой окно видит её в этом кадре: ответ относится к ней.
        let work = self.controller.seen_work();
        // Вопроса нет: рисовать нечего.
        let (intent, is_changed) = self.save.ask_at(work)?;
        // Тексты вопроса живут в notices: панель их не сочиняет.
        let mut question = notices::unsaved_question(&self.state.project_name, intent);
        if is_changed {
            question = format!("{} {question}", notices::CHANGED_WHILE_ASKED);
        }
        // Модальное окно забирает ввод, пока вопрос открыт.
        let title = notices::UNSAVED_TITLE;
        confirm::show(
            ui,
            &self.config,
            title,
            &question,
            confirm::AskedAbout::version(work),
        )
    }

    // Применяем ответ пользователя на вопрос о несохранённых правках.
    fn apply_unsaved_answer(&mut self, answer: UnsavedAnswer) {
        // Переводим ответ интерфейса в решение потока работы с файлом.
        let choice = match answer {
            // Сначала записать документ.
            UnsavedAnswer::Save => UnsavedChoice::Save,
            // Выполнить действие без записи.
            UnsavedAnswer::Discard => UnsavedChoice::Discard,
            // Отказаться от действия.
            UnsavedAnswer::Cancel => UnsavedChoice::Cancel,
        };
        if choice == UnsavedChoice::Cancel {
            // Просила закрыть, может быть, система, а человек решил остаться.
            self.last_work.person_stays();
        }
        // Имя проекта нужно, если пользователь выбрал сохранение.
        let project_name = self.state.project_name.clone();
        // Применяем выбор пользователя.
        self.save.answer_unsaved(
            choice,
            &project_name,
            &mut self.controller,
            &mut self.save_events,
        );
        // Действие могло заменить документ или начать запись: применяем события сразу.
        self.flush_save_events();
    }

    // Применяем ответы фоновой записи и их последствия.
    fn pump_save(&mut self) {
        // Забираем буфер событий у приложения: так обработка не спорит с заимствованием.
        let mut events = core::mem::take(&mut self.save_events);
        // Ответы фоновой записи приходят к владельцу документа по метке записи.
        self.save.pump(&mut self.controller, &mut events);
        // Применяем события: замена документа и объяснения.
        self.apply_save_events(&mut events);
        // Пустой буфер возвращается приложению: следующему кадру не нужна новая память.
        self.save_events = events;
    }

    // Применяем события работы с файлом: замена документа и объяснения словами.
    fn apply_save_events(&mut self, events: &mut Vec<SaveEvent>) {
        // Отказ заменить проект сам начинает запись: её события разберут следующим кадром.
        let mut later = Vec::new();
        // Разбираем события по одному.
        for event in events.drain(..) {
            let wanted = match &event {
                SaveEvent::ProjectOpened { path, .. } => Replacement::File(path.clone()),
                _ => Replacement::New,
            };
            let Err(refusal) = self.apply_save_event(event) else {
                continue;
            };
            // Согласия на то, что открыто сейчас, человек не давал: о нём и спросят.
            let was_not_asked = matches!(
                refusal.reason.as_deref(),
                Some(reasons::PROJECT_UNSAVED | reasons::PROJECT_REPLACED)
            );
            if was_not_asked {
                self.save
                    .try_again(wanted, &mut self.controller, &mut later);
            } else {
                self.state.notify(notices::core_refusal_text(&refusal));
            }
        }
        events.append(&mut later);
        if events.is_empty() {
            self.save.follow_clients(&self.controller);
        }
    }

    /// Отказать может только замена проекта: тогда в окне всё по-прежнему.
    fn apply_save_event(&mut self, event: SaveEvent) -> Result<(), Refusal> {
        // Текст готовим до переноса полей: он зависит от пути и числа недоступных источников.
        let text = notices::save_event_text(&event);
        // Часть событий меняет документ целиком.
        match event {
            // Прочитанный файл заменяет документ: он уже проверен целиком.
            SaveEvent::ProjectOpened {
                path,
                place,
                document,
                identity,
                view,
                written_at,
                lost,
                parting,
            } => {
                let opened_from = path.clone();
                let file = ProjectFile {
                    path,
                    place,
                    document: *document,
                    identity,
                    view,
                    written_at,
                    lost,
                };
                self.replace_project(Next::File(Box::new(file)), parting)?;
                let rescued = self.controller.home().rescued_from();
                let former = rescued.as_ref().and_then(KeptCopy::former);
                let name = picker::project_name_from_path(former.unwrap_or(&opened_from));
                if rescued.is_none() {
                    // Копия — не место для проекта: среди недавних её не держат.
                    self.workspace.remember_project(&opened_from);
                }
                self.physics.is_other_document = true;
                // Шапка показывает имя открытого файла, а не прежнее название.
                self.state.set_project_name(name);
                let missing = title_actions::missing_fonts(self.controller.document());
                let fonts = notices::missing_fonts_text(&missing);
                let unreadable = effect_checks::missing_effects(self.controller.document());
                let effects = notices::missing_effects_text(&unreadable);
                let elsewhere = match self.controller.home().trouble() {
                    Some(FileTrouble::OpenElsewhere) => Some(notices::OPEN_ELSEWHERE_TITLE),
                    Some(FileTrouble::LockUnreadable) => Some(notices::LOCK_UNREADABLE_TITLE),
                    Some(FileTrouble::ChangedOutside { .. }) | None => None,
                };
                let rescued = rescued.map(|_| notices::RESCUED_HINT);
                let news = elsewhere.into_iter().chain(rescued).map(str::to_owned);
                let losses: Vec<_> = news.chain(fonts).chain(effects).collect();
                if !losses.is_empty() {
                    // Строка сообщений одна: о чужом окне, спасённой работе, потерянных файлах, шрифтах и эффектах она
                    // говорит сразу.
                    let opened = text.unwrap_or_default();
                    let opened = opened.trim_end_matches('.');
                    self.state.notify(format!("{opened}. {}", losses.join(" ")));
                    return Ok(());
                }
            }
            // Новый проект тоже заменяет документ: файла у него нет.
            SaveEvent::ProjectCreated { document, parting } => {
                // Документ появляется с настройками по умолчанию.
                self.replace_project(Next::New(document), parting)?;
                // У нового проекта имени файла нет: возвращаем название по умолчанию.
                self.state
                    .set_project_name(self.config.copy.project_name.clone());
            }
            // Успешная запись могла сохранить проект под новым именем файла.
            SaveEvent::Saved { path, .. } => {
                self.workspace.remember_project(&path);
                // Шапка следует за именем файла: так проект не выглядит безымянным после Save As.
                self.state
                    .set_project_name(picker::project_name_from_path(&path));
            }
            SaveEvent::VersionKept { copy } => {
                if let Some(text) = text {
                    // Путь бывает длиннее самой полосы.
                    let path = copy.display().to_string();
                    self.state.notify_with(text, path);
                }
                return Ok(());
            }
            // Остальные события документ не меняют.
            _ => {}
        }
        // Показываем итог, если о нём есть что сказать.
        if let Some(text) = text {
            // Служебная полоса объясняет итог работы с файлом.
            self.state.notify(text);
        }
        Ok(())
    }

    // Применяем события файла, собранные обработчиками кадра.
    fn flush_save_events(&mut self) {
        // Забираем буфер событий у приложения.
        let mut events = core::mem::take(&mut self.save_events);
        // Применяем события: документ мог быть заменён целиком.
        self.apply_save_events(&mut events);
        // Пустой буфер возвращается приложению.
        self.save_events = events;
    }

    // Применяем намерения панели таймлайна: документ и настройки рабочего пространства.
    //
    // Панель не решает, кто владелец настройки: она называет вид намерения, а маршрут
    // к владельцу выбирает слой приложения. Документ по-прежнему меняет только контроллер.
    fn apply_timeline_actions(
        &mut self,
        // Намерения, собранные панелью за кадр.
        actions: Vec<timeline::TimelineAction>,
        // Контекст окна: настройки рабочего пространства применяются к нему.
        context: &egui::Context,
    ) {
        // Разбираем намерения по владельцу, сохраняя порядок кадра.
        for action in actions {
            // Разбираем вид намерения.
            match action {
                // Документальная команда применяется сразу, чтобы не обогнать соседний transport seek.
                timeline::TimelineAction::Document(action) => self.apply_actions(vec![action]),
                // Линейка и preview используют один маршрут к единственному PlayerState.
                timeline::TimelineAction::Transport(action) => self.apply_transport_action(action),
                // Намерение над рабочим пространством уходит владельцу настроек окна.
                timeline::TimelineAction::Editor(request) => {
                    self.invoke_editor_action(request, context)
                }
                timeline::TimelineAction::BalanceSound(target) => self.balance_sound(target),
                timeline::TimelineAction::StopBalancingSound => self.stop_balance(),
                timeline::TimelineAction::OpenCompoundClip(clip) => self.open_compound_clip(clip),
                timeline::TimelineAction::OpenSequence(sequence) => self.open_sequence(sequence),
                timeline::TimelineAction::Track(request) => self.follow_track_request(request),
                timeline::TimelineAction::Creative(drop) => self.apply_creative_drop(drop),
                timeline::TimelineAction::Workspace(action) => {
                    self.apply_workspace_action(action, context);
                }
            }
        }
    }

    pub(super) fn apply_command(&mut self, command: EditorCommand) {
        drop(self.carry_out(command));
    }

    /// Выполняет команду человека и отдаёт, что из неё вышло. `None` — отказ, и причина уже на экране.
    pub(super) fn carry_out(&mut self, command: EditorCommand) -> Option<CommandOutcome> {
        let command = self.shared_by_captions(command);
        self.carry_out_at(self.controller.seat(), command)
    }

    /// То же в месте, откуда о правке просили: пока служба отвечала, могли открыть другое.
    pub(super) fn carry_out_at(
        &mut self,
        seat: Seat,
        command: EditorCommand,
    ) -> Option<CommandOutcome> {
        // Выбрать могли в этом же кадре: запоминают, что именно, пока правка ничего не сдвинула.
        self.settle_choice();
        let placed = self.state.take_placed();
        let done = self.controller.apply_at(seat, command);
        let done = self.follow_outcome(done);
        if let Some(placed) = placed.filter(|_| done.is_some()) {
            self.state.choose_placed(placed);
        }
        done
    }

    /// То же, когда важно, поменялось ли что-нибудь. `None` — отказ или всё и так было как просили.
    pub(super) fn changed_by(&mut self, command: EditorCommand) -> Option<CommandOutcome> {
        let done = self.carry_out(command);
        done.filter(|done| !done.is_unchanged())
    }

    /// Дописывает правку, сделанную в месте `seat` к версии `since`.
    pub(super) fn complete_command(
        &mut self,
        since: DocumentRevision,
        seat: Seat,
        command: EditorCommand,
    ) -> Option<CommandOutcome> {
        let done = self.controller.complete(since, seat, command);
        self.follow_outcome(done)
    }

    /// Доводит итог правки до окна: выделение, подпись, причина отказа.
    pub(super) fn follow_outcome(
        &mut self,
        done: Result<CommandOutcome, Refused>,
    ) -> Option<CommandOutcome> {
        match done {
            Ok(outcome) => {
                self.follow_landed_offer(&outcome);
                self.follow_change(outcome.change());
                Some(outcome)
            }
            Err(error) => {
                #[cfg(test)]
                self.note_refusal(&error);
                self.state.notify(notices::refused_text(&error));
                None
            }
        }
    }

    /// Причина отказа кодом, каким её услышала бы программа: окно говорит человеку только слова, а сравнивать пути надо по
    /// причине.
    #[cfg(test)]
    fn note_refusal(&mut self, refused: &Refused) {
        let refusal = match refused {
            Refused::ByKernel(refusal) => (**refusal).clone(),
            Refused::ByDocument(error) => {
                let sent = operations::record(&[]);
                protocol::Refusal::from(operations::PackageFault::from(error.clone()).of(&sent))
            }
            Refused::Conflict(_) => protocol::Refusal::new(protocol::RefusalCode::Conflict),
        };
        self.last_refusal = refusal.reason.map(String::from);
    }

    /// Показывает, что сделали без окна другие клиенты. Выделение человека остаётся, если выделенное ещё живо.
    fn follow_others(&mut self) {
        if self.controller.catch_up() {
            self.resync_selection();
            self.resync_marker();
            self.sync_playback_plan();
        }
        self.save.look_for_lost(self.controller.stored_document());
    }

    /// Жест кончился отказом ядра: на экране подтверждённый документ, а не то, что вела рука.
    fn lose_hand(&mut self, refusal: &Refusal) {
        self.lose_gesture();
        self.state.notify(notices::core_refusal_text(refusal));
    }

    /// Документ вернулся к тому, каким был до жеста. Выделенного клипа или точки в нём может и не быть.
    fn lose_gesture(&mut self) {
        self.end_choice_of_gesture();
        self.resync_selection();
    }

    fn begin_gesture(&mut self) -> Result<(), Refusal> {
        self.controller.begin_gesture()?;
        // Выбирают нажатием, а жест просят открыть уже после него: выбранное в этом кадре выбрал он.
        self.turn_before_gesture = self.state.turn_at_frame_start();
        Ok(())
    }

    // Применяем действия панелей к документу и объясняем результат в интерфейсе.
    fn apply_actions(&mut self, actions: Vec<EditorAction>) {
        // Действия идут в том порядке, в котором их собрала панель за кадр.
        for action in actions {
            // Разбираем вид действия: правка документа или управление историей и жестом.
            match action {
                // Команда монтажа меняет документ.
                EditorAction::Command(command) => self.apply_command(command),
                EditorAction::Preview(command) => {
                    let shown = self.controller.preview(self.shared_by_captions(command));
                    drop(self.follow_outcome(shown));
                }
                EditorAction::PreviewNothing => {
                    if let Err(error) = self.controller.preview_nothing() {
                        self.state.notify(notices::refused_text(&error));
                    }
                }
                // Нажатие открывает жест: дальше документ меняется живым предпросмотром.
                EditorAction::BeginGesture => {
                    // Ползунок или клип взяли при открытой обрезке: она заканчивается первой.
                    if self.state.canvas.crop_subject().is_some()
                        && self.controller.gesture_active()
                    {
                        self.apply_actions(vec![EditorAction::CommitGesture]);
                    }
                    match self.begin_gesture() {
                        Ok(()) => self.feel_hand(),
                        // Второй жест поверх открытого — ошибка связи панели и контроллера.
                        Err(error) => self.state.notify(notices::core_refusal_text(&error)),
                    }
                }
                EditorAction::FinishTyping => self.controller.finish_typing(),
                // Отпускание подтверждает жест: история получает одну запись.
                EditorAction::CommitGesture => {
                    // Отпустили руку, которую записывали: в историю пойдут готовые ключи.
                    if self.finish_take() {
                        continue;
                    }
                    self.state.recording.release_knob();
                    // Crop mode больше не имеет открытой transaction после любого commit пути.
                    self.state.canvas.finish_crop_mode();
                    self.state.mask_tool.finish_gesture();
                    self.state.color_hand.release();
                    match self.controller.commit_gesture() {
                        Err(refusal) => self.lose_hand(&refusal),
                        // Подтверждённый жест сообщает, что именно он изменил.
                        Ok(GestureOutcome::Committed(done)) => {
                            self.follow_landed_offer(&done);
                            self.follow_change(done.change());
                        }
                        // Жест без движения ничего не меняет: взятое им и выбрано. А то, что он показал и сам же убрал, — нет.
                        Ok(GestureOutcome::NothingChanged) => {
                            if !self.is_there(self.state.last_choice()) {
                                self.lose_gesture();
                            }
                        }
                        // Сигнал устарел: жест закрыт раньше.
                        Ok(GestureOutcome::AlreadyClosed) => {}
                        // Пока рука держала, чужая правка убрала то, что она правила.
                        Ok(GestureOutcome::Lost(cause)) => {
                            self.lose_gesture();
                            self.state.notify(notices::command_error_text(&cause));
                        }
                        // Подтверждение не отменяет жест: эта ветка недостижима, но описана честно.
                        Ok(GestureOutcome::Cancelled) => self.lose_gesture(),
                    }
                }
                // Отмена возвращает документ к состоянию до начала жеста.
                EditorAction::CancelGesture => {
                    self.drop_take();
                    self.state.recording.release_knob();
                    // Escape и Cancel должны убрать stale pointer snapshot до следующего кадра.
                    self.state.canvas.finish_crop_mode();
                    self.state.mask_tool.finish_gesture();
                    self.state.color_hand.release();
                    match self.controller.cancel_gesture() {
                        Err(refusal) => self.lose_hand(&refusal),
                        Ok(GestureOutcome::Cancelled) => self.lose_gesture(),
                        // Отменять было нечего: документ и история остались прежними.
                        Ok(GestureOutcome::NothingChanged | GestureOutcome::AlreadyClosed) => {}
                        // Отмена жест не подтверждает и поверх чужого не кладёт: ветки недостижимы, но описаны честно.
                        Ok(GestureOutcome::Committed(done)) => self.follow_change(done.change()),
                        Ok(GestureOutcome::Lost(_)) => self.lose_gesture(),
                    }
                }
                // Отмена последней правки идёт тем же путём, что и правки.
                // Отмена могла бы убрать прямо из-под записи монтаж, под который говорят.
                EditorAction::Undo | EditorAction::Redo if self.voice.is_some() => {
                    self.state.notify(notices::RECORDING_FIRST);
                }
                EditorAction::Undo => {
                    if self.controller.can_undo() {
                        self.stop_balance_for_redo();
                    }
                    self.step_through_history(WindowController::undo, notices::undo_notice)
                }
                // Повтор отменённой правки.
                EditorAction::Redo => {
                    self.step_through_history(WindowController::redo, notices::redo_notice);
                    if self.controller.can_redo() {
                        self.stop_balance_for_redo();
                    }
                }
            }
            // Apply внутри жеста и Cancel rollback — полноценные переходы документа.
            // Сверяем смысл сразу, чтобы следующий intent не оживил старый plan.
            self.sync_playback_plan();
        }
    }

    // Прокачиваем медиасервис: часы, актуальность документа и применение свежих событий.
    fn pump_media(&mut self, ui: &egui::Ui) {
        // Часы окна двигают сроки ответов: настоящий исполнитель пользуется своими, мок — этими.
        self.media_clock = MediaClock::from_secs(ui.input(|input| input.time));
        // Начинаем разбор файлов, до которых дошла очередь: длинный список идёт порциями.
        self.start_queued_probes();
        // Забираем буфер событий у приложения: так обработка событий не спорит с заимствованием.
        let mut events = core::mem::take(&mut self.media_events);
        // Прошлый кадр полностью разобрал свои события.
        events.clear();
        // Служба добавляет только те события, которые относятся к текущему документу.
        self.media.pump_into(self.media_clock, &mut events);
        // Разбираем события по одному, отдавая кадры адаптеру представления сразу.
        for event in events.drain(..) {
            // События разбора могут закрыть строку импорта и добавить источник командой.
            if self.follow_import_event(&event) {
                continue;
            }
            // Применяем событие к интерфейсу.
            self.follow_media_event(ui.ctx(), event);
        }
        // Пустой буфер возвращается приложению: следующему кадру не нужна новая память.
        self.media_events = events;
        // Пока очередь импорта работает, просим следующий кадр: ответы приходят только с кадрами.
        if self.imports.has_work() {
            // Без этого очередь встала бы, ожидая кадр, которого не будет.
            ui.ctx().request_repaint();
        }
    }

    // Начинаем разбор файлов, до которых дошла очередь импорта.
    //
    // Порция ограничена: длинный список не занимает очередь медиасервиса целиком и не
    // останавливает кадр. Идентификатор запроса выдаёт служба, поэтому строка очереди узнаёт
    // свой запрос отсюда, а не приносит его сама.
    fn start_queued_probes(&mut self) {
        // Пары «строка, путь» для отправки: буфер переиспользуется между кадрами.
        let mut batch = core::mem::take(&mut self.probe_batch);
        // Набираем порцию ожидающих файлов.
        import_flow::next_probe_batch(&mut self.imports, &mut batch);
        // Отправляем каждый файл на разбор.
        for (import, path) in batch.iter() {
            // Разбор идёт по пути: источника в документе ещё нет.
            match self.media.submit(
                MediaIntent::AnalyzeSource { path: path.clone() },
                self.media_clock,
            ) {
                // Запрос принят: строка помнит его для отмены и сопоставления ответа.
                Ok(request) => self.imports.mark_probing(*import, request),
                // Очередь службы заполнена или раздел недоступен: файл вернётся в очередь
                // следующим кадром, а причина попадёт в служебную полосу.
                Err(error) => self.state.notify(notices::media_submit_text(error)),
            }
        }
        // Возвращаем буфер приложению.
        self.probe_batch = batch;
    }

    // Применяем событие медиасервиса к очереди импорта.
    //
    // Успешный разбор закрывает строку и добавляет источник документа командой: расширение
    // файла не выдаётся за кодек, а имя — за длительность, потому что и вид, и длительность
    // называет разбор. Отказ оставляет строку с причиной и предложением повторить.
    // `true` — событие было про импорт и уже объяснено.
    fn follow_import_event(&mut self, event: &MediaEvent) -> bool {
        // Переводим событие на язык импорта: чужие события к нему не относятся.
        let Some(outcome) = import_flow::outcome_of_event(&self.imports, event) else {
            // Событие не про импорт: его разберут другие потребители.
            return false;
        };
        // Разбираем итог разбора.
        match outcome {
            // Разбор подтвердил материал: файл становится источником документа.
            import_flow::ImportOutcome::Ready {
                import,
                report,
                path,
            } => {
                let spec = report.into_source(&path);
                // Добавляем источник командой: документ меняется только через контроллер.
                // Файл разобрался сам по себе: если в это время тянут клип или обрезают кадр, Escape
                // вернёт только сделанное рукой, а файл останется.
                let command = EditorCommand::AddMediaSource { spec };
                let seat = self.controller.seat();
                match self.controller.apply_beside_gesture(seat, command) {
                    // Источник появился в документе: строку импорта можно закрывать.
                    Ok(outcome) => {
                        // Строка больше не нужна: файл живёт как источник документа.
                        self.imports.remove(import);
                        // Выделение библиотеки переводится на новый источник.
                        if let DocumentChange::MediaSourceAdded { media } = outcome.change() {
                            // Выбрана была строка импорта — теперь выбран её материал: удалить или перетащить
                            // его можно без лишнего клика.
                            let row = CardKey::Import(import);
                            self.state.card_became(row, CardKey::Source(*media));
                        }
                        // Обновляем признак сохранности и служебную полосу.
                        self.follow_change(outcome.change());
                        // Непрочитанные файлы остаются строками очереди: их причину не затираем.
                        if self.imports.jobs().is_empty() {
                            self.state.notify(notices::IMPORT_FINISHED);
                        }
                    }
                    // Источник не добавился: строка возвращается в очередь, а причина видна словами.
                    Err(error) => {
                        // Возвращаем файл в очередь: разбор уже закрыт службой, повторить можно.
                        // `false` значит, что строки уже нет (её убрал пользователь) или она не
                        // в разборе: возвращать нечего, и это не ошибка, поэтому причина не нужна.
                        let _row_was_requeued = self.imports.requeue_after_probe(import);
                        // Объясняем отказ в служебной полосе.
                        self.state.notify(notices::refused_text(&error));
                    }
                }
            }
            // Разбор отказал: причина остаётся у карточки, повтор доступен.
            import_flow::ImportOutcome::Failed { import, reason } => {
                // Помечаем строку отказавшей: карточка покажет причину и кнопку повтора.
                self.imports.mark_failed(import, reason);
                // Объясняем отказ словами и называем файл: в пачке он может быть не один.
                let file = self.imports.get(import).map(|job| job.name().to_owned());
                self.state.notify(notices::import_failure_notice(
                    file.as_deref().unwrap_or_default(),
                    reason,
                ));
            }
            // Разбор отменён: строка уходит из очереди.
            import_flow::ImportOutcome::Cancelled { import } => {
                // Строка закрывается: файл в библиотеке больше не показан.
                self.imports.remove(import);
                // Выделение библиотеки проверяется: строка могла быть выбрана.
                self.resync_library_selection();
            }
        }
        true
    }

    // Применяем намерения библиотеки: импорт, удаление источника и работа с очередью.
    fn apply_library_actions(&mut self, actions: Vec<LibraryAction>) {
        // Намерения идут в том порядке, в котором их собрала панель за кадр.
        for action in actions {
            // Разбираем намерение по видам.
            match action {
                // Ввоз файлов: диалог выбора открывает приложение, а не панель.
                LibraryAction::ImportFiles => self.ask_for_file(FilePurpose::ImportMedia),
                LibraryAction::ImportDrawing => self.ask_for_file(FilePurpose::ImportDrawing),
                LibraryAction::PlaceTemplate(key) => {
                    self.place_template(key, self.edit_point());
                }
                LibraryAction::RenameTemplate { key, name } => self.rename_template(key, name),
                LibraryAction::RemoveTemplate(key) => self.remove_template(key),
                LibraryAction::OpenTemplateFolder => self.open_template_folder(),
                LibraryAction::PlaceDrawing(compound) => {
                    self.create_text(CreativeEntry::Drawing(compound), self.edit_point());
                }
                // Удаление источника идёт командой владельца документа по политике удаления.
                LibraryAction::DeleteSource { media } => {
                    // Политика удаления — одно место решения: команда несёт её с собой.
                    let command = EditorCommand::RemoveMediaSource {
                        // Источник, который убирают из библиотеки.
                        media,
                        // Действующая политика: занятый источник отклоняется с причиной.
                        policy: MediaRemovalPolicy::default(),
                    };
                    if self.carry_out(command).is_some() {
                        // Адрес ушедшего источника больше не выделен.
                        self.resync_library_selection();
                    }
                }
                LibraryAction::DeleteCompound { compound } => {
                    let remove = CompoundEdit::Remove { compound };
                    self.apply_actions(vec![EditorAction::Command(EditorCommand::Compound(
                        remove,
                    ))]);
                    self.resync_library_selection();
                }
                LibraryAction::CreateChart { kind, table } => {
                    let at = self.edit_point();
                    match table {
                        Some(_) => self.create_chart_of(table, kind, at),
                        None => self.create_chart(kind, at),
                    };
                }
                LibraryAction::PlaceInstrument(kind) => {
                    self.place_instrument(kind, self.edit_point(), None);
                }
                LibraryAction::CreateCounter => {
                    self.create_counter(self.edit_point());
                }
                LibraryAction::OpenTable(table) => self.open_table(table),
                LibraryAction::RelinkTable(table) => {
                    self.ask_for_file(FilePurpose::RelinkTable(table));
                }
                LibraryAction::DeleteTable(table) => {
                    let remove = EditorCommand::EditTable(TableEdit::Remove(table));
                    self.apply_actions(vec![EditorAction::Command(remove)]);
                    self.resync_library_selection();
                }
                LibraryAction::OpenCompound { compound } => self.open_library_compound(compound),
                LibraryAction::SetSourceColor(ColorChoice { sources, color }) => {
                    let set = EditorCommand::SetSourceColor { sources, color };
                    self.apply_actions(vec![EditorAction::Command(set)]);
                }
                LibraryAction::SetProxyWish { media, wish } => self.set_proxy_wish(media, wish),
                // Relink uses the same desktop file picker as import, then a document command.
                LibraryAction::RelinkSource { media } => {
                    self.ask_for_file(FilePurpose::RelinkMedia(media))
                }
                // Повтор разбора возвращает отказавшую строку в очередь.
                LibraryAction::RetryImport { import } => {
                    // Очередь сама решит, можно ли повторять именно эту строку.
                    if !self.imports.retry(import) {
                        // Повторять нечего: строка уже закрыта или ещё не начиналась.
                        self.state.notify(notices::IMPORT_RETRY_UNAVAILABLE);
                    }
                }
                // Отмена разбора просит исполнителя прекратить работу.
                LibraryAction::CancelImport { import } => {
                    // Отменять можно только строку, которая ждёт ответа.
                    match self.imports.get(import).and_then(|job| job.request()) {
                        // Запрос есть: просим службу отменить именно его.
                        Some(request) => {
                            // Отмена запрошена: подтверждение придёт событием.
                            match self.media.cancel(request, self.media_clock) {
                                // Строка закроется подтверждением от исполнителя.
                                Ok(()) => self.state.notify(notices::IMPORT_CANCEL_REQUESTED),
                                // Запрос уже закрыт: строка уходит из очереди без подтверждения.
                                Err(_) => {
                                    // Убираем строку: разбор уже закончился.
                                    self.imports.remove(import);
                                }
                            }
                        }
                        // Запрос ещё не подан: строка просто уходит из очереди.
                        None => {
                            // Убираем строку: разбор даже не начинался.
                            self.imports.remove(import);
                        }
                    }
                    // Выделение библиотеки проверяется: строка могла быть выбрана.
                    self.resync_library_selection();
                }
                // Три текстовых provider entries создают разные document-owned виды текста.
                LibraryAction::PlaceSource { material, edit } => {
                    self.place_material(material, edit)
                }
                LibraryAction::CreateTitle => self.create_title(),
                LibraryAction::CreateShape(kind) => self.create_shape(kind),
                LibraryAction::CreateParticles(preset) => self.create_particles(preset),
                LibraryAction::CreateWorldPiece(piece) => self.create_world_piece(piece),
                LibraryAction::CreateStyledTitle(style) => self.create_styled_title(style),
                LibraryAction::CreateSubtitle => self.create_subtitle(),
                LibraryAction::Transcript(action) => self.apply_transcript_action(action),
                LibraryAction::PickLutFile => self.add_lut_to_selection(),
                LibraryAction::AddLut { table } => self.add_library_lut(table),
                // Effect provider передаёт typed params; target и lock повторно проверяет модель.
                LibraryAction::AddEffectLayer { entry } => self.add_layer_at_playhead(entry),
                LibraryAction::AddClipEffect { effect } => self.add_library_effect(effect),
                LibraryAction::OpenEffectFolder(folder) => self.open_effect_folder(folder),
                LibraryAction::PreviewEffect { entry } => self.hovered_tile = Some(entry),
                LibraryAction::ToggleFavorite { effect } => self.toggle_favorite_effect(effect),
                LibraryAction::UseEffect { effect, action } => {
                    self.apply_effect_action(EffectSubject::Library(effect), action)
                }
                LibraryAction::CheckEffectAgain { folder } => self.check_own_effect_again(&folder),
                // Transition provider не угадывает boundary: Project выводит его по selected IDs.
                LibraryAction::AddTransition { effect } => self.add_library_transition(effect),
            }
        }
    }

    // Принимаем файлы, брошенные в окно снаружи.
    //
    // Внешний перенос приносит путь файла так же, как системный диалог: дальше он идёт
    // обычным путём импорта — очередь, разбор, источник документа. Поэтому у внешнего переноса
    // нет отдельной ветки правки документа, только другой источник путей.
    fn follow_dropped_files(&mut self, ui: &egui::Ui) {
        let files: Vec<std::path::PathBuf> = ui.input(|input| {
            let dropped = input.raw.dropped_files.iter();
            dropped.map(|file| file.path().to_owned()).collect()
        });
        if !files.is_empty() {
            self.import_files(&files);
        }
    }

    // Сообщаем словами, что часть путей не импортирована: иначе файл выглядел бы потерянным.
    fn report_rejected_paths(&mut self, rejected: usize) {
        if rejected > 0 {
            self.state
                .notify(notices::import_invalid_path_notice(rejected));
        }
    }

    // Ставим файлы в очередь импорта и сообщаем об этом словами. Отдаём строку последнего.
    fn enqueue_imports(&mut self, paths: &[MediaPath]) -> Option<ImportId> {
        // Идентификаторы принятых строк: повторный выбор файла их не создаёт.
        let mut added = Vec::new();
        // Источники документа берутся на чтение: по ним видно, что файл уже ввезён.
        let known: Vec<MediaPath> = self
            .controller
            .document()
            .media_sources()
            .iter()
            .filter_map(|source| source.asset_path())
            // Сохранённый путь, который не разбирается, не может совпасть ни с каким новым
            // файлом, поэтому для проверки «уже в проекте» его пропуск корректен и не теряет данных.
            .filter_map(|path| MediaPath::new(path).ok())
            .collect();
        // Очередь принимает файлы: повторный выбор того же файла вторую строку не создаёт.
        self.imports
            .enqueue(paths.iter(), |path| known.contains(path), &mut added);
        // О принятых файлах сообщаем словами: иначе выбор выглядел бы потерянным.
        if !added.is_empty() {
            // Подпись называет число принятых файлов.
            self.state
                .notify(notices::import_queued_notice(added.len()));
        }
        // Слова для отклонённых файлов: они уже в проекте или уже разбираются.
        let skipped = paths.len().saturating_sub(added.len());
        // Разбираем два случая: все приняты или часть отброшена.
        if added.is_empty() && skipped > 0 {
            // Ничего не приняли: объясняем, почему очередь не изменилась.
            self.state.notify(notices::IMPORT_ALREADY_KNOWN);
        }
        added.last().copied()
    }

    // Снимаем выделение библиотеки с карточек, которых больше нет.
    //
    // Проверка идёт по живому документу и очереди импорта: отмена импорта, удаление источника
    // и Undo меняют состав карточек, а выделение адресовано значением.
    fn resync_library_selection(&mut self) {
        // Читаем живые адреса: источник документа или строка очереди.
        let document = self.controller.document();
        // Проверяем выбранную карточку по владельцам её адреса.
        self.state.library.retain_card(|key| match key {
            // Источник документа жив, пока он есть в реестре.
            CardKey::Source(media) => document.media_source(media).is_some(),
            CardKey::Compound(compound) => document.compound(compound).is_some(),
            CardKey::Table(table) => document.tables().get(table).is_some(),
            // Строка импорта жива, пока она стоит в очереди.
            CardKey::Import(id) => self.imports.get(id).is_some(),
        });
    }

    // Применяем события media service: каждый request приходит только к своему owner.
    fn follow_media_event(&mut self, context: &egui::Context, event: MediaEvent) {
        // Готовый кадр проходит app-owned gate библиотеки или preview по request identifier.
        match event {
            // Берём владение пикселями: их получит ровно один presentation owner.
            MediaEvent::FrameReady { request, frame, .. } => {
                // Каждый владелец узнаёт свой запрос; кадр без владельца показывать негде.
                if let Some(frame) = self.follow_library_frame(context, request, frame) {
                    self.follow_filmstrip_frame(context, request, frame);
                }
            }
            // Peaks waveform принадлежат только ожидающей audio-карточке.
            MediaEvent::WaveformReady {
                request,
                media,
                waveform,
            } => {
                // Library flow проверяет owner, source liveness, kind и media payload.
                // Результат `false` значит «этот request библиотека уже закрыла или не владеет им»
                // (поздний/дублированный ответ): другого владельца у waveform нет, показывать нечего.
                let _library_took_waveform = self.follow_library_waveform(request, media, waveform);
            }
            MediaEvent::BandsHeard {
                request,
                media,
                bands,
            } => self.follow_bands(request, media, bands),
            // Отказ библиотеки закрывает только её pending request и становится состоянием карточки.
            MediaEvent::Failed { request, error } => {
                // Библиотека уже показывает честный terminal результат; preview этот request не владеет.
                if self.follow_library_terminal(request) || self.follow_filmstrip_failure(request) {
                    return;
                }
                // Глобальное объяснение ошибки полезно и для preview, и для остальных consumers.
                if let Some(text) =
                    notices::media_event_text(&MediaEvent::Failed { request, error })
                {
                    // Причина остаётся в заметке интерфейса, а surface показывает состояние.
                    self.state.notify(text);
                }
                // Явно используем признак: отсутствие preview owner не является ошибкой обработки.
            }
            // Отмена закрывает library request без ложного generic notice.
            MediaEvent::Cancelled { request, .. } if self.follow_library_terminal(request) => {}
            // Остальные события не относятся к поверхностям, но могут иметь системную заметку.
            other => {
                // Готовые данные и фоновый прогресс молчат, заметные отказы уже разобраны выше.
                if let Some(text) = notices::media_event_text(&other) {
                    // Объясняем итог в служебной полосе.
                    self.state.notify(text);
                }
            }
        }
    }

    // Открыт ли жест владельца документа: панель сверяет с этим свой жест.
    fn gesture_status(&self) -> timeline::DocumentGesture {
        // Жест открывается панелью и закрывается владельцем документа.
        if self.controller.gesture_active() {
            // Транзакция жива: команды входят в неё.
            timeline::DocumentGesture::Open
        } else {
            // Транзакции нет: панель обязана закончить свой жест.
            timeline::DocumentGesture::Idle
        }
    }

    // Доступность кнопок истории: её решает владелец документа.
    fn history_buttons(&self) -> timeline::HistoryButtons {
        // Открытый жест закрывает историю: записи ещё нет, отменять нечего.
        let gesture_open = self.controller.gesture_active();
        // Панель получает готовые признаки вместе с причиной недоступности.
        timeline::HistoryButtons {
            // Отмена доступна, когда есть запись и нет открытого жеста.
            undo: history_availability(
                self.controller.can_undo(),
                gesture_open,
                notices::UNDO_EMPTY_REASON,
            ),
            // Повтор доступен по тому же правилу.
            redo: history_availability(
                self.controller.can_redo(),
                gesture_open,
                notices::REDO_EMPTY_REASON,
            ),
        }
    }

    // Читаем общий ввод кадра, важный для жеста: Escape отменяет редактирование.
    fn follow_gesture_input(&mut self, ui: &egui::Ui) {
        // Протяжка ползунка внутри самого меню важнее: Escape возвращает значение, а не меню.
        let is_dragging =
            self.controller.gesture_active() && ui.input(|input| input.pointer.any_down());
        let is_menu_first = egui::Popup::is_any_open(ui.ctx()) && !is_dragging;
        // TextEdit, modal и popup имеют приоритет над Escape жеста: иначе закрытый диалог
        // одновременно отменил бы скрытую правку под ним.
        if self.modal_blocks_editor_input() || ui.ctx().egui_wants_keyboard_input() || is_menu_first
        {
            return;
        }
        // Без открытого жеста Escape принадлежит другим слоям интерфейса (шаг 19).
        if !self.controller.gesture_active() {
            if self.stop_voice_by_escape(ui) {
                return;
            }
            self.follow_track_keys(ui);
            self.follow_mask_keys(ui);
            self.follow_pin_keys(ui);
            self.follow_hand_keys(ui);
            return;
        }
        // Enter принимает обрезку, как кнопка Apply.
        if self.state.canvas.crop_subject().is_some()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
        {
            self.apply_actions(vec![EditorAction::CommitGesture]);
            return;
        }
        // Escape возвращает документ к состоянию до начала жеста и не оставляет записи истории.
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            // Гасим перетаскивание: после отмены дальнейшее движение мыши не меняет документ.
            ui.ctx().stop_dragging();
            // Отменяем жест тем же маршрутом, что и кнопка отмены.
            self.apply_actions(vec![EditorAction::CancelGesture]);
        }
    }

    // Закрываем жест, который панель не подтвердила: подтверждение важнее зависшего предпросмотра.
    fn close_orphan_gesture(&mut self, ui: &egui::Ui) {
        // Закрывать нечего, если жест уже подтверждён или отменён панелью.
        if !self.controller.gesture_active() {
            // Панель распорядилась жестом сама.
            return;
        }
        // Crop — явная многокадровая transaction: её завершает только Apply, Cancel или Escape.
        if self.state.canvas.mode() == crate::state::canvas::CanvasMode::Crop {
            return;
        }
        // Окно потеряло фокус: отпускание кнопки мыши могло не дойти до панели.
        // Мышь отпущена: подтверждения не было, значит объект жеста мог исчезнуть из кадра.
        let (window_lost_focus, pointer_released) =
            ui.input(|input| (!input.focused, !input.pointer.any_down()));
        // Разбираем оба случая одним подтверждением: значение, до которого довели, остаётся.
        if window_lost_focus || pointer_released {
            // Подтверждаем жест: пользователь не теряет результат перетаскивания.
            self.apply_actions(vec![EditorAction::CommitGesture]);
        }
    }

    // Снимаем выделение с объектов, которых больше нет в документе.
    fn resync_selection(&mut self) {
        self.follow_sequence();
        self.resync_object();
        // Читаем документ: он решает, какие идентификаторы ещё существуют.
        let document = self.controller.document();
        // Оставляем в выделении только живые клипы: отменённое удаление и разрез меняют состав. Монтаж обходят один раз: выделяют и
        // тысячи клипов.
        let selection = self.state.selection();
        let every = document.tracks().iter().flat_map(|track| track.clips());
        let alive: HashSet<_> = every
            .map(|clip| clip.id())
            .filter(|clip| selection.contains(*clip))
            .collect();
        self.state.retain_selection(|clip| alive.contains(&clip));
        self.state.retain_transition(|transition| {
            let mut alive = document.transitions().iter();
            alive.any(|existing| existing.id() == transition)
        });
        self.settle_choice();
    }

    // Снимаем выбор с маркера, которого больше нет в документе.
    fn resync_marker(&mut self) {
        // Читаем документ: он решает, какие маркеры ещё стоят на линейке.
        let document = self.controller.document();
        // В документе маркеры отсортированы по времени: поиск идёт по идентификатору.
        let markers = document.markers();
        // Оставляем в выборе только живой маркер: отмена правки могла вернуть прежний состав.
        self.state
            .marker
            .retain(|marker| markers.iter().any(|existing| existing.id() == marker));
    }

    /// Выполняет то, о чём просили на ходу `asked`: служба ответила только сейчас. Человек с тех пор выбрал другое — созданное ложится в
    /// проект, а выбор и открытые инструменты остаются при нём.
    pub(super) fn answering<Done>(
        &mut self,
        asked: ChoiceTurn,
        make: impl FnOnce(&mut Self) -> Done,
    ) -> Done {
        let late = Some(asked).filter(|asked| *asked != self.state.choice_turn());
        let outer = std::mem::replace(&mut self.late_answer_to, late);
        let done = make(self);
        self.late_answer_to = outer;
        done
    }

    pub(super) const fn answers_late(&self) -> bool {
        self.late_answer_to.is_some()
    }

    /// Ход выбора, на котором просят сейчас. Просьба, которая выросла из запоздалого ответа, опоздала вместе с ним.
    pub(super) fn turn_of_request(&self) -> ChoiceTurn {
        self.late_answer_to
            .unwrap_or_else(|| self.state.choice_turn())
    }

    // Реагируем на изменение документа: выделение — состояние интерфейса, а не документа.
    fn follow_change(&mut self, change: &DocumentChange) {
        if let DocumentChange::Group(parts) = change {
            // Группа применяется целиком: реагируем на каждую часть по порядку, каждая обновляет интерфейс по своим правилам.
            for part in parts {
                self.follow_change(part);
            }
        } else if !self.answers_late() {
            self.show_created(change);
        }
        self.keep_up_with(change);
    }

    /// Созданное сразу выбрано или открыто.
    fn show_created(&mut self, change: &DocumentChange) {
        // Разбираем описание изменения по видам.
        match change {
            // Разрез выделяет правые части: следующая команда остаётся предсказуемой.
            DocumentChange::ClipsSplit { rights } => self.state.set_selection(rights, false),
            // Новый клип сразу выделяется: он доступен инспектору без лишнего клика.
            DocumentChange::ClipInserted { clip, .. } => {
                // Картинка и её звук встали вместе: вместе и выделены, как после щелчка.
                let linked = self.state.timeline.linked_tracks;
                let document = self.controller.document();
                timeline::gesture::select_with_links(&mut self.state, document, *clip, linked);
            }
            // Paste возвращает весь набор новых IDs: выбор не остаётся на исходных клипах.
            DocumentChange::ClipsPasted { clips }
            | DocumentChange::TemplatePlaced { clips }
            | DocumentChange::CompoundFolded { clips, .. }
            | DocumentChange::GroupReleased { clips }
            | DocumentChange::CompoundBrokenApart { clips, .. } => {
                self.state.set_selection(clips, false);
            }
            // Новая маска сразу открыта: её ручки уже в просмотре.
            DocumentChange::MaskAdded { mask, .. } => self.state.edit_mask(*mask),
            DocumentChange::PinAdded { clip, pin } => self.state.choose_pin(*clip, Some(*pin)),
            DocumentChange::ZoneAdded { clip, zone } => self.state.choose_zone(*clip, *zone),
            DocumentChange::PatternChanged { added } if !added.is_empty() => {
                self.state.choose_placed_notes(added.clone());
            }
            DocumentChange::ForceAdded { clip, force } => {
                self.state.choose_force(*clip, *force);
            }
            // Удалённый клип не должен остаться в выделении: снимаем его сразу.
            DocumentChange::FormatAdded { format } => self.wear_format(Some(*format)),
            DocumentChange::LookAdded { look } => self.wear_look(Some(*look)),
            DocumentChange::FrameFrozen { clip } => self.state.select_clip(*clip),
            DocumentChange::ClipsGrouped { group } => self.state.select_clip(*group),
            // Новый маркер сразу выбирается: кнопки удаления и переименования готовы к работе.
            DocumentChange::MarkerAdded { marker } => self.state.choose_new_marker(*marker),
            // Новая дорожка и переезд клипа не меняют выделение: клип остаётся тем же.
            _ => {}
        }
    }

    /// Доводит окно до нового документа: исчезнувшее не выбрано, а о заметном сказано.
    fn keep_up_with(&mut self, change: &DocumentChange) {
        match change {
            // Найденный предмет сразу виден на кадре вместе с путём. Другой предмет, который человек выбрал, пока искали этот, остаётся.
            DocumentChange::ObjectTracked { object } => {
                let last = self.state.last_choice();
                if !(self.answers_late() && matches!(last, LastChoice::Tracked(_))) {
                    self.state.show_tracked(*object);
                }
            }
            // Удалённый маркер не должен остаться выбранным: поле имени тоже закрывается.
            DocumentChange::MarkerDeleted { marker } if self.state.marker.is_selected(*marker) => {
                self.state.marker.retain(|_| false);
                self.state.marker.close_editor();
            }
            _ => {}
        }
        self.resync_selection();
        // Маркер мог исчезнуть другой командой: выбор проверяется по документу целиком.
        // Иначе кнопка удаления указывала бы на маркер, которого уже нет.
        self.resync_marker();
        // Подтверждение словами получают только заметные команды.
        if let Some(text) = notices::change_notice(change) {
            self.state.notify(text);
        }
        // Import/delete source и relink также приходят сюда без apply_actions.
        self.sync_playback_plan();
    }
}

// Тесты кадра интерфейса: рисуем настоящий кадр без окна и без GPU.
/// Доступность разбора файлов: её объявляет исполнитель медиасервиса.
//
// Свободная функция, а не метод приложения: её зовёт сборка панелей, у которой приложение
// уже разобрано на поля. Так доступность разбора считается из одного места.
pub(super) fn analysis_availability(media: &MediaService) -> Availability {
    // Разбираем возможность раздела разбора.
    match media.capabilities().of(MediaFeature::SourceAnalysis) {
        // Раздел доступен: ввозить файлы можно.
        Capability::Supported => Availability::enabled(),
        // Раздел недоступен: причина названа исполнителем и уходит в подсказку кнопки.
        Capability::Unsupported(reason) => {
            // Причина переводится словами: интерфейс не показывает перечисление.
            Availability::disabled(notices::media_unavailable_text(reason))
        }
    }
}

// Делит сырые пути окна/диалога на пригодные пути материала и число отклонённых (пустых).
fn split_media_paths(raw_paths: Vec<String>) -> (Vec<MediaPath>, usize) {
    let mut valid = Vec::with_capacity(raw_paths.len());
    let mut rejected = 0usize;
    for raw in &raw_paths {
        match MediaPath::new(raw) {
            Ok(path) => valid.push(path),
            // Единственная причина отказа сейчас — пустой путь; счётчика достаточно для заметки.
            Err(_) => rejected += 1,
        }
    }
    (valid, rejected)
}

// Доступность кнопки истории вместе с причиной недоступности.
///
/// Причина нужна не для красоты: выключенная кнопка объясняет в подсказке, что именно её
/// выключило — открытая правка или пустая история. Без причины пользователь видит только
/// погашенный значок и не понимает, чего ждать.
fn history_availability(
    // Может ли кнопка выполнить своё действие прямо сейчас.
    can_act: bool,
    // Открыта ли правка, которая ещё не стала записью истории.
    gesture_open: bool,
    // Причина для случая, когда истории просто нет.
    empty_reason: &'static str,
) -> Availability {
    // Разбираем оба случая: они объясняются разными словами.
    match (can_act, gesture_open) {
        // Действие возможно: объяснять нечего.
        (true, _) => Availability::enabled(),
        // Правка ещё не закончилась: записи истории пока нет.
        (false, true) => Availability::disabled(notices::HISTORY_BUSY_REASON),
        // Отменять или повторять нечего: причина называет это прямо.
        (false, false) => Availability::disabled(empty_reason),
    }
}

#[cfg(test)]
mod tests;
// Тесты пути кадра медиасервиса: тот же headless-кадр, но с управляемым моком.
#[cfg(test)]
mod media_tests;
// Адреса содержимого переживают Undo и ветвление истории без коллизий кэша.
#[cfg(test)]
mod media_identity_tests;
// Клип сохраняет ввод одного жеста после смены дорожки.
#[cfg(test)]
mod track_drag_tests;
// Нагрузочные сценарии шага 20: работа кадра следует за видимой частью, а не за размером проекта.
#[cfg(test)]
mod load_tests;
// Сквозная provider boundary проверка: UI sync передаёт source metadata сервису без Project.
#[cfg(test)]
mod provider_route_tests;
// Сквозная приёмка playback: часы пересекают split и доставляют кадр второй части.
// Сквозная приёмка editor-overlay: реальные pointer events проходят до controller/history.
#[cfg(test)]
mod overlay_tests;
// Сквозная приёмка contextual inspector: selection view, mixed edit и защита draft.
#[cfg(test)]
mod inspector_tab_tests;
#[cfg(test)]
mod inspector_tests;
#[cfg(test)]
mod keyframe_tests;
#[cfg(test)]
mod knob_tests;
#[cfg(test)]
mod mask_tests;
#[cfg(test)]
mod path_tests;
// Составные клипы: клавиши, вход, путь, библиотека и перенос мышью.
#[cfg(test)]
mod beside_hand_tests;
#[cfg(test)]
mod beside_tests;
#[cfg(test)]
mod chart_tests;
#[cfg(test)]
mod compound_tests;
#[cfg(test)]
mod copies_tests;
#[cfg(test)]
mod drawing_tests;
#[cfg(test)]
mod format_tests;
#[cfg(test)]
mod graphic_ends_tests;
#[cfg(test)]
mod group_tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod lut_tests;
#[cfg(test)]
mod matte_tests;
#[cfg(test)]
mod narrow_inspector_tests;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod own_lut_tests;
#[cfg(test)]
mod picking_tests;
#[cfg(test)]
mod pin_tests;
#[cfg(test)]
mod project_settings_tests;
#[cfg(test)]
mod row_tests;
#[cfg(test)]
mod source_color_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod variant_panel_tests;
#[cfg(test)]
mod window_variants_tests;
// Тесты компоновки окна: размеры панелей, прокрутка инспектора и масштаб интерфейса.
#[cfg(test)]
mod layout_tests;
// Геометрия панелей на настоящих кадрах: позиции, авто-режим и выбор пользователя.
#[cfg(test)]
mod panel_geometry_tests;
// Лист значков: весь набор на одной картинке и проверка, что каждый доходит до экрана.
#[cfg(test)]
mod icon_sheet_tests;
// Окно, которое закрывает система: настоящий соседний процесс и настоящий сигнал.
#[cfg(test)]
mod ending_tests;
// Тесты работы с файлом проекта: запись, чтение, предупреждение и autosave.
#[cfg(test)]
mod save_tests;
// Тесты жестов таймлайна сквозным путём: панель → действие → документ.
#[cfg(test)]
mod gesture_tests;
// Режимы монтажа шага 11: прилипание, магнит и связь клипов.
#[cfg(test)]
mod edit_modes_tests;
// Связанные клипы шага 11: пара едет, режется и удаляется вместе.
#[cfg(test)]
mod link_tests;
// Маркеры линейки шага 11: постановка, выбор, перетаскивание и удаление.
#[cfg(test)]
mod curve_tests;
#[cfg(test)]
mod follow_sound_tests;
#[cfg(test)]
mod formula_tests;
#[cfg(test)]
mod lead_tests;
#[cfg(test)]
mod marker_tests;
#[cfg(test)]
mod motion_blur_tests;
#[cfg(test)]
mod motion_tests;
#[cfg(test)]
mod record_tests;
// Библиотека и импорт шага 12: файлы становятся источниками через разбор.
mod frame_desk;
#[cfg(test)]
mod frame_grid_tests;
mod frame_looks;
#[cfg(test)]
mod library_search_tests;
#[cfg(test)]
mod library_tests;
#[cfg(test)]
mod named_changes_tests;
#[cfg(test)]
mod new_project_tests;
#[cfg(test)]
mod random_edits_tests;
#[cfg(test)]
mod speech_edit_tests;
#[cfg(test)]
mod transcript_tests;
// Клип, который ведут на занятое место.
#[cfg(test)]
mod occupied_tests;
// Перенос клипов мышью с магнитом: перестановка, другая дорожка, новая дорожка.
#[cfg(test)]
mod magnetic_move_tests;
// Бросок материала из библиотеки на таймлайн: магнит, прилипание, выделение.
#[cfg(test)]
mod library_drop_tests;
// Сквозные creative-panel clicks: catalog → app action → controller document.
#[cfg(test)]
mod creative_tests;
#[cfg(test)]
mod effect_layer_tests;
// Монтажные операции через клавиши, кнопки и меню.
#[cfg(test)]
mod clean_voice_tests;
#[cfg(test)]
mod color_tool_tests;
#[cfg(test)]
mod editing_tests;
#[cfg(test)]
mod effect_list_tests;
#[cfg(test)]
mod equivalence_tests;
#[cfg(test)]
mod range_tests;
#[cfg(test)]
mod reset_tests;
#[cfg(test)]
mod shape_knob_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod shared_effect_tests;
#[cfg(test)]
mod sound_tests;
#[cfg(test)]
mod speed_tests;
#[cfg(test)]
mod title_sides_tests;
#[cfg(test)]
mod transition_tests;
#[cfg(test)]
mod wheel_tests;
// Финальная приёмка пользовательского маршрута и отказов в настоящем UI-кадре.
#[cfg(test)]
mod acceptance_tests;

#[cfg(test)]
mod live_controls_tests;
#[cfg(test)]
mod theme_tests;
// Сквозная export приёмка: шапка, modal, immutable snapshot и terminal media event.
#[cfg(test)]
mod export_tests;

// Raster эталоны Fasticreator и реальные interaction изменённых visual controls.
#[cfg(test)]
mod visual_tests;
