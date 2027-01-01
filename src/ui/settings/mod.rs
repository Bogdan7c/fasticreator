//! Окно настроек редактора: слева страницы, справа ручки выбранной.
//!
//! Окно ничего не меняет само: оно показывает настройки и возвращает просьбы. Файл настроек
//! принадлежит `workspace`, кеш — `engine::cache_care`.
mod detail;
pub(crate) mod diagnostics;
mod general;
mod models;
mod noise;
mod object_masks;
mod playback;
mod proxies;
mod render_cache;
pub(crate) mod returns;
pub(in crate::ui) mod rows;
mod smooth_motion;
pub(crate) mod storage;
mod timeline;
mod tracking;

use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    engine::{cache_care::CacheKind, format_trials::FormatTrials},
    preferences::touched::Touched,
    state::{
        settings_window::{Measuring, RecipeCheck, SettingsPage, SettingsWindow},
        track_tool::NetworkView,
    },
    theme::{fonts, shape::CONTROL_RADIUS},
    ui::{
        anchor,
        connections::{self, ConnectionsAction, ConnectionsView},
        inspector::TrackRequest,
    },
    widgets::dialog::dialog,
    workspace::{
        DetailSettings, NoiseSettings, ObjectMaskSettings, OccupiedSettings, OriginalsSettings,
        ProxySettings, RenderCacheSettings, Setting, SmoothSettings, StorageSettings,
        TrackingSettings, UnsavedWorkSettings, VoiceSettings, WorkspaceAction, WorkspaceSettings,
    },
};
use egui::{
    Align, Align2, FontId, Id, Layout, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType,
};
use model_store::Catalogue;
use std::path::Path;

const SIZE: Vec2 = Vec2::new(760.0, 480.0);
const PAGES_WIDTH: f32 = 150.0;
const PAGE_ROW: f32 = 32.0;
const GAP: f32 = 22.0;

/// Ширина окна настроек: правее неё не должно выходить ничего.
#[cfg(test)]
pub const fn width() -> f32 {
    SIZE.x
}

/// Просьбы окна настроек.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsAction {
    Workspace(WorkspaceAction),
    ToggleAutosave,
    SetAutosavePeriod(std::time::Duration),
    ToggleHoverPreviews,
    TogglePicturePicking,
    ToggleKeepMusic,
    ToggleRoundPaths,
    ToggleFrameSnap,
    /// Длина новых появлений и уходов; `None` — у каждого движения своя.
    SetMotionSeconds(Option<f32>),
    SetUnsavedWork(Touched<UnsavedWorkSettings>),
    SetVoice(Touched<VoiceSettings>),
    SetTracking(Touched<TrackingSettings>),
    SetObjectMasks(Touched<ObjectMaskSettings>),
    SetDetail(Touched<DetailSettings>),
    SetNoise(Touched<NoiseSettings>),
    SetSmoothMotion(Touched<SmoothSettings>),
    Track(TrackRequest),
    SetRenderCache(Touched<RenderCacheSettings>),
    /// Пробовать все форматы заново.
    MeasureFormats,
    SetStorage(Touched<StorageSettings>),
    SetOriginals(Touched<OriginalsSettings>),
    SetOccupied(Touched<OccupiedSettings>),
    ChooseCacheFolder,
    UseUsualCacheFolder,
    ClearCache(CacheKind),
    SetProxies(Touched<ProxySettings>),
    /// Пробовать запись копий, какой её описали.
    TryProxyFormat,
    Diagnostics(diagnostics::DiagnosticsAction),
    Connections(ConnectionsAction),
    /// Вернуть этим настройкам обычные значения.
    Return(Vec<&'static Setting>),
}

/// Что окно читает в одном кадре.
pub struct SettingsView<'a> {
    pub settings: &'a WorkspaceSettings,
    pub network: &'a NetworkView,
    /// Из каких нейросетей можно выбирать.
    pub models: &'a Catalogue,
    pub formats: &'a FormatTrials,
    /// Идут ли пробы форматов.
    pub measuring: Option<Measuring>,
    /// Последняя проба записи копий.
    pub check: Option<RecipeCheck>,
    /// Папка, с которой работает этот запуск, и папка, которая будет после перезапуска.
    pub cache_home: &'a Path,
    pub next_cache_home: &'a Path,
    /// Только когда открыта страница «Diagnostics».
    pub diagnostics: Option<&'a diagnostics::DiagnosticsView>,
    /// Только когда открыта страница «Connections».
    pub connections: Option<ConnectionsView<'a>>,
}

/// Рисует окно поверх редактора и возвращает его просьбы.
pub fn show(
    ui: &mut Ui,
    window: &mut SettingsWindow,
    config: &AppConfig,
    view: &SettingsView<'_>,
) -> Vec<SettingsAction> {
    if !window.is_open() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let modal = dialog(Id::new("settings_window"), config).show(ui.ctx(), |body| {
        let (whole, _) = body.allocate_exact_size(SIZE, Sense::hover());
        let (pages, page) = whole.split_left_right_at_x(whole.left() + PAGES_WIDTH);
        let down = Layout::top_down(Align::Min);
        let mut side = body.new_child(UiBuilder::new().max_rect(pages).layout(down));
        show_pages(&mut side, window, config);
        let line = egui::Stroke::new(1.0, config.theme.panel_edge);
        body.painter()
            .vline(page.left() + GAP / 2.0, whole.y_range(), line);
        let mut page = page;
        page.min.x += GAP;
        let mut content = body.new_child(UiBuilder::new().max_rect(page).layout(down));
        content.label(fonts::strong(
            window.page.label(),
            15.0,
            config.theme.text_primary,
        ));
        content.add_space(10.0);
        // Беды приходят на страницу сами, когда человек уже целится в ручку под ними.
        let rows_come_by_themselves = window.page == SettingsPage::Diagnostics;
        if rows_come_by_themselves {
            anchor::begin(content.ctx());
        }
        let shown = content.available_rect_before_wrap();
        let room = content.make_persistent_id("settings_page_room");
        let area = ScrollArea::vertical()
            .id_salt(window.page.label())
            .show(&mut content, |list| {
                let top = list.cursor().top();
                let (page, settings) = (window.page, view.settings);
                let returned = returns::on_page(list, page, settings, |list| {
                    deed::leading(list, &["settings.set"], |list| {
                        show_current_page(list, window, config, view, &mut actions)
                    });
                });
                if !returned.is_empty() {
                    actions.push(SettingsAction::Return(returned));
                }
                if rows_come_by_themselves {
                    anchor::leave_room(list, room);
                }
                Rect::from_min_size(Pos2::new(list.min_rect().left(), top), list.min_size())
            });
        if rows_come_by_themselves {
            let watched = anchor::Watched {
                scroll: area.id,
                room,
                content: area.inner,
                shown,
            };
            anchor::hold_watched(&content, &watched);
        }
    });
    if modal.should_close() {
        window.close();
    }
    actions
}

/// Ручки выбранной страницы.
fn show_current_page(
    list: &mut Ui,
    window: &mut SettingsWindow,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    match window.page {
        SettingsPage::General => general::show(list, config, view, actions),
        SettingsPage::Timeline => timeline::show(list, config, view, actions),
        SettingsPage::Playback => playback::show(list, config, view, actions),
        SettingsPage::RenderCache => {
            render_cache::show(list, config, view, actions);
        }
        SettingsPage::Proxies => proxies::show(list, config, view, actions),
        SettingsPage::Tracking => tracking::show(list, config, view, actions),
        SettingsPage::ObjectMasks => {
            object_masks::show(list, config, view, actions);
        }
        SettingsPage::Detail => detail::show(list, config, view, actions),
        SettingsPage::Noise => noise::show(list, config, view, actions),
        SettingsPage::SmoothMotion => {
            smooth_motion::show(list, config, view, actions);
        }
        SettingsPage::Diagnostics => deed::leading(list, deed::OWNER_ONLY, |list| {
            diagnostics::show(list, config, view, actions);
        }),
        SettingsPage::Connections => {
            if let Some(connections) = view.connections {
                let settings = &view.settings.door;
                let page = &mut window.connections;
                let asked = deed::leading(list, deed::OWNER_ONLY, |list| {
                    connections::show(list, config, settings, connections, page)
                });
                actions.extend(asked);
            }
        }
        SettingsPage::Storage => {
            storage::show(list, config, view, window.cache, actions);
        }
    }
}

fn show_pages(ui: &mut Ui, window: &mut SettingsWindow, config: &AppConfig) {
    let theme = &config.theme;
    ui.label(fonts::strong("Settings", 16.0, theme.text_primary));
    ui.add_space(10.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    for page in SettingsPage::ALL {
        let is_current = window.page == page;
        let size = Vec2::new(ui.available_width(), PAGE_ROW);
        let (rect, row) = ui.allocate_exact_size(size, Sense::click());
        row.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, true, is_current, page.label())
        });
        let fill = if is_current {
            Some(theme.surface_selected)
        } else {
            (row.hovered() || row.has_focus()).then_some(theme.surface_hover)
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, CONTROL_RADIUS, fill);
        }
        let color = if is_current {
            theme.text_primary
        } else {
            theme.text_secondary
        };
        ui.painter().text(
            rect.left_center() + Vec2::new(10.0, 0.0),
            Align2::LEFT_CENTER,
            page.label(),
            FontId::proportional(13.0),
            color,
        );
        // Список форматов меряют, как только его открыли.
        let row = match page {
            SettingsPage::RenderCache => row.leads_to(&["cache.measure"]),
            _ => row,
        };
        if row.clicked() {
            window.page = page;
        }
    }
}
