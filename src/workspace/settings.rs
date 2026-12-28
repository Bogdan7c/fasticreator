//! Настройки рабочего пространства: то, что пользователь настроил в окне, а не в проекте.
//!
//! Здесь живут размеры и видимость панелей и масштаб интерфейса. Это не содержимое документа:
//! тот же проект можно открыть на другом экране с другой компоновкой, и файл проекта от этого
//! меняться не должен. Поэтому настройки рабочего пространства хранятся отдельным файлом.
//!
//! Значения по умолчанию берутся из [`LayoutConfig`], а не пишутся здесь второй раз:
//! геометрия окна задаётся в одном месте.

// Импортируем разбор и запись TOML: файл настроек читает и правит человек.
use super::{
    black_box::BlackBoxSettings, charts::ChartSettings, history::HistorySettings,
    noise::NoiseSettings, notes::NoteSettings, object_masks::ObjectMaskSettings,
    occupied::OccupiedSettings, originals::OriginalsSettings, proxies::ProxySettings,
    recent::RecentProjects, render_cache::RenderCacheSettings, smooth::SmoothSettings,
    sound_graphs::SoundGraphSettings, storage::StorageSettings, tables::TableSettings,
    templates::TemplateSettings, tracking::TrackingSettings, variants::VariantSettings,
};
use crate::saving::Autosaving;
use serde::{Deserialize, Serialize};
use std::time::Duration;

// Импортируем геометрию окна: стартовая компоновка строится для неё.
use crate::config::LayoutConfig;
use crate::engine::{shelves::FootageLooks, smooth_frames::SmoothRecipe};
use crate::model::ear::{EarParameter, PitchBorders};
use crate::model::time::{TICKS_PER_SECOND, Time};
use crate::preferences::{
    DetailSettings, DrawingSettings, FrameFormatSettings, FrameSnapSettings, RecordingSettings,
    scopes::ScopeSettings,
};
use crate::session::{ClientSettings, door::DoorSettings};
use crate::spoken::gaps::GapRules;
use crate::theme::ThemeChoice;

// Импортируем запросы размеров: настройки отдают их расчёту компоновки.
use super::limits::{PanelRequest, PanelRequests};
use std::ops::RangeInclusive;

// Версия формата файла настроек: чужая версия отвергается, а не читается наугад.
//
// Версия 2: размер панели хранится только если пользователь сам двигал кромку; отсутствие
// ключа означает авто-режим (доли окна). В версии 1 хранились фиксированные
// пиксели, которые нельзя отличить от «пользователь их не менял».
pub const WORKSPACE_FORMAT_VERSION: u32 = 2;

const TICKS_PER_MILLISECOND: i64 = TICKS_PER_SECOND / 1000;

// Версия с фиксированными размерами панелей: читается и один раз сбрасывается в авто-режим.
pub const LEGACY_PIXEL_SIZES_VERSION: u32 = 1;

// Масштаб интерфейса: насколько крупно рисуется всё окно.
// Системный масштаб оставляет решение операционной системе, остальные значения его увеличивают.
/// Панель ключей такой, какой её оставили.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyPanelSettings {
    /// График вместо рядов.
    pub curves: bool,
    /// На графике скорость, а не значение.
    pub speed: bool,
    /// Высота графика. Без ключа — обычная.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
}

impl KeyPanelSettings {
    fn is_usual(&self) -> bool {
        *self == Self::default()
    }
}

/// Границы готовых отрезков частот, в герцах.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PitchSettings {
    pub bass_ends_hz: f32,
    pub treble_starts_hz: f32,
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
    fn is_usual(&self) -> bool {
        *self == Self::default()
    }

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

// Панель, которой управляет меню Layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelId {
    // Левая панель библиотеки.
    Library,
    // Правая панель свойств.
    Inspector,
    // Нижняя панель таймлайна.
    Timeline,
}

// Реализация списка панелей и их номеров.
impl PanelId {
    // Все панели в порядке показа в меню.
    pub const ALL: [Self; 3] = [Self::Library, Self::Inspector, Self::Timeline];

    // Подпись панели для меню и доступного имени.
    pub fn label(self) -> &'static str {
        // Подписи совпадают с тем, как панели называются в интерфейсе.
        match self {
            Self::Library => "Library",
            Self::Inspector => "Inspector",
            Self::Timeline => "Timeline",
        }
    }

    // Номер панели в egui: он же ключ её состояния и её тянущейся кромки.
    // Один источник номера: сброс компоновки и построение панели пользуются им же.
    pub fn panel_id(self) -> egui::Id {
        // Номера совпадают с теми, что стояли у панелей раньше: состояние окна не теряется.
        egui::Id::new(match self {
            Self::Library => "library",
            Self::Inspector => "inspector",
            Self::Timeline => "timeline",
        })
    }
}

// Настройки рабочего пространства целиком: то, что лежит в файле настроек.
// Поля плоские: файл правят руками, и короткий список ключей читается лучше вложенных таблиц.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// Незнакомый ключ — ошибка, а не молчание: опечатка в файле не должна теряться.
#[serde(deny_unknown_fields)]
pub struct WorkspaceSettings {
    // Версия формата: обязательное поле, по нему отвергается чужой файл.
    pub version: u32,
    // Масштаб интерфейса; без ключа берётся системный.
    #[serde(default)]
    pub scale: UiScale,
    /// Тема оформления. Файл без этого ключа записан до появления тем: там был тёмный вид.
    #[serde(default)]
    pub theme: ThemeChoice,
    // Внешняя ширина левой библиотеки в точках; `None` — пользователь кромку не двигал (авто-режим).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library_width: Option<f32>,
    // Показана ли левая библиотека.
    #[serde(default = "default_visible")]
    pub library_visible: bool,
    // Внешняя ширина правой панели свойств в точках; `None` — авто-режим.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspector_width: Option<f32>,
    // Показана ли правая панель свойств.
    #[serde(default = "default_visible")]
    pub inspector_visible: bool,
    // Внешняя высота таймлайна в точках; `None` — авто-режим.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_height: Option<f32>,
    // Показан ли таймлайн.
    #[serde(default = "default_visible")]
    pub timeline_visible: bool,
    // Ставить ли воспроизведение на паузу, когда пользователь тянет плейхед.
    //
    // Настройка рабочего пространства, а не проекта: она про то, как человек работает с окном,
    // и тот же проект на другой машине должен открываться с привычным ему поведением.
    #[serde(default = "default_pause_on_scrub")]
    pub pause_on_scrub: bool,
    /// Показан ли микшер справа от дорожек.
    #[serde(default)]
    pub mixer_visible: bool,
    /// Сохранять ли проект самостоятельно, когда у него уже есть файл. Без ключа включено:
    /// потерянный монтаж дороже возможности закрыть проект, не сохраняя.
    #[serde(default = "default_autosave")]
    pub autosave: bool,
    /// Раз в сколько секунд писать проект самому. Число за краем из файла встаёт на край.
    #[serde(default = "default_autosave_seconds")]
    pub autosave_seconds: u32,
    /// Показывать ли эффект в просмотре, пока мышь стоит на его плитке.
    #[serde(default = "default_hover_previews")]
    pub hover_previews: bool,
    /// Выделяет ли щелчок по картинке клип под курсором.
    #[serde(default = "default_picture_picking")]
    pub picture_picking: bool,
    /// Имена избранных эффектов.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorite_effects: Vec<String>,
    /// Имя модели распознавания речи. Без ключа — самая точная из каталога.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech_model: Option<String>,
    /// Оставлять ли музыку целой, когда слова вырезают по тексту. Без ключа — оставлять.
    #[serde(default = "default_keep_music")]
    pub keep_music: bool,
    /// Проходит ли путь клипа через новые точки плавно, а не углом. Без ключа — плавно.
    #[serde(default = "default_round_paths")]
    pub round_paths: bool,
    /// К чему липнет то, что ведут рукой по кадру.
    #[serde(default, skip_serializing_if = "FrameSnapSettings::is_usual")]
    pub frame_snap: FrameSnapSettings,
    /// Готовые форматы кадра и зоны площадок.
    #[serde(default, skip_serializing_if = "FrameFormatSettings::is_usual")]
    pub frame_formats: FrameFormatSettings,
    /// Что показывает панель ключей и какой она высоты.
    #[serde(default, skip_serializing_if = "KeyPanelSettings::is_usual")]
    pub key_panel: KeyPanelSettings,
    /// Сколько секунд длятся новые появления и уходы. Без ключа у каждого движения длина своя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_seconds: Option<f32>,
    /// Сколько секунд льётся самое большее новая вода, песок или снег: каждую секунду надо посчитать. Длиннее клип тянут за
    /// край. Своего поля в окне настроек нет.
    #[serde(default = "default_matter_seconds")]
    pub matter_seconds: f32,
    /// Ввоз рисунков SVG.
    #[serde(default, skip_serializing_if = "DrawingSettings::is_usual")]
    pub drawings: DrawingSettings,
    /// Ввоз таблиц.
    #[serde(default, skip_serializing_if = "TableSettings::is_usual")]
    pub tables: TableSettings,
    /// Какой появляется новая диаграмма.
    #[serde(default, skip_serializing_if = "ChartSettings::is_usual")]
    pub charts: ChartSettings,
    /// Папка шаблонов и их наибольший размер.
    #[serde(default, skip_serializing_if = "TemplateSettings::is_usual")]
    pub templates: TemplateSettings,
    /// Где у готовых отрезков частот кончается бас и начинаются верхи. Своего поля в окне нет: у
    /// каждого движения под звук границы и так правятся.
    #[serde(default, skip_serializing_if = "PitchSettings::is_usual")]
    pub pitch: PitchSettings,
    /// Запись движения рукой.
    #[serde(default, skip_serializing_if = "RecordingSettings::is_usual")]
    pub recording: RecordingSettings,
    /// Какие паузы предлагать укоротить.
    #[serde(default)]
    pub gaps: GapSettings,
    /// Цветовые приборы.
    #[serde(default)]
    pub scopes: ScopeSettings,
    /// Как искать предметы.
    #[serde(default)]
    pub tracking: TrackingSettings,
    /// Чистка шума.
    #[serde(default)]
    pub noise: NoiseSettings,
    /// Прибавленные детали.
    #[serde(default)]
    pub detail: DetailSettings,
    /// Плавные кадры.
    #[serde(default)]
    pub smooth_motion: SmoothSettings,
    /// Сетка нот и новые клипы с инструментом.
    #[serde(default, skip_serializing_if = "NoteSettings::is_usual")]
    pub notes: NoteSettings,
    /// Панель сравнения веток.
    #[serde(default, skip_serializing_if = "VariantSettings::is_usual")]
    pub variants: VariantSettings,
    /// Как считать инструменты и обработку звука. Своей страницы в окне нет.
    #[serde(default, skip_serializing_if = "SoundGraphSettings::is_usual")]
    pub sound_graphs: SoundGraphSettings,
    /// Вырезание предметов.
    #[serde(default)]
    pub object_masks: ObjectMaskSettings,
    /// Где лежит кеш и сколько ему можно занять.
    #[serde(default)]
    pub storage: StorageSettings,
    /// Что редактор помнит о своих последних минутах.
    #[serde(default, skip_serializing_if = "BlackBoxSettings::is_usual")]
    pub black_box: BlackBoxSettings,
    /// Как считать кадры впрок.
    #[serde(default)]
    pub render_cache: RenderCacheSettings,
    /// Как проверять отрезок по исходникам.
    #[serde(default)]
    pub originals: OriginalsSettings,
    /// Сколько отмен помнить.
    #[serde(default, skip_serializing_if = "HistorySettings::is_usual")]
    pub history: HistorySettings,
    /// Сколько ядро держит для окна и других программ, которые правят проект.
    #[serde(default, skip_serializing_if = "ClientSettings::is_usual")]
    pub clients: ClientSettings,
    /// Кого пускать к редактору снаружи. По умолчанию — никого.
    #[serde(default, skip_serializing_if = "DoorSettings::is_usual")]
    pub door: DoorSettings,
    /// Что делать с клипом, который ведут на занятое место.
    #[serde(default)]
    pub occupied: OccupiedSettings,
    #[serde(default, skip_serializing_if = "RecentProjects::is_usual")]
    pub recent: RecentProjects,
    /// Лёгкие копии тяжёлых файлов.
    #[serde(default)]
    pub proxies: ProxySettings,
}

/// Правила поиска пауз так, как они лежат в файле: в миллисекундах.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GapSettings {
    pub shorten_pauses: bool,
    pub longer_than_ms: u32,
    pub leave_ms: u32,
    pub cut_hesitations: bool,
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

// Стартовые размеры панелей берём из геометрии окна: второго источника значений не заводим.
impl Default for WorkspaceSettings {
    // Возвращаем стартовую компоновку.
    fn default() -> Self {
        // Собираем значения из конфига геометрии.
        Self::from_layout(&LayoutConfig::default())
    }
}

// Реализация чтения и правки отдельных значений.
impl WorkspaceSettings {
    pub fn autosaving(&self) -> Autosaving {
        let seconds = self
            .autosave_seconds
            .clamp(*AUTOSAVE_SECONDS.start(), *AUTOSAVE_SECONDS.end());
        Autosaving {
            is_on: self.autosave,
            every: Duration::from_secs(seconds.into()),
        }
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
        // Короче секунды вода не успеет долететь, а час расчёта никому не нужен.
        let limits = 1.0..=600.0;
        let usual = default_matter_seconds();
        let seconds = Some(self.matter_seconds).filter(|seconds| seconds.is_finite());
        let seconds = seconds
            .unwrap_or(usual)
            .clamp(*limits.start(), *limits.end());
        Time::try_from_secs_f64(f64::from(seconds)).unwrap_or(Time::ZERO)
    }

    // Собираем стартовую компоновку: размеры панелей не заданы, их считает авто-режим.
    //
    // Конкретные доли окна живут в `LayoutConfig::auto_layout` и применяются при расчёте плана,
    // поэтому здесь геометрия не читается; параметр оставлен, чтобы вызовы «стартовая
    // компоновка для этой геометрии» не менялись и стартовые значения не читались из другого места.
    pub fn from_layout(_layout: &LayoutConfig) -> Self {
        // Заполняем каждое поле стартовым значением.
        Self {
            // Текущая версия формата.
            version: WORKSPACE_FORMAT_VERSION,
            // Масштаб по умолчанию системный.
            scale: UiScale::default(),
            theme: ThemeChoice::default(),
            // Размер библиотеки не задан пользователем.
            library_width: None,
            // Панели по умолчанию показаны.
            library_visible: true,
            // Размер панели свойств не задан пользователем.
            inspector_width: None,
            // Панель свойств по умолчанию показана.
            inspector_visible: true,
            // Высота таймлайна не задана пользователем.
            timeline_height: None,
            // Таймлайн по умолчанию показан.
            timeline_visible: true,
            // Пауза при скраббинге включена: так ведут себя настольные редакторы.
            pause_on_scrub: default_pause_on_scrub(),
            mixer_visible: false,
            autosave: default_autosave(),
            autosave_seconds: default_autosave_seconds(),
            hover_previews: default_hover_previews(),
            picture_picking: default_picture_picking(),
            favorite_effects: Vec::new(),
            speech_model: None,
            keep_music: default_keep_music(),
            round_paths: default_round_paths(),
            frame_snap: FrameSnapSettings::default(),
            frame_formats: FrameFormatSettings::default(),
            motion_seconds: None,
            matter_seconds: default_matter_seconds(),
            drawings: DrawingSettings::default(),
            tables: TableSettings::default(),
            charts: ChartSettings::default(),
            templates: TemplateSettings::default(),
            key_panel: KeyPanelSettings::default(),
            pitch: PitchSettings::default(),
            recording: RecordingSettings::default(),
            gaps: GapSettings::default(),
            scopes: ScopeSettings::default(),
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
            recent: RecentProjects::default(),
            proxies: ProxySettings::default(),
        }
    }

    // Ставится ли воспроизведение на паузу при скраббинге.
    pub fn pause_on_scrub(&self) -> bool {
        // Возвращаем сохранённое значение настройки.
        self.pause_on_scrub
    }

    // Записываем настройку паузы при скраббинге.
    pub fn set_pause_on_scrub(&mut self, pause: bool) {
        // Сохраняем выбор пользователя.
        self.pause_on_scrub = pause;
    }

    // Что просят для панели: авто-режим или размер, который пользователь задал вручную.
    pub fn panel_request(&self, panel: PanelId) -> PanelRequest {
        // Выбираем поле нужной панели.
        let stored = match panel {
            // Ширина библиотеки.
            PanelId::Library => self.library_width,
            // Ширина панели свойств.
            PanelId::Inspector => self.inspector_width,
            // Высота таймлайна.
            PanelId::Timeline => self.timeline_height,
        };
        // Отсутствующее значение — это авто-режим, а не размер «ноль».
        stored.map_or(PanelRequest::Auto, PanelRequest::Fixed)
    }

    // Запоминаем размер, который пользователь задал вручную: с этого момента панель не авто.
    pub fn set_panel_size(&mut self, panel: PanelId, size: f32) {
        // Пишем в поле нужной панели.
        match panel {
            // Ширина библиотеки.
            PanelId::Library => self.library_width = Some(size),
            // Ширина панели свойств.
            PanelId::Inspector => self.inspector_width = Some(size),
            // Высота таймлайна.
            PanelId::Timeline => self.timeline_height = Some(size),
        }
    }

    // Переводим настройки из версии 1: фиксированные пиксели сбрасываются в авто-режим.
    //
    // Старый файл не отличал «пользователь двигал кромку» от «размер по умолчанию», поэтому
    // сохранить из него можно только видимость панелей, масштаб и паузу при скраббинге.
    // Новую геометрию по умолчанию сброс даёт пользователю один раз.
    pub fn migrate_from_pixel_sizes(&mut self) {
        // Размеры панелей возвращаются к авто-режиму.
        self.library_width = None;
        self.inspector_width = None;
        self.timeline_height = None;
        // Файл теперь в текущем формате: при следующей записи версия уже новая.
        self.version = WORKSPACE_FORMAT_VERSION;
    }

    // Показана ли панель.
    pub fn panel_visible(&self, panel: PanelId) -> bool {
        // Читаем поле нужной панели.
        match panel {
            // Приборы стоят на месте библиотеки, даже если сама она скрыта.
            PanelId::Library => self.library_visible || self.scopes.open,
            // Видимость панели свойств.
            PanelId::Inspector => self.inspector_visible,
            // Видимость таймлайна.
            PanelId::Timeline => self.timeline_visible,
        }
    }

    // Показываем или скрываем панель.
    pub fn set_panel_visible(&mut self, panel: PanelId, visible: bool) {
        // Пишем в поле нужной панели.
        match panel {
            // Видимость библиотеки.
            PanelId::Library => {
                self.library_visible = visible;
                // Скрывают место целиком, вместе с приборами.
                self.scopes.open &= visible;
            }
            // Видимость панели свойств.
            PanelId::Inspector => self.inspector_visible = visible,
            // Видимость таймлайна.
            PanelId::Timeline => self.timeline_visible = visible,
        }
    }

    // Отдаём, какие панели показаны: скрытая панель места не занимает.
    pub fn visibility(&self) -> crate::workspace::limits::PanelVisibility {
        // Собираем видимость трёх панелей в одну структуру для расчёта компоновки.
        crate::workspace::limits::PanelVisibility {
            // Видимость библиотеки.
            library: self.library_visible,
            // Видимость панели свойств.
            inspector: self.inspector_visible,
            // Видимость таймлайна.
            timeline: self.timeline_visible,
        }
    }

    // Отдаём запросы размеров панелей: их пределы считает геометрия окна.
    pub fn requested_panels(&self) -> PanelRequests {
        // Собираем три запроса в одну структуру для расчёта пределов.
        PanelRequests {
            // Запрос ширины библиотеки.
            library: self.panel_request(PanelId::Library),
            // Запрос ширины панели свойств.
            inspector: self.panel_request(PanelId::Inspector),
            // Запрос высоты таймлайна.
            timeline: self.panel_request(PanelId::Timeline),
        }
    }

    // Имя поля с недопустимым значением: разбор такого файла отвергается.
    // Размер панели, если он задан, обязан быть конечным и положительным: ноль и «не число»
    // компоновку ломают. Отсутствующий размер допустим: это авто-режим.
    pub fn invalid_key(&self) -> Option<&'static str> {
        // Проверяем каждое числовое поле по очереди.
        if !is_valid_optional_size(self.library_width) {
            // Ширина библиотеки не годится.
            return Some("library_width");
        }
        // Проверяем ширину панели свойств.
        if !is_valid_optional_size(self.inspector_width) {
            // Ширина панели свойств не годится.
            return Some("inspector_width");
        }
        // Проверяем высоту таймлайна.
        if !is_valid_optional_size(self.timeline_height) {
            // Высота таймлайна не годится.
            return Some("timeline_height");
        }
        // Все значения допустимы.
        None
    }
}

// Проверяем заданный размер панели: отсутствие допустимо, присутствующее — конечное положительное.
fn is_valid_optional_size(size: Option<f32>) -> bool {
    // Нечисловые значения и бесконечность отвергаются: они ломают расчёт пределов.
    size.is_none_or(|value| value.is_finite() && value > 0.0)
}

const fn default_round_paths() -> bool {
    true
}

const fn default_matter_seconds() -> f32 {
    10.0
}

const fn default_keep_music() -> bool {
    true
}

const fn default_picture_picking() -> bool {
    true
}

const fn default_hover_previews() -> bool {
    true
}

/// Чаще запись мешала бы работе с большим проектом, реже — теряла бы слишком много при сбое.
pub const AUTOSAVE_SECONDS: std::ops::RangeInclusive<u32> = 5..=600;

const fn default_autosave_seconds() -> u32 {
    30
}

const fn default_autosave() -> bool {
    true
}

// Панель по умолчанию показана: скрытой панели пользователь не ожидает.
fn default_visible() -> bool {
    // Отвечаем согласием.
    true
}

// Пауза при скраббинге по умолчанию включена: тянуть плейхед во время игры неудобно.
fn default_pause_on_scrub() -> bool {
    // Отвечаем согласием.
    true
}
