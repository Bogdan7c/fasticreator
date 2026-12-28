//! Владелец настроек рабочего пространства: компоновка окна, её запись на диск и масштаб.
//!
//! Границы слоя:
//! - настройки рабочего пространства — это не документ: файл проекта их не содержит;
//! - правила геометрии живут в [`limits`] и не зависят от egui: их проверяют тесты без окна;
//! - формат файла живёт в [`store`] и [`settings`]: владелец знает только «прочитать» и «записать»;
//! - применение настроек к окну (масштаб, минимальный размер окна) делает владелец,
//!   потому что он же отвечает за их согласованность.
//!
//! Правки копятся и уходят на диск с короткой задержкой: перетаскивание кромки панели
//! не должно писать файл на каждое движение мыши.

// Подмодуль авто-режима: как окно делится между панелями, пока кромки не двигали.
pub mod auto_layout;
/// Что редактор помнит о себе.
pub mod black_box;
mod black_box_file;
// Подмодуль геометрии компоновки: размеры панелей и пределы, которые защищают центр.
pub mod limits;
pub mod render_cache;
// Подмодуль настроек рабочего пространства: поля файла и их значения по умолчанию.
pub mod settings;
// Подмодуль файла настроек: чтение, проверка и безопасная запись.
pub mod originals;
/// Лёгкие копии тяжёлых файлов.
pub mod proxies;
pub mod recent;
pub mod storage;
pub mod store;
// Как искать предметы.
mod charts;
mod history;
pub mod noise;
pub mod notes;
pub mod object_masks;
pub mod occupied;
pub mod smooth;
pub mod sound_graphs;
mod tables;
mod templates;
pub mod tracking;
mod variants;

// Подмодуль тестов рабочего пространства: собирается только для cargo test.
#[cfg(test)]
mod tests;
// Переход со старого формата с фиксированными пикселями на авто-режим.
#[cfg(test)]
mod migration_tests;
// Переименование каталога настроек не должно потерять прежнюю компоновку пользователя.
#[cfg(test)]
mod branding_tests;

// Отдаём наружу геометрию компоновки: её применяют панели окна.
pub use limits::{PanelPlan, PanelRequest, PanelVisibility};
// Отдаём наружу настройки, имена панелей и масштаб интерфейса.
use crate::saving::Autosaving;
use crate::session::door::DoorSettings;
pub use black_box::{BlackBoxSettings, Detail, usual_folder as usual_diagnostics_folder};
pub use render_cache::{FrameChoice, FrameScale, RenderCacheSettings};
#[cfg(test)]
pub(crate) use settings::PitchSettings;
pub use settings::{KeyPanelSettings, PanelId, UiScale, WorkspaceSettings};
use std::path::{Path, PathBuf};
// Отдаём наружу итог чтения и причины отказа при работе с файлом настроек.
pub use crate::preferences::{
    DetailSettings, FrameFormatSettings, FrameSnapSettings, KeepCare, ProxyWish, RecordingSettings,
    scopes,
};
pub use noise::NoiseSettings;
pub use notes::{NoteGrid, NoteSettings};
pub use object_masks::{CutoutOrder, ObjectMaskSettings};
pub use occupied::{OccupiedChoice, OccupiedSettings};
pub use originals::OriginalsSettings;
pub use proxies::{ProxyChoice, ProxyMeasure, ProxySettings, ProxySize};
pub use smooth::SmoothSettings;
pub use storage::{KeepFor, StorageSettings};
pub use tracking::{DropPlace, HiddenFace, NetworkUse, TrackingSettings};
pub use variants::VariantSettings;

pub use store::{LoadOutcome, WorkspaceError, WorkspaceStore};

// Импортируем геометрию окна: минимальный размер окна зависит от масштаба интерфейса.
use crate::config::LayoutConfig;
use crate::spoken::gaps::GapRules;
use crate::theme::ThemeChoice;
// Импортируем контекст egui: владелец отдаёт ему масштаб и забывает размеры панелей.
use egui::{Context, Vec2, ViewportCommand};
// Импортируем состояние панели egui: в нём лежит размер, который пользователь натянул мышью.
use egui::PanelState;

// Задержка перед записью настроек: быстрые правки склеиваются в одну запись.
const WRITE_DELAY_SECONDS: f64 = 1.0;
// Разница размеров, которая считается настоящей правкой: дрожание округления не считается.
const SIZE_EPSILON: f32 = 0.5;

// Действие меню Layout: компоновка меняется только им, как документ — действиями редактора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceAction {
    // Показать или скрыть панель.
    TogglePanel(PanelId),
    // Выбрать масштаб интерфейса.
    SetScale(UiScale),
    /// Выбрать тёмную или светлую тему либо следовать за рабочим столом.
    SetTheme(ThemeChoice),
    // Вернуть стартовую компоновку.
    ResetLayout,
    // Включить или выключить паузу при скраббинге.
    SetPauseOnScrub(bool),
    /// Показать или спрятать микшер.
    ToggleMixer,
    /// Показать, убрать или переставить цветовые приборы.
    SetScopes(scopes::ScopeSettings),
    /// Что редактор помнит о себе.
    SetBlackBox(Box<BlackBoxSettings>),
    /// Кого пускать снаружи: каналы, адрес и пределы.
    SetDoor(Box<DoorSettings>),
}

// Что панель получает от владельца настроек на этот кадр.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelSlot {
    // Размер панели, который она просит у egui при первом показе.
    pub size: f32,
    // Пределы, за которые панель не пустит перетаскивание кромки.
    pub range: egui::Rangef,
    // Показана ли панель: скрытая панель освобождает место соседям.
    pub visible: bool,
}

// Владелец настроек рабочего пространства.
pub struct Workspace {
    // Текущие настройки: их читают панели и меню Layout.
    settings: WorkspaceSettings,
    // Место файла настроек: путь, чтение и запись.
    store: WorkspaceStore,
    // Момент, когда изменённые настройки можно записать; `None` означает «писать нечего».
    pending_at: Option<f64>,
    /// Часы последнего кадра: от них отсчитывается задержка записи.
    clock: f64,
    // Последняя неудача чтения или записи: интерфейс обязан её показать.
    complaint: Option<WorkspaceError>,
    // Показана ли эта неудача словами: чтобы не повторять её в каждом кадре.
    complaint_reported: bool,
    // Масштаб, уже отданный egui: повторно применять его не нужно.
    applied_scale: Option<UiScale>,
}

// Реализация владельца настроек.
impl Workspace {
    // Читаем настройки из файла и продолжаем работу даже при отказе чтения.
    pub fn load(store: WorkspaceStore, layout: &LayoutConfig) -> Self {
        // Читаем файл: исход различает первый запуск, успех и отказ.
        let (settings, complaint) = match store.load(layout) {
            // Файла нет: работаем на стартовых значениях и молчим, это обычный первый запуск.
            LoadOutcome::Missing(settings) => (settings, None),
            // Файл прочитан: работаем на настройках пользователя.
            LoadOutcome::Loaded(settings) => (settings, None),
            // Файл отвергнут: значения стартовые, а причину покажет интерфейс.
            LoadOutcome::Rejected { settings, error } => (settings, Some(error)),
        };
        // Собираем владельца: масштаб ещё не отдан egui, поэтому он равен `None`.
        Self {
            // Настройки рабочего пространства.
            settings,
            // Место файла настроек.
            store,
            // Записывать пока нечего.
            pending_at: None,
            clock: 0.0,
            // Причина отказа чтения, если файл не принят.
            complaint,
            // Причина ещё не показана: это сделает первый кадр.
            complaint_reported: false,
            // Масштаб ещё не применён.
            applied_scale: None,
        }
    }

    // Отдаём текущие настройки на чтение: панели и меню берут значения отсюда.
    pub fn settings(&self) -> &WorkspaceSettings {
        // Возвращаем настройки без изменяемого доступа.
        &self.settings
    }

    // Отдаём новую неудачу один раз: интерфейс показывает её словами и больше не повторяет.
    pub fn take_new_complaint(&mut self) -> Option<WorkspaceError> {
        // Причины нет: показывать нечего.
        if self.complaint_reported {
            // Причина уже показана.
            return None;
        }
        // Берём причину и отмечаем, что она показана.
        let complaint = self.complaint.clone();
        // Новая причина считается показанной: повторять её в каждом кадре незачем.
        self.complaint_reported = complaint.is_some();
        // Отдаём причину интерфейсу.
        complaint
    }

    // Считаем план компоновки для текущего размера окна.
    pub fn plan(&self, window: Vec2, layout: &LayoutConfig) -> PanelPlan {
        // Запрошенные размеры берём из настроек: их и приводят к пределам окна.
        PanelPlan::for_window(
            // Размер окна задаёт пределы.
            window,
            // Геометрия окна.
            layout,
            // Что запросил пользователь: свой размер или авто-режим для каждой панели.
            self.settings.requested_panels(),
            // Скрытые панели места не занимают: их место получает центр.
            self.settings.visibility(),
        )
    }

    // Отдаём панели её размер, пределы и видимость.
    pub fn slot(&self, panel: PanelId, plan: &PanelPlan) -> PanelSlot {
        // Собираем всё, что нужно панели этого кадра.
        PanelSlot {
            // Размер, посчитанный под текущее окно.
            size: plan.size(panel),
            // Пределы, за которые не пустит перетаскивание.
            range: plan.range(panel),
            // Видимость из настроек.
            visible: self.settings.panel_visible(panel),
        }
    }

    /// Показывает спрятанную панель: в ней появилось то, что человек открыл.
    pub fn show_panel(&mut self, panel: PanelId, ctx: &Context) {
        if !self.settings.panel_visible(panel) {
            self.settings.set_panel_visible(panel, true);
            self.mark_pending(ctx);
        }
    }

    // Исполняем действие меню Layout: компоновка меняется только им.
    pub fn apply(&mut self, action: WorkspaceAction, ctx: &Context, layout: &LayoutConfig) {
        // Разбираем, что именно попросил пользователь.
        match action {
            WorkspaceAction::SetDoor(door) => {
                self.settings.door = *door;
                self.mark_pending(ctx);
            }
            WorkspaceAction::SetBlackBox(black_box) => {
                self.settings.black_box = *black_box;
                self.mark_pending(ctx);
            }
            // Переключение видимости панели.
            WorkspaceAction::TogglePanel(panel) => {
                // Новое состояние обратно текущему.
                let visible = !self.settings.panel_visible(panel);
                // Записываем новое состояние в настройки.
                self.settings.set_panel_visible(panel, visible);
                // Правку нужно сохранить на диск.
                self.mark_pending(ctx);
            }
            // Выбор масштаба интерфейса.
            WorkspaceAction::SetScale(scale) => {
                // Записываем выбранный масштаб в настройки.
                self.settings.scale = scale;
                // Масштаб применится в этом же кадре: владелец сравнивает его с уже отданным.
                self.mark_pending(ctx);
            }
            // Возврат к стартовой компоновке.
            WorkspaceAction::ResetLayout => {
                // Сбрасываем настройки и забываем размеры, которые помнит egui.
                self.reset_layout(ctx, layout);
            }
            // Пауза при скраббинге: настройка не влияет на окно, но её нужно сохранить.
            WorkspaceAction::SetTheme(theme) => {
                self.settings.theme = theme;
                self.mark_pending(ctx);
            }
            WorkspaceAction::ToggleMixer => {
                self.settings.mixer_visible = !self.settings.mixer_visible;
                self.mark_pending(ctx);
            }
            WorkspaceAction::SetScopes(scopes) => {
                self.settings.scopes = scopes;
                self.mark_pending(ctx);
            }
            WorkspaceAction::SetPauseOnScrub(pause) => {
                // Записываем выбор пользователя в настройки.
                self.settings.set_pause_on_scrub(pause);
                // Правку нужно сохранить на диск.
                self.mark_pending(ctx);
            }
        }
    }

    /// Выбор автосохранения переживает перезапуск. Запись уходит на ближайшем кадре.
    pub fn remember_autosave(&mut self, wanted: Autosaving, now: f64) {
        self.settings.autosave = wanted.is_on;
        // Дольше предела число не бывает: срок уже прижат к нему.
        self.settings.autosave_seconds = wanted.every.as_secs().try_into().unwrap_or(u32::MAX);
        self.pending_at = Some(now);
    }

    /// Проекты, которые предлагает `Open recent`, самый новый первым.
    pub fn recent_projects(&self) -> &[PathBuf] {
        self.settings.recent.listed()
    }

    /// Открытый или впервые записанный проект встаёт первым. Запись уходит на ближайшем кадре.
    pub fn remember_project(&mut self, path: &Path) {
        if self.settings.recent.note(path) {
            self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
        }
    }

    pub fn clear_recent_projects(&mut self, now: f64) {
        self.settings.recent.clear();
        self.pending_at = Some(now);
    }

    /// Выбор «показывать эффект под мышью» переживает перезапуск.
    pub fn toggle_hover_previews(&mut self) {
        self.settings.hover_previews = !self.settings.hover_previews;
        // Начало отсчёта часов кадра: этот срок уже наступил.
        self.pending_at = Some(0.0);
    }

    /// Выбор «выделять щелчком по картинке» переживает перезапуск.
    pub fn toggle_picture_picking(&mut self) {
        self.settings.picture_picking = !self.settings.picture_picking;
        self.pending_at = Some(0.0);
    }

    /// Избранные эффекты переживают перезапуск.
    pub fn remember_favorite_effects(&mut self, names: Vec<String>) {
        self.settings.favorite_effects = names;
        // Начало отсчёта часов кадра: этот срок уже наступил.
        self.pending_at = Some(0.0);
    }

    /// Выбор модели речи переживает перезапуск. Запись уходит на ближайшем кадре.
    pub fn remember_speech_model(&mut self, id: String) {
        self.settings.speech_model = Some(id);
        // Начало отсчёта часов кадра: этот срок уже наступил.
        self.pending_at = Some(0.0);
    }

    /// Выбор «музыка остаётся целой» переживает перезапуск.
    pub fn toggle_keep_music(&mut self) {
        self.settings.keep_music = !self.settings.keep_music;
        self.pending_at = Some(0.0);
    }

    /// Выбор «путь идёт плавно» переживает перезапуск.
    pub fn toggle_round_paths(&mut self) {
        self.settings.round_paths = !self.settings.round_paths;
        self.pending_at = Some(0.0);
    }

    /// Выбор «в кадре липнет» переживает перезапуск.
    pub fn toggle_frame_snap(&mut self) {
        self.settings.frame_snap = self.settings.frame_snap.reversed();
        self.pending_at = Some(0.0);
    }

    /// Вид панели ключей. Запись ждёт, пока её перестанут тянуть.
    pub fn set_key_panel(&mut self, panel: KeyPanelSettings) {
        self.settings.key_panel = panel;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Вид сетки нот. Запись ждёт, пока её перестанут тянуть.
    pub fn set_notes(&mut self, notes: NoteSettings) {
        self.settings.notes = notes;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Сколько перемен ветки показать сразу, как если бы так стояло в файле.
    #[cfg(test)]
    pub(crate) fn pretend_variants(&mut self, variants: VariantSettings) {
        self.settings.variants = variants;
    }

    /// Будто эти пределы чужих программ прочитаны из файла настроек: своих полей в окне у них нет.
    #[cfg(test)]
    pub(crate) fn pretend_clients(&mut self, clients: crate::session::ClientSettings) {
        self.settings.clients = clients;
    }

    /// Будто эти границы частот прочитаны из файла настроек: своего поля в окне у них нет.
    #[cfg(test)]
    pub(crate) fn pretend_pitch(&mut self, pitch: settings::PitchSettings) {
        self.settings.pitch = pitch;
    }

    /// Будто эта длина новой воды прочитана из файла настроек: своего поля в окне у неё нет.
    #[cfg(test)]
    pub(crate) fn pretend_matter_seconds(&mut self, seconds: f32) {
        self.settings.matter_seconds = seconds;
    }

    /// Длина новых появлений и уходов. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_motion_seconds(&mut self, seconds: Option<f32>) {
        self.settings.motion_seconds = seconds;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Как записывать движение рукой. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_recording(&mut self, settings: RecordingSettings) {
        self.settings.recording = settings;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Правила поиска пауз переживают перезапуск. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_gap_rules(&mut self, rules: GapRules) {
        self.settings.gaps = rules.into();
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Как вырезать предметы и чем их поправлять. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_object_masks(&mut self, settings: ObjectMaskSettings) {
        self.settings.object_masks = settings;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Как искать предметы. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_detail(&mut self, settings: DetailSettings) {
        self.settings.detail = settings;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    pub fn set_noise(&mut self, settings: NoiseSettings) {
        self.settings.noise = settings;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    pub fn set_smooth_motion(&mut self, settings: SmoothSettings) {
        self.settings.smooth_motion = settings;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Как искать предметы. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_tracking(&mut self, tracking: TrackingSettings) {
        self.settings.tracking = tracking;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Как считать кадры впрок. Запись ждёт, пока поле перестанут тянуть.
    pub fn set_render_cache(&mut self, render_cache: RenderCacheSettings) {
        self.settings.render_cache = render_cache;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Каким файлам и как делать лёгкие копии.
    pub fn set_proxies(&mut self, proxies: ProxySettings) {
        self.settings.proxies = proxies;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Как проверять отрезок по исходникам.
    pub fn set_originals(&mut self, originals: OriginalsSettings) {
        self.settings.originals = originals;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Что делать с клипом, под которым занято.
    pub fn set_occupied(&mut self, occupied: OccupiedSettings) {
        self.settings.occupied = occupied;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    /// Где лежит кеш и сколько ему можно занять.
    pub fn set_storage(&mut self, storage: StorageSettings) {
        self.settings.storage = storage;
        self.pending_at = Some(self.clock + WRITE_DELAY_SECONDS);
    }

    // Заставляем авто-панели следовать за планом: egui помнит размер панели между кадрами и
    // игнорирует `default_size`, поэтому без этого авто-панель не менялась бы вместе с окном,
    // а `observe_size` принял бы её старый размер за правку пользователя.
    //
    // Вызывается до показа панелей. Панели с размером пользователя не трогаем: их размер egui
    // помнит и держит в пределах плана сам.
    pub fn sync_auto_panels(&self, plan: &PanelPlan, ctx: &Context) {
        // Проходим по всем панелям: у каждой свой запрос размера.
        for panel in PanelId::ALL {
            // Скрытая панель размера не занимает, а её запомненный размер вернётся при показе.
            if !self.settings.panel_visible(panel) {
                // Переходим к следующей панели.
                continue;
            }
            // Пользовательский размер egui держит сам: сбрасывать его нельзя.
            if self.settings.panel_request(panel) != PanelRequest::Auto {
                // Переходим к следующей панели.
                continue;
            }
            // Запомненный размер есть только после первого показа панели.
            let Some(state) = PanelState::load(ctx, panel.panel_id()) else {
                // Первый кадр: панель и так возьмёт размер плана.
                continue;
            };
            // Размер уже равен плану: окно не менялось, и сбрасывать нечего.
            if (panel_axis_size(&state, panel) - plan.size(panel)).abs() <= SIZE_EPSILON {
                // Переходим к следующей панели.
                continue;
            }
            // План изменился: забываем старый размер, и панель возьмёт новый из `default_size`.
            ctx.data_mut(|data| data.remove::<PanelState>(panel.panel_id()));
        }
    }

    // Замечаем размер панели после кадра: его мог изменить пользователь, потянув кромку.
    pub fn observe_size(&mut self, panel: PanelId, size: f32, plan: &PanelPlan, ctx: &Context) {
        // Что просили для панели раньше: авто-режим или размер пользователя.
        let requested = self.settings.panel_request(panel);
        // Размер, который мы сами предложили панели после приведения к пределам окна.
        let planned = plan.size(panel);
        // Панель получила ровно предложенное: либо правки не было, либо её сузили наши пределы.
        // В обоих случаях это не выбор пользователя, и запоминать его нельзя:
        // иначе узкое окно навсегда обрезало бы панель, выбранную в широком.
        let untouched_or_squeezed = (planned - size).abs() <= SIZE_EPSILON;
        // Панель вышла за свои пределы: egui сжал её из-за нехватки места, а не пользователь.
        let outside_limits = !plan.range(panel).contains(size);
        // Настоящая правка отличается от того, что записано в настройках. Авто-режим ничего не
        // записывал, поэтому любое отличие от плана (оно проверено выше) — выбор пользователя.
        let changed = match requested {
            // Авто-панель: записанного размера нет, сравнивать не с чем.
            PanelRequest::Auto => true,
            // Размер пользователя: правка — это заметное отличие от записанного.
            PanelRequest::Fixed(stored) => (stored - size).abs() > SIZE_EPSILON,
        };
        // Запоминаем только настоящую правку пользователя внутри допустимых пределов.
        if changed && !untouched_or_squeezed && !outside_limits {
            // Записываем новый размер панели.
            self.settings.set_panel_size(panel, size);
            // Правку нужно сохранить на диск.
            self.mark_pending(ctx);
        }
    }

    // Отдаём egui масштаб интерфейса и согласованный с ним минимальный размер окна.
    pub fn apply_scale(&mut self, ctx: &Context, layout: &LayoutConfig) {
        // Масштаб берём из настроек.
        let scale = self.settings.scale;
        // Повторно применять тот же масштаб незачем: egui держит его в своих опциях.
        if self.applied_scale == Some(scale) {
            // Ничего не меняем в этом кадре.
            return;
        }
        // Отдаём egui множитель масштаба: он умножается на плотность экрана.
        ctx.set_zoom_factor(scale.factor());
        // Минимальный размер окна задан в точках обычного масштаба: при увеличении масштаба
        // его нужно уменьшить, иначе окно нельзя будет сузить на небольшом экране.
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(
            // Делим минимальный размер окна на множитель масштаба.
            layout.min_window_size / scale.factor(),
        ));
        // Запоминаем применённый масштаб.
        self.applied_scale = Some(scale);
    }

    // Пишем настройки, когда правки устоялись.
    pub fn tick(&mut self, now: f64) {
        self.clock = now;
        // Если писать нечего, ждать тоже нечего.
        let Some(due_at) = self.pending_at else {
            // Выходим без обращения к диску.
            return;
        };
        // Пока задержка не прошла, правки могут продолжиться.
        if now < due_at {
            // Ждём дальше.
            return;
        }
        // Задержка прошла: пишем настройки на диск.
        self.flush();
    }

    // Пишем настройки немедленно: при закрытии окна ждать задержку некому.
    pub fn flush(&mut self) {
        // Без ожидающей записи делать нечего.
        if self.pending_at.is_none() {
            // Выходим без обращения к диску.
            return;
        }
        // Снимаем ожидание: повторная запись не нужна.
        self.pending_at = None;
        // Пишем настройки и запоминаем исход.
        match self.store.save(&self.settings) {
            // Успешная запись снимает прежнюю жалобу на запись.
            Ok(()) => {
                // Причина отказа больше не актуальна.
                self.complaint = None;
                // Показывать нечего.
                self.complaint_reported = true;
            }
            // Отказ сохраняем: интерфейс скажет, что компоновка не сохранена.
            Err(error) => {
                // Запоминаем причину отказа.
                self.complaint = Some(error);
                // Отмечаем её как непоказанную: первый кадр расскажет о ней словами.
                self.complaint_reported = false;
            }
        }
    }

    // Возвращаем стартовую компоновку: значения из конфига и забытые размеры панелей.
    fn reset_layout(&mut self, ctx: &Context, layout: &LayoutConfig) {
        // Возвращаем стартовые значения из геометрии окна. Остальное — не компоновка.
        self.settings = WorkspaceSettings {
            theme: self.settings.theme,
            autosave: self.settings.autosave,
            autosave_seconds: self.settings.autosave_seconds,
            hover_previews: self.settings.hover_previews,
            picture_picking: self.settings.picture_picking,
            favorite_effects: std::mem::take(&mut self.settings.favorite_effects),
            speech_model: self.settings.speech_model.take(),
            keep_music: self.settings.keep_music,
            round_paths: self.settings.round_paths,
            frame_snap: self.settings.frame_snap,
            frame_formats: std::mem::take(&mut self.settings.frame_formats),
            motion_seconds: self.settings.motion_seconds,
            matter_seconds: self.settings.matter_seconds,
            drawings: self.settings.drawings,
            tables: self.settings.tables,
            charts: self.settings.charts.clone(),
            templates: self.settings.templates.clone(),
            key_panel: self.settings.key_panel,
            notes: self.settings.notes,
            variants: self.settings.variants,
            gaps: self.settings.gaps,
            tracking: std::mem::take(&mut self.settings.tracking),
            smooth_motion: self.settings.smooth_motion,
            sound_graphs: self.settings.sound_graphs,
            noise: self.settings.noise,
            detail: self.settings.detail,
            object_masks: std::mem::take(&mut self.settings.object_masks),
            storage: std::mem::take(&mut self.settings.storage),
            render_cache: self.settings.render_cache,
            originals: self.settings.originals,
            history: self.settings.history,
            clients: self.settings.clients,
            door: self.settings.door.clone(),
            occupied: self.settings.occupied,
            recent: std::mem::take(&mut self.settings.recent),
            proxies: std::mem::take(&mut self.settings.proxies),
            // Библиотека возвращается на место, а выбор приборов остаётся.
            scopes: scopes::ScopeSettings {
                open: false,
                ..self.settings.scopes
            },
            ..WorkspaceSettings::from_layout(layout)
        };
        // Забываем размеры, которые egui помнит для панелей: иначе стартовые не применятся.
        for panel in PanelId::ALL {
            // Убираем запомненный размер конкретной панели.
            ctx.data_mut(|data| data.remove::<PanelState>(panel.panel_id()));
        }
        // Правку нужно сохранить на диск.
        self.mark_pending(ctx);
    }

    // Отмечаем, что настройки изменились и их нужно записать.
    fn mark_pending(&mut self, ctx: &Context) {
        // Момент записи считается по часам кадра, а не по системным часам: так поведение
        // одинаково в окне и в headless-тесте.
        let now = ctx.input(|input| input.time);
        // Назначаем запись через короткую задержку после последней правки.
        self.pending_at = Some(now + WRITE_DELAY_SECONDS);
        // Окно должно проснуться к моменту записи: иначе запись отложится до следующего ввода.
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(WRITE_DELAY_SECONDS));
    }
}

// Считаем размер панели по её оси: ширина у боковых панелей, высота у таймлайна.
// Размер внешний, вместе с оправой: именно так его измеряет egui и так его хранят настройки.
pub fn panel_axis_size(state: &PanelState, panel: PanelId) -> f32 {
    // Ось зависит от того, к какому краю окна прижата панель.
    match panel {
        // Боковые панели измеряются по ширине.
        PanelId::Library | PanelId::Inspector => state.size().x,
        // Таймлайн измеряется по высоте.
        PanelId::Timeline => state.size().y,
    }
}
