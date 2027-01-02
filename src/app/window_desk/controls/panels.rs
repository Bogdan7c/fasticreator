//! В каких панелях стоят управления каждого действия и как открыть панель.
//!
//! Таблицу рядом никто не сочиняет: её сверяет обход управлений, и строка, которой окно не подтвердило, его роняет.
use super::super::super::EditorApp;
use crate::{
    library::LibraryTab,
    preferences::{SettingsPage, scopes::ScopeSettings},
    ui::inspector,
    widgets::deed,
    workspace::PanelId,
};
use egui::Context;
use protocol::window::FindControls;
use std::{collections::BTreeMap, sync::LazyLock};

/// Строка: имя действия, а за ним его панели. Первая — та, которую откроют человеку.
pub(in crate::app) const TABLE: &str = include_str!("panels.txt");

static PANELS: LazyLock<BTreeMap<&str, Vec<&str>>> = LazyLock::new(|| {
    let rows = TABLE.lines().filter_map(|row| row.split_once('\t'));
    rows.map(|(name, panels)| (name, panels.split(' ').collect()))
        .collect()
});

/// Где бывает управление этого действия. Назвали панель — только она. Пусто — в окне его нет.
pub(super) fn of(wanted: &FindControls) -> Vec<&'static str> {
    let panels = PANELS.get(wanted.operation.as_str()).into_iter().flatten();
    let named = wanted.panel.as_deref();
    let panels = panels.filter(|panel| named.is_none_or(|named| named == **panel));
    panels.copied().collect()
}

/// Панель словами для человека: «Inspector › Video».
pub(super) fn words(panel: &str) -> String {
    let parts = panel.split('/').map(|part| {
        let part = part.replace('_', " ");
        let mut letters = part.chars();
        let first = letters.next().map(|own| own.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    });
    parts.collect::<Vec<_>>().join(" › ")
}

impl EditorApp {
    /// Открывает панель той же дорогой, что и рука. Монтажа и выделения это не касается. Вопросы и то, что открывают с места, так не открыть.
    pub(super) fn open_panel(&mut self, panel: &str, context: &Context) {
        let (panel, section) = panel
            .split_once('/')
            .map_or((panel, None), |(panel, section)| (panel, Some(section)));
        let is_it = |label: &str| section == Some(deed::section_word(label).as_str());
        match panel {
            "library" => {
                let tab = LibraryTab::ALL.iter().find(|tab| is_it(tab.label()));
                if let Some(tab) = tab.filter(|tab| **tab != self.state.library.tab) {
                    self.state.library.select_tab(*tab);
                }
                // Приборы стоят на месте библиотеки.
                let scopes = self.workspace.memory().scopes;
                if scopes.open {
                    self.set_scopes(
                        ScopeSettings {
                            open: false,
                            ..scopes
                        },
                        context,
                    );
                }
                self.workspace.show_panel(PanelId::Library);
            }
            "inspector" => {
                if let Some(section) = section {
                    inspector::open_tab(context, section);
                }
                self.workspace.show_panel(PanelId::Inspector);
            }
            "timeline" => {
                if self.state.tables.open_table().is_some() {
                    self.close_table();
                }
                self.workspace.show_panel(PanelId::Timeline);
            }
            "settings" => {
                if let Some(page) = SettingsPage::ALL.iter().find(|page| is_it(page.label())) {
                    self.state.settings.page = *page;
                }
                self.open_settings();
            }
            "scopes" => {
                let scopes = self.workspace.memory().scopes;
                self.set_scopes(
                    ScopeSettings {
                        open: true,
                        ..scopes
                    },
                    context,
                );
            }
            "export" => self.open_export(),
            "project_settings" => self.open_project_settings(),
            // Шапка, строка состояния и просмотр видны всегда.
            _ => {}
        }
    }
}
