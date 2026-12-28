//! Память окна: каким его оставили — размеры и видимость панелей, расстановка приборов, вид сеток и недавние проекты.
//!
//! Это не выбор человека, а привычка одного окна, поэтому хозяин у неё свой, [`Workspace`](super::Workspace). Наружу она не
//! отдаётся, второе окно её на ходу не перенимает, а лежит в том же файле, что и настройки, и под прежними именами.
use super::{
    limits::{PanelRequest, PanelRequests, PanelVisibility},
    notes::NotesView,
    recent::RecentFiles,
};
use crate::preferences::{described::described, scopes::ScopeSettings};
use serde::{Deserialize, Serialize};

described! {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct WindowMemory {
        /// Внешняя ширина левой библиотеки в точках. Без ключа кромку не двигали, и ширину считает авто-режим.
        #[setting(window())]
        pub library_width: Option<f32>,
        /// Показана ли левая библиотека.
        #[setting(window())]
        pub library_visible: bool,
        /// Внешняя ширина правой панели свойств в точках.
        #[setting(window())]
        pub inspector_width: Option<f32>,
        /// Показана ли правая панель свойств.
        #[setting(window())]
        pub inspector_visible: bool,
        /// Внешняя высота таймлайна в точках.
        #[setting(window())]
        pub timeline_height: Option<f32>,
        /// Показан ли таймлайн.
        #[setting(window())]
        pub timeline_visible: bool,
        /// Показан ли микшер справа от дорожек.
        #[setting(window())]
        pub mixer_visible: bool,
        /// Что показывает панель ключей и какой она высоты.
        #[setting(section::<KeyPanelView>())]
        pub key_panel: KeyPanelView,
        /// Сетка нот под таймлайном.
        #[setting(section::<NotesView>())]
        pub notes: NotesView,
        /// Цветовые приборы.
        #[setting(section::<ScopeSettings>())]
        pub scopes: ScopeSettings,
        /// Недавние проекты.
        #[setting(section::<RecentFiles>())]
        pub recent: RecentFiles,
    }
}

described! {
    /// Панель ключей такой, какой её оставили.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct KeyPanelView {
        /// График вместо рядов.
        #[setting(window())]
        pub curves: bool,
        /// На графике скорость, а не значение.
        #[setting(window())]
        pub speed: bool,
        /// Высота графика. Без ключа — обычная.
        #[setting(window())]
        pub height: Option<f32>,
    }
}

impl Default for WindowMemory {
    fn default() -> Self {
        Self {
            library_width: None,
            library_visible: true,
            inspector_width: None,
            inspector_visible: true,
            timeline_height: None,
            timeline_visible: true,
            mixer_visible: false,
            key_panel: KeyPanelView::default(),
            notes: NotesView::default(),
            scopes: ScopeSettings::default(),
            recent: RecentFiles::default(),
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

impl WindowMemory {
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
    pub fn visibility(&self) -> PanelVisibility {
        // Собираем видимость трёх панелей в одну структуру для расчёта компоновки.
        PanelVisibility {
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

    /// Стартовая компоновка: размеры снова считает авто-режим, панели показаны. Как настроены приборы и сетки и что открывали,
    /// к компоновке не относится и остаётся.
    pub(super) fn reset_layout(&mut self) {
        let Self {
            key_panel,
            notes,
            scopes,
            recent,
            ..
        } = std::mem::take(self);
        *self = Self {
            key_panel,
            notes,
            // Библиотека возвращается на своё место.
            scopes: ScopeSettings {
                open: false,
                ..scopes
            },
            recent,
            ..Self::default()
        };
    }

    /// Убирает размеры, с которыми панель не показать: ноль и «не число» компоновку ломают. Отдаёт имена таких полей.
    pub(super) fn drop_impossible_sizes(&mut self) -> Vec<&'static str> {
        let sizes = [
            ("library_width", &mut self.library_width),
            ("inspector_width", &mut self.inspector_width),
            ("timeline_height", &mut self.timeline_height),
        ];
        let is_possible = |size: f32| size.is_finite() && size > 0.0;
        let dropped = sizes.into_iter().filter_map(|(name, size)| {
            let impossible = size.take_if(|size| !is_possible(*size));
            impossible.map(|_| name)
        });
        dropped.collect()
    }
}
