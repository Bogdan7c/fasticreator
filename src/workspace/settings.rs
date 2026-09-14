//! Настройки рабочего пространства: то, что пользователь настроил в окне, а не в проекте.
//!
//! Здесь живут размеры и видимость панелей и масштаб интерфейса. Это не содержимое документа:
//! тот же проект можно открыть на другом экране с другой компоновкой, и файл проекта от этого
//! меняться не должен. Поэтому настройки рабочего пространства хранятся отдельным файлом.
//!
//! Значения по умолчанию берутся из [`LayoutConfig`], а не пишутся здесь второй раз:
//! геометрия окна задаётся в одном месте.

// Импортируем разбор и запись TOML: файл настроек читает и правит человек.
use serde::{Deserialize, Serialize};

// Импортируем геометрию окна: стартовые размеры панелей приходят оттуда.
use crate::config::LayoutConfig;

// Версия формата файла настроек: чужая версия отвергается, а не читается наугад.
pub const WORKSPACE_FORMAT_VERSION: u32 = 1;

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
    pub fn panel_id(self) -> eframe::egui::Id {
        // Номера совпадают с теми, что стояли у панелей раньше: состояние окна не теряется.
        eframe::egui::Id::new(match self {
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
    // Ширина левой библиотеки в точках интерфейса.
    #[serde(default = "default_library_width")]
    pub library_width: f32,
    // Показана ли левая библиотека.
    #[serde(default = "default_visible")]
    pub library_visible: bool,
    // Ширина правой панели свойств в точках интерфейса.
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    // Показана ли правая панель свойств.
    #[serde(default = "default_visible")]
    pub inspector_visible: bool,
    // Высота таймлайна в точках интерфейса.
    #[serde(default = "default_timeline_height")]
    pub timeline_height: f32,
    // Показан ли таймлайн.
    #[serde(default = "default_visible")]
    pub timeline_visible: bool,
    // Ставить ли воспроизведение на паузу, когда пользователь тянет плейхед.
    //
    // Настройка рабочего пространства, а не проекта: она про то, как человек работает с окном,
    // и тот же проект на другой машине должен открываться с привычным ему поведением.
    #[serde(default = "default_pause_on_scrub")]
    pub pause_on_scrub: bool,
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
    // Собираем стартовую компоновку из геометрии окна.
    pub fn from_layout(layout: &LayoutConfig) -> Self {
        // Заполняем каждое поле стартовым значением из конфига.
        Self {
            // Текущая версия формата.
            version: WORKSPACE_FORMAT_VERSION,
            // Масштаб по умолчанию системный.
            scale: UiScale::default(),
            // Стартовая ширина библиотеки.
            library_width: layout.left_width,
            // Панели по умолчанию показаны.
            library_visible: true,
            // Стартовая ширина панели свойств.
            inspector_width: layout.right_width,
            // Панель свойств по умолчанию показана.
            inspector_visible: true,
            // Стартовая высота таймлайна.
            timeline_height: layout.timeline_height,
            // Таймлайн по умолчанию показан.
            timeline_visible: true,
            // Пауза при скраббинге включена: так ведут себя настольные редакторы.
            pause_on_scrub: default_pause_on_scrub(),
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

    // Размер панели по её оси: ширина для боковых панелей, высота для таймлайна.
    pub fn panel_size(&self, panel: PanelId) -> f32 {
        // Выбираем поле нужной панели.
        match panel {
            // Ширина библиотеки.
            PanelId::Library => self.library_width,
            // Ширина панели свойств.
            PanelId::Inspector => self.inspector_width,
            // Высота таймлайна.
            PanelId::Timeline => self.timeline_height,
        }
    }

    // Записываем размер панели.
    pub fn set_panel_size(&mut self, panel: PanelId, size: f32) {
        // Пишем в поле нужной панели.
        match panel {
            // Ширина библиотеки.
            PanelId::Library => self.library_width = size,
            // Ширина панели свойств.
            PanelId::Inspector => self.inspector_width = size,
            // Высота таймлайна.
            PanelId::Timeline => self.timeline_height = size,
        }
    }

    // Показана ли панель.
    pub fn panel_visible(&self, panel: PanelId) -> bool {
        // Читаем поле нужной панели.
        match panel {
            // Видимость библиотеки.
            PanelId::Library => self.library_visible,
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
            PanelId::Library => self.library_visible = visible,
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

    // Отдаём запрошенные размеры панелей: их пределы считает геометрия окна.
    pub fn requested_sizes(&self) -> crate::workspace::limits::PanelSizes {
        // Собираем три размера в одну структуру для расчёта пределов.
        crate::workspace::limits::PanelSizes {
            // Ширина библиотеки.
            library: self.library_width,
            // Ширина панели свойств.
            inspector: self.inspector_width,
            // Высота таймлайна.
            timeline: self.timeline_height,
        }
    }

    // Имя поля с недопустимым значением: разбор такого файла отвергается.
    // Размер панели обязан быть конечным и положительным: ноль и «не число» компоновку ломают.
    pub fn invalid_key(&self) -> Option<&'static str> {
        // Проверяем каждое числовое поле по очереди.
        if !is_valid_size(self.library_width) {
            // Ширина библиотеки не годится.
            return Some("library_width");
        }
        // Проверяем ширину панели свойств.
        if !is_valid_size(self.inspector_width) {
            // Ширина панели свойств не годится.
            return Some("inspector_width");
        }
        // Проверяем высоту таймлайна.
        if !is_valid_size(self.timeline_height) {
            // Высота таймлайна не годится.
            return Some("timeline_height");
        }
        // Все значения допустимы.
        None
    }
}

// Проверяем размер панели: конечное положительное число.
fn is_valid_size(size: f32) -> bool {
    // Нечисловые значения и бесконечность отвергаются: они ломают расчёт пределов.
    size.is_finite() && size > 0.0
}

// Стартовая ширина библиотеки из геометрии окна.
fn default_library_width() -> f32 {
    // Берём значение из единственного источника геометрии.
    LayoutConfig::default().left_width
}

// Стартовая ширина панели свойств из геометрии окна.
fn default_inspector_width() -> f32 {
    // Берём значение из единственного источника геометрии.
    LayoutConfig::default().right_width
}

// Стартовая высота таймлайна из геометрии окна.
fn default_timeline_height() -> f32 {
    // Берём значение из единственного источника геометрии.
    LayoutConfig::default().timeline_height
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
