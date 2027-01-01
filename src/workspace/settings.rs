//! Настройки человека: то, что он выбрал для программы, а не для проекта. Тот же проект на другой машине открывается с её
//! привычками, и файл проекта от них не меняется.
//!
//! Каждое поле описано тут же ([`described!`]): по-русски, с пределами, со страницей окна и с тем, кому оно видно снаружи. Каким
//! окно оставили — размеры панелей, приборы, недавние проекты — лежит отдельно, в [`WindowMemory`](super::WindowMemory): файл у них
//! один, а хозяева разные.
use super::{
    black_box::BlackBoxSettings, charts::ChartSettings, history::HistorySettings,
    noise::NoiseSettings, notes::NoteSettings, object_masks::ObjectMaskSettings,
    occupied::OccupiedSettings, originals::OriginalsSettings, proxies::ProxySettings,
    recent::RecentSettings, render_cache::RenderCacheSettings, smooth::SmoothSettings,
    sound_graphs::SoundGraphSettings, storage::StorageSettings, tables::TableSettings,
    templates::TemplateSettings, tracking::TrackingSettings, variants::VariantSettings,
};
use crate::{
    engine::{shelves::FootageLooks, smooth_frames::SmoothRecipe},
    library::DEFAULT_TEXT_DURATION,
    model::{
        ear::{EarParameter, PitchBorders},
        motion::MotionParameter,
        time::{TICKS_PER_SECOND, Time},
    },
    preferences::{
        DetailSettings, DrawingSettings, FrameFormatSettings, FrameSnapSettings, RecordingSettings,
        UnsavedWorkSettings, VoiceSettings,
        described::{Limits, described},
    },
    saving::Autosaving,
    session::{
        ClientSettings,
        door::DoorSettings,
        services::{
            media::{ChosenForMedia, NewDrawing, cache::CacheRules},
            objects::ObjectChoices,
        },
        works::Chosen,
    },
    spoken::gaps::GapRules,
    theme::ThemeChoice,
};
use serde::{Deserialize, Serialize};
use std::{ops::RangeInclusive, time::Duration};

const TICKS_PER_MILLISECOND: i64 = TICKS_PER_SECOND / 1000;

described! {
    /// Границы готовых отрезков частот, в герцах. Своего поля в окне нет: у каждого движения под звук границы и так правятся.
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct PitchSettings {
        /// Где у готовых отрезков частот кончается бас, в герцах.
        #[setting(choice().within(heard_frequencies()))]
        pub bass_ends_hz: f32,
        /// Где у готовых отрезков частот начинаются верхи, в герцах. Ниже баса они не начинаются.
        #[setting(choice().within(heard_frequencies()))]
        pub treble_starts_hz: f32,
    }
}

fn heard_frequencies() -> Limits {
    let heard = EarParameter::Low.described().limits();
    (heard.least..=heard.most).into()
}

impl Default for PitchSettings {
    fn default() -> Self {
        let usual = PitchBorders::default();
        Self {
            bass_ends_hz: usual.bass,
            treble_starts_hz: usual.treble,
        }
    }
}

impl PitchSettings {
    /// Нелепые числа из файла прижаты к слышимым частотам, а верхи начинаются не ниже баса.
    pub fn borders(self) -> PitchBorders {
        let usual = PitchBorders::default();
        let limits = EarParameter::Low.described().limits();
        let heard = |frequency: f32, usual: f32| {
            if frequency.is_finite() {
                limits.clamp(frequency)
            } else {
                usual
            }
        };
        let bass = heard(self.bass_ends_hz, usual.bass);
        PitchBorders {
            bass,
            treble: heard(self.treble_starts_hz, usual.treble).max(bass),
        }
    }
}

// Масштаб интерфейса: насколько крупно рисуется всё окно.
// Системный масштаб оставляет решение операционной системе, остальные значения его увеличивают.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
// Имена значений совпадают с тем, что человек пишет в файле настроек.
pub enum UiScale {
    // Масштаб системы: приложение ничего не добавляет к плотности экрана.
    // Он же значение по умолчанию: приложение не навязывает масштаб, пока его не выбрали.
    #[default]
    #[serde(rename = "system")]
    System,
    // Обычный масштаб.
    #[serde(rename = "100")]
    Percent100,
    // Увеличение на четверть.
    #[serde(rename = "125")]
    Percent125,
    // Полуторное увеличение.
    #[serde(rename = "150")]
    Percent150,
}

// Реализация списка вариантов и их свойств: меню Layout показывает ровно их.
impl UiScale {
    // Все варианты в порядке показа в меню.
    pub const ALL: [Self; 4] = [
        // Следовать системе.
        Self::System,
        // Обычный масштаб.
        Self::Percent100,
        // Увеличение на четверть.
        Self::Percent125,
        // Полуторное увеличение.
        Self::Percent150,
    ];

    // Подпись варианта для меню и доступного имени контрола.
    pub fn label(self) -> &'static str {
        // Подписи короткие: они стоят в строке меню.
        match self {
            // Системный масштаб назван словом: число тут ничего не объясняет.
            Self::System => "System",
            // Дальнейшие варианты читаются как проценты.
            Self::Percent100 => "100 %",
            Self::Percent125 => "125 %",
            Self::Percent150 => "150 %",
        }
    }

    // Во сколько раз увеличивается интерфейс.
    pub fn factor(self) -> f32 {
        // Системный масштаб не добавляет ничего: плотность экрана задаёт система.
        match self {
            Self::System | Self::Percent100 => 1.0,
            // Четверть сверху.
            Self::Percent125 => 1.25,
            // Полтора раза.
            Self::Percent150 => 1.5,
        }
    }
}

described! {
    /// Правила поиска пауз так, как они лежат в файле: в миллисекундах.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct GapSettings {
        /// Предлагать ли укоротить паузы в речи.
        #[setting(choice())]
        pub shorten_pauses: bool,
        /// С какой длины паузу предлагают укоротить, в миллисекундах.
        #[setting(choice().within(Self::LONGER_THAN_MS))]
        pub longer_than_ms: u32,
        /// Сколько миллисекунд от неё оставить.
        #[setting(choice().within(Self::LEAVE_MS))]
        pub leave_ms: u32,
        /// Предлагать ли вырезать «э-э» и «м-м».
        #[setting(choice())]
        pub cut_hesitations: bool,
    }
}

impl GapSettings {
    /// Границы полей в панели и в файле.
    pub const LONGER_THAN_MS: RangeInclusive<u32> = 100..=10_000;
    pub const LEAVE_MS: RangeInclusive<u32> = 0..=3_000;

    pub fn rules(self) -> GapRules {
        let time = |milliseconds: u32, limits: RangeInclusive<u32>| {
            let milliseconds = milliseconds.clamp(*limits.start(), *limits.end());
            Time::from_ticks(i64::from(milliseconds) * TICKS_PER_MILLISECOND)
        };
        GapRules {
            shortens_pauses: self.shorten_pauses,
            longer_than: time(self.longer_than_ms, Self::LONGER_THAN_MS),
            leave: time(self.leave_ms, Self::LEAVE_MS),
            cuts_hums: self.cut_hesitations,
        }
    }
}

impl From<GapRules> for GapSettings {
    fn from(rules: GapRules) -> Self {
        let milliseconds =
            |time: Time| u32::try_from(time.ticks() / TICKS_PER_MILLISECOND).unwrap_or_default();
        Self {
            shorten_pauses: rules.shortens_pauses,
            longer_than_ms: milliseconds(rules.longer_than),
            leave_ms: milliseconds(rules.leave),
            cut_hesitations: rules.cuts_hums,
        }
    }
}

impl Default for GapSettings {
    fn default() -> Self {
        Self {
            shorten_pauses: true,
            longer_than_ms: 700,
            leave_ms: 300,
            cut_hesitations: false,
        }
    }
}

described! {
    /// Все настройки человека, а с ними то, что открыто одному владельцу.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct WorkspaceSettings {
        /// Масштаб интерфейса. Без ключа — системный.
        #[setting(choice().named("interface.scale").on(SettingsPage::General))]
        pub scale: UiScale,
        /// Тема оформления: тёмная, светлая или как у рабочего стола.
        #[setting(choice().named("interface.theme").on(SettingsPage::General))]
        pub theme: ThemeChoice,
        /// Останавливать ли воспроизведение, когда плейхед тянут рукой.
        #[setting(choice().named("playback.pause_on_scrub").on(SettingsPage::Playback))]
        pub pause_on_scrub: bool,
        /// Сохранять ли проект самостоятельно, когда у него уже есть файл. Обычно включено: потерянный монтаж дороже
        /// возможности закрыть проект, не сохраняя.
        #[setting(owner_only(Why::WritesToDisk).named("project.autosave").on(SettingsPage::General))]
        pub autosave: bool,
        /// Раз в сколько секунд писать проект самому.
        #[setting(owner_only(Why::WritesToDisk).named("project.autosave_seconds").on(SettingsPage::General))]
        pub autosave_seconds: u32,
        /// Показывать ли эффект в просмотре, пока мышь стоит на его плитке.
        #[setting(choice().named("library.hover_previews").on(SettingsPage::Playback))]
        pub hover_previews: bool,
        /// Выделяет ли щелчок по картинке клип под курсором.
        #[setting(choice().named("preview.picture_picking").on(SettingsPage::Playback))]
        pub picture_picking: bool,
        /// Имена избранных эффектов.
        #[setting(choice().named("library.favorite_effects"))]
        pub favorite_effects: Vec<String>,
        /// Имя модели распознавания речи. Без ключа — самая точная из каталога.
        #[setting(owner_only(Why::NeedsWarning).named("speech.model"))]
        pub speech_model: Option<String>,
        /// Оставлять ли музыку целой, когда слова вырезают по тексту.
        #[setting(choice().named("speech.keep_music").on(SettingsPage::General))]
        pub keep_music: bool,
        /// Проходит ли путь клипа через новые точки плавно, а не углом.
        #[setting(choice().named("motion.round_paths").on(SettingsPage::General))]
        pub round_paths: bool,
        /// Сколько секунд длятся новые появления и уходы. Без ключа у каждого движения длина своя.
        #[setting(choice().named("motion.seconds").within(length_of_motions()).on(SettingsPage::General))]
        pub motion_seconds: Option<f32>,
        /// Сколько секунд льётся самое большее новая вода, песок или снег: каждую секунду надо посчитать. Длиннее клип тянут
        /// за край.
        #[setting(choice().named("matter.seconds").within(Self::MATTER_SECONDS))]
        pub matter_seconds: f32,
        /// К чему липнет то, что ведут рукой по кадру.
        #[setting(section::<FrameSnapSettings>())]
        pub frame_snap: FrameSnapSettings,
        /// Готовые форматы кадра и зоны площадок.
        #[setting(section::<FrameFormatSettings>())]
        pub frame_formats: FrameFormatSettings,
        /// Как часто, в миллисекундах, смотреть на диск: не сменились ли файлы проекта: видео, звук, картинки, рисунки, таблицы (перемена видна через два взгляда) и сколько занято, пока открыта страница «Storage».
        #[setting(choice().named("files.check_milliseconds").within(Self::FILES_CHECKED))]
        pub files_checked_milliseconds: u32,
        /// Сколько секунд закрепление, удаление и переезд физики ждут её папку рядом с проектом, пока туда кладёт или там прибирает другое окно. Потом — отказ, и просьбу повторяют.
        #[setting(choice().named("physics.folder_wait_seconds").within(Self::FOLDER_WAITS_SECONDS))]
        pub physics_folder_wait_seconds: u32,
        /// Ввоз рисунков SVG.
        #[setting(section::<DrawingSettings>())]
        pub drawings: DrawingSettings,
        /// Ввоз таблиц.
        #[setting(section::<TableSettings>())]
        pub tables: TableSettings,
        /// Какой появляется новая диаграмма.
        #[setting(section::<ChartSettings>())]
        pub charts: ChartSettings,
        /// Папка шаблонов и их наибольший размер.
        #[setting(section::<TemplateSettings>())]
        pub templates: TemplateSettings,
        /// Границы готовых отрезков частот.
        #[setting(section::<PitchSettings>())]
        pub pitch: PitchSettings,
        /// Запись движения рукой.
        #[setting(section::<RecordingSettings>())]
        pub recording: RecordingSettings,
        /// Работа, которой нет в файле проекта.
        #[setting(section::<UnsavedWorkSettings>())]
        pub unsaved_work: UnsavedWorkSettings,
        /// Запись голоса.
        #[setting(section::<VoiceSettings>())]
        pub voice: VoiceSettings,
        /// Какие паузы предлагать укоротить.
        #[setting(section::<GapSettings>())]
        pub gaps: GapSettings,
        /// Как искать предметы.
        #[setting(section::<TrackingSettings>())]
        pub tracking: TrackingSettings,
        /// Чистка шума.
        #[setting(section::<NoiseSettings>())]
        pub noise: NoiseSettings,
        /// Прибавленные детали.
        #[setting(section::<DetailSettings>())]
        pub detail: DetailSettings,
        /// Плавные кадры.
        #[setting(section::<SmoothSettings>())]
        pub smooth_motion: SmoothSettings,
        /// Новые клипы с инструментом.
        #[setting(section::<NoteSettings>())]
        pub notes: NoteSettings,
        /// Панель сравнения веток.
        #[setting(section::<VariantSettings>())]
        pub variants: VariantSettings,
        /// Как считать инструменты и обработку звука.
        #[setting(section::<SoundGraphSettings>().reined_by(SoundGraphSettings::reined))]
        pub sound_graphs: SoundGraphSettings,
        /// Вырезание предметов.
        #[setting(section::<ObjectMaskSettings>())]
        pub object_masks: ObjectMaskSettings,
        /// Где лежит кеш и сколько ему можно занять.
        #[setting(section::<StorageSettings>())]
        pub storage: StorageSettings,
        /// Что редактор помнит о своих последних минутах.
        #[setting(owner_only(Why::KeepsWatch).on(SettingsPage::Diagnostics))]
        pub black_box: BlackBoxSettings,
        /// Как считать кадры впрок.
        #[setting(section::<RenderCacheSettings>().engineering())]
        pub render_cache: RenderCacheSettings,
        /// Как проверять отрезок по исходникам.
        #[setting(section::<OriginalsSettings>())]
        pub originals: OriginalsSettings,
        /// Сколько отмен помнить.
        #[setting(section::<HistorySettings>().engineering())]
        pub history: HistorySettings,
        /// Сколько ядро держит для окна и других программ, которые правят проект.
        #[setting(owner_only(Why::OpensAccess))]
        pub clients: ClientSettings,
        /// Кого пускать к редактору снаружи. По умолчанию — никого.
        #[setting(owner_only(Why::OpensAccess).on(SettingsPage::Connections))]
        pub door: DoorSettings,
        /// Что делать с клипом, который ведут на занятое место.
        #[setting(section::<OccupiedSettings>())]
        pub occupied: OccupiedSettings,
        /// Сколько открытых проектов помнить.
        #[setting(section::<RecentSettings>())]
        pub recent: RecentSettings,
        /// Лёгкие копии тяжёлых файлов.
        #[setting(section::<ProxySettings>().engineering())]
        pub proxies: ProxySettings,
    }
}

fn length_of_motions() -> Limits {
    let lengths = MotionParameter::Length.described().limits();
    (lengths.least..=lengths.most).into()
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            scale: UiScale::default(),
            theme: ThemeChoice::default(),
            // Так ведут себя настольные редакторы.
            pause_on_scrub: true,
            autosave: true,
            autosave_seconds: 30,
            hover_previews: true,
            picture_picking: true,
            favorite_effects: Vec::new(),
            speech_model: None,
            keep_music: true,
            round_paths: true,
            motion_seconds: None,
            matter_seconds: 10.0,
            frame_snap: FrameSnapSettings::default(),
            frame_formats: FrameFormatSettings::default(),
            files_checked_milliseconds: 500,
            physics_folder_wait_seconds: 20,
            drawings: DrawingSettings::default(),
            tables: TableSettings::default(),
            charts: ChartSettings::default(),
            templates: TemplateSettings::default(),
            pitch: PitchSettings::default(),
            recording: RecordingSettings::default(),
            unsaved_work: UnsavedWorkSettings::default(),
            voice: VoiceSettings::default(),
            gaps: GapSettings::default(),
            tracking: TrackingSettings::default(),
            noise: NoiseSettings::default(),
            detail: DetailSettings::default(),
            smooth_motion: SmoothSettings::default(),
            notes: NoteSettings::default(),
            variants: VariantSettings::default(),
            sound_graphs: SoundGraphSettings::default(),
            object_masks: ObjectMaskSettings::default(),
            storage: StorageSettings::default(),
            black_box: BlackBoxSettings::default(),
            render_cache: RenderCacheSettings::default(),
            originals: OriginalsSettings::default(),
            history: HistorySettings::default(),
            clients: ClientSettings::default(),
            door: DoorSettings::default(),
            occupied: OccupiedSettings::default(),
            recent: RecentSettings::default(),
            proxies: ProxySettings::default(),
        }
    }
}

impl WorkspaceSettings {
    /// Чаще запись мешала бы работе с большим проектом, реже — теряла бы слишком много при сбое.
    pub const AUTOSAVE_SECONDS: RangeInclusive<u32> = 5..=600;
    /// Короче секунды вода не успеет долететь, а дольше десяти минут расчёта никто не ждёт.
    const MATTER_SECONDS: RangeInclusive<f32> = 1.0..=600.0;
    /// Чаще обход мешал бы медленному диску, а реже минуты перемены ждать надоест.
    const FILES_CHECKED: RangeInclusive<u32> = 20..=60_000;
    /// Папку держат доли секунды, но на медленном диске и копирование большого файла бывает долгим. Дольше десяти минут её держит только зависший.
    const FOLDER_WAITS_SECONDS: RangeInclusive<u32> = 1..=600;

    pub fn autosaving(&self) -> Autosaving {
        let limits = Self::AUTOSAVE_SECONDS;
        let seconds = self.autosave_seconds.clamp(*limits.start(), *limits.end());
        Autosaving {
            is_on: self.autosave,
            every: Duration::from_secs(seconds.into()),
        }
    }

    /// То, по чему работают службы.
    pub(crate) fn of_works(&self) -> Chosen {
        Chosen {
            calm: self.render_cache.start_after(),
            looks: self.footage_looks(),
            proxies: self.proxies.rules(),
            ahead: self.render_cache.rules(),
            physics_folder_wait: self.physics_folder_wait(),
            media: ChosenForMedia {
                new_drawing: NewDrawing {
                    share: self.drawings.share(),
                    length: DEFAULT_TEXT_DURATION,
                    follows_file: self.drawings.follows_file,
                },
                tables_follow_files: self.tables.follows_file,
                files_checked_every: self.files_checked_every(),
                cache: CacheRules {
                    limit: self.storage.limit(),
                    keep_outdated: self.storage.keep_outdated.period(),
                    keep_unused: self.storage.keep_unused.period(),
                },
                speech_model: self.speech_model.as_deref().map(Into::into),
                gaps: self.gaps.rules(),
            },
            objects: ObjectChoices {
                searching: self.tracking.searching(),
                cutting: self.object_masks.cutting(self.tracking.model.as_deref()),
                aiming: self.tracking.aiming(),
                shelf_limit: self.storage.limit(),
                files_checked_every: self.files_checked_every(),
            },
        }
    }

    /// Как часто смотреть, не сменились ли файлы проекта. Нелепое число из файла прижато.
    pub(crate) fn files_checked_every(&self) -> Duration {
        let limits = Self::FILES_CHECKED;
        let milliseconds = self.files_checked_milliseconds;
        Duration::from_millis(milliseconds.clamp(*limits.start(), *limits.end()).into())
    }

    /// Сколько ждать занятую папку с физикой. Нелепое число из файла прижато.
    fn physics_folder_wait(&self) -> Duration {
        let limits = Self::FOLDER_WAITS_SECONDS;
        let seconds = self.physics_folder_wait_seconds;
        Duration::from_secs(seconds.clamp(*limits.start(), *limits.end()).into())
    }

    /// Как человек просил улучшать кадры файлов.
    pub(crate) fn footage_looks(&self) -> FootageLooks {
        FootageLooks {
            noise: self.noise.look(),
            detail: self.detail.look(),
            smooth: SmoothRecipe {
                look: self.smooth_motion.look(),
                shutter: self.smooth_motion.shutter(),
            },
        }
    }

    /// Самая большая длина нового клипа вещества. Нелепое число из файла прижато.
    pub fn longest_new_matter(&self) -> Time {
        let limits = Self::MATTER_SECONDS;
        let seconds = Some(self.matter_seconds).filter(|seconds| seconds.is_finite());
        let seconds = seconds
            .unwrap_or(Self::default().matter_seconds)
            .clamp(*limits.start(), *limits.end());
        Time::try_from_secs_f64(f64::from(seconds)).unwrap_or(Time::ZERO)
    }
}
