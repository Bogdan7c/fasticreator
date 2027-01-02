//! Рабочее место окна: каким его оставили, как поделено место между панелями и каков масштаб.
//!
//! Хозяин памяти окна ([`WindowMemory`]) — он, и на диск она уходит вместе с настройками, через общего хозяина файла. Самих
//! настроек он не меняет: показывает те, что застал в начале кадра. Меняют их одной дорогой, [`SettingsHome::change_as_owner`],
//! и за кадр они у всего окна одни и те же.
use super::{
    BlackBoxSettings, KeyPanelView, NotesView, PanelId, PanelPlan, PanelRequest, SettingsHome,
    UiScale, WindowMemory, WorkspaceError, WorkspaceSettings, recent_presence::RecentPresence,
};
use crate::preferences::touched::Touched;
use crate::{
    config::LayoutConfig, preferences::scopes::ScopeSettings, session::door::DoorSettings,
    theme::ThemeChoice,
};
use egui::{Context, PanelState, Vec2, ViewportCommand};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

// Разница размеров, которая считается настоящей правкой: дрожание округления не считается.
const SIZE_EPSILON: f32 = 0.5;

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

/// Чего просят у рабочего места меню и панели. Одни просьбы — о самом окне, и исполняет их [`Workspace`], другие — о настройках, и
/// они идут общей дорогой.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceAction {
    TogglePanel(PanelId),
    /// Стартовая компоновка: размеры и видимость панелей, а с ними и масштаб.
    ResetLayout,
    ToggleMixer,
    SetScale(UiScale),
    SetTheme(ThemeChoice),
    SetPauseOnScrub(bool),
    /// Что редактор помнит о себе.
    SetBlackBox(Box<Touched<BlackBoxSettings>>),
    /// Кого пускать снаружи: каналы, адрес и пределы.
    SetDoor(Box<Touched<DoorSettings>>),
}

/// Рабочее место одного окна.
pub struct Workspace {
    home: SettingsHome,
    /// Настройки, какими их застал этот кадр.
    settings: Arc<WorkspaceSettings>,
    memory: WindowMemory,
    // Масштаб, уже отданный egui: повторно применять его не нужно.
    applied_scale: Option<UiScale>,
    /// На месте ли недавние проекты.
    presence: RecentPresence,
}

impl Workspace {
    pub fn new(home: SettingsHome) -> Self {
        Self {
            settings: home.now(),
            memory: home.memory(),
            home,
            applied_scale: None,
            presence: RecentPresence::default(),
        }
    }

    /// Начинает следить, на месте ли недавние проекты. `ring` зовут из чужого потока, когда об одном из них узнали новое.
    pub fn watch_recent(&mut self, ring: impl Fn() + Send + Sync + 'static) {
        self.presence = RecentPresence::start(ring);
        self.follow_recent();
    }

    /// Список или период проверки сменились: наблюдатель следит за нынешними.
    fn follow_recent(&self) {
        let every = u64::from(self.settings.files_checked_milliseconds);
        let every = Duration::from_millis(every);
        self.presence.follow(self.recent_projects(), every);
    }

    #[cfg(test)]
    pub fn recent_watch(&self) -> &crate::file_watch::FileWatch {
        self.presence.watch()
    }

    pub fn home(&self) -> &SettingsHome {
        &self.home
    }

    pub fn settings(&self) -> &Arc<WorkspaceSettings> {
        &self.settings
    }

    pub fn memory(&self) -> &WindowMemory {
        &self.memory
    }

    /// Берёт нынешние настройки. `Some` — с прошлого раза их сменили, и прежние отданы, чтобы было с чем сличить.
    pub fn catch_up(&mut self) -> Option<Arc<WorkspaceSettings>> {
        let now = self.home.now();
        if Arc::ptr_eq(&now, &self.settings) {
            return None;
        }
        let before = std::mem::replace(&mut self.settings, now);
        self.follow_recent();
        Some(before)
    }

    // Отдаём новую неудачу один раз: интерфейс показывает её словами и больше не повторяет.
    pub fn take_new_complaint(&mut self) -> Option<WorkspaceError> {
        self.home.take_complaint()
    }

    /// Память окна сменилась: на диск она уйдёт, когда рука остановится.
    fn remember(&self) {
        self.home.remember(&self.memory);
    }

    // Считаем план компоновки для текущего размера окна.
    pub fn plan(&self, window: Vec2, layout: &LayoutConfig) -> PanelPlan {
        // Запрошенные размеры берём из памяти окна: их и приводят к пределам окна.
        PanelPlan::for_window(
            // Размер окна задаёт пределы.
            window,
            // Геометрия окна.
            layout,
            // Что запросил пользователь: свой размер или авто-режим для каждой панели.
            self.memory.requested_panels(),
            // Скрытые панели места не занимают: их место получает центр.
            self.memory.visibility(),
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
            // Видимость из памяти окна.
            visible: self.memory.panel_visible(panel),
        }
    }

    /// Показывает спрятанную панель: в ней появилось то, что человек открыл.
    pub fn show_panel(&mut self, panel: PanelId) {
        if !self.memory.panel_visible(panel) {
            self.memory.set_panel_visible(panel, true);
            self.remember();
        }
    }

    pub fn toggle_panel(&mut self, panel: PanelId) {
        let visible = !self.memory.panel_visible(panel);
        self.memory.set_panel_visible(panel, visible);
        self.remember();
    }

    pub fn toggle_mixer(&mut self) {
        self.memory.mixer_visible = !self.memory.mixer_visible;
        self.remember();
    }

    /// Показывает, убирает или переставляет цветовые приборы.
    pub fn set_scopes(&mut self, scopes: ScopeSettings) {
        self.memory.scopes = scopes;
        self.remember();
    }

    pub fn set_key_panel(&mut self, panel: KeyPanelView) {
        self.memory.key_panel = panel;
        self.remember();
    }

    pub fn set_notes(&mut self, notes: NotesView) {
        self.memory.notes = notes;
        self.remember();
    }

    /// Проекты, которые предлагает `Open recent`, самый новый первым.
    pub fn recent_projects(&self) -> &[PathBuf] {
        self.memory.recent.listed(self.settings.recent)
    }

    /// Те из них, что показывать в меню: прячут только проект, о котором диск ответил «его нет». Сам диск здесь не спрашивают.
    pub fn recent_offered(&self) -> Vec<PathBuf> {
        let listed = self.recent_projects().iter();
        let offered = listed.filter(|path| !self.presence.is_gone(path));
        offered.cloned().collect()
    }

    /// Открытый или впервые записанный проект встаёт первым.
    pub fn remember_project(&mut self, path: &Path) {
        if self.memory.recent.note(path, self.settings.recent) {
            self.remember();
            self.follow_recent();
        }
    }

    pub fn clear_recent_projects(&mut self) {
        self.memory.recent.clear();
        self.remember();
        self.follow_recent();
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
            if !self.memory.panel_visible(panel) {
                // Переходим к следующей панели.
                continue;
            }
            // Пользовательский размер egui держит сам: сбрасывать его нельзя.
            if self.memory.panel_request(panel) != PanelRequest::Auto {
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
    pub fn observe_size(&mut self, panel: PanelId, size: f32, plan: &PanelPlan) {
        // Что просили для панели раньше: авто-режим или размер пользователя.
        let requested = self.memory.panel_request(panel);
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
            self.memory.set_panel_size(panel, size);
            // Правку нужно сохранить на диск.
            self.remember();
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

    /// Возвращает стартовую компоновку. Масштаб — тоже её часть, но он выбор человека, и вернёт его тот, кто меняет настройки.
    pub fn reset_layout(&mut self, ctx: &Context) {
        self.memory.reset_layout();
        // Забываем размеры, которые egui помнит для панелей: иначе стартовые не применятся.
        for panel in PanelId::ALL {
            ctx.data_mut(|data| data.remove::<PanelState>(panel.panel_id()));
        }
        self.remember();
    }

    /// Пишет на диск сейчас же: проверке ждать незачем.
    #[cfg(test)]
    pub fn flush(&self) {
        // Беду расскажет `take_new_complaint`.
        let _ = self.home.write_now();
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
