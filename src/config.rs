//! Модуль конфига: палитра, геометрия панелей и подписи в одном месте.
//! Правило: панели не хардкодят цвета, размеры оконных зон и весь текст — только отсюда.
//! Виджеты могут держать собственные внутренние размеры: это их локальная геометрия.

// Импортируем тип цвета из egui для описания тёмной темы.
use egui::Color32;
// Импортируем вектор для минимального размера окна.
use egui::Vec2;

// Структура тёмной темы: хранит только цвета интерфейса.
#[derive(Debug, Clone)]
// Объявляем публичную структуру темы оформления.
pub struct AppTheme {
    // Фон всего окна, почти чёрный.
    pub window_bg: Color32,
    // Фон боковых и верхних панелей, тёмно-серый.
    pub panel_bg: Color32,
    // Поднятый заголовок панели, отделённый от её содержимого.
    pub panel_header_bg: Color32,
    // Фон нижнего таймлайна, чуть светлее общего фона.
    pub timeline_bg: Color32,
    // Фон карточек библиотеки и клипов, серый посветлее.
    pub card_bg: Color32,
    // Основной текст, почти белый.
    pub text_primary: Color32,
    // Вторичный текст, приглушённый серый.
    pub text_secondary: Color32,
    // Текст и значки недоступного контрола: тусклее вторичного текста.
    pub text_disabled: Color32,
    // Акцент для кнопки экспорта и плейхеда, спокойный синий.
    pub accent: Color32,
    // Бирюзовый акцент для выбранных вкладок и меток, как в эталоне.
    pub accent_teal: Color32,
    // Кольцо клавиатурного фокуса: светлое бирюзовое, заметное на тёмных панелях.
    pub focus_ring: Color32,
    // Цвет видеоклипа на таймлайне, тёмно-синий.
    pub clip_video: Color32,
    // Цвет аудиоклипа на таймлайне, тёмно-зелёный.
    pub clip_audio: Color32,
    // Цвет текстового клипа, фиолетово-серый.
    pub clip_text: Color32,
    // Заливка вторичных кнопок в покое.
    pub surface_raised: Color32,
    // Заливка контрола под курсором.
    pub surface_hover: Color32,
    // Заливка контрола в момент нажатия.
    pub surface_pressed: Color32,
    // Заливка выбранного контрола: активная вкладка, выбранная строка.
    pub surface_selected: Color32,
    // Мягкая подсветка вкладки под курсором.
    // Рамка вторичных кнопок и полей ввода.
    pub border_control: Color32,
    // Акцент под курсором: чуть светлее спокойного.
    pub accent_hover: Color32,
    // Акцент в момент нажатия: чуть темнее спокойного.
    pub accent_pressed: Color32,
    // Текст и значки поверх акцентной заливки.
    pub on_accent: Color32,
    // Заливка активного инструмента таймлайна.
    pub tool_active_bg: Color32,
    // Дорожка выключенного тумблера.
    pub switch_off: Color32,
    // Дорожка ползунка: непройденная часть.
    pub slider_track: Color32,
    // Пройденная часть дорожки ползунка.
    pub slider_fill: Color32,
    // Кружок ползунка под курсором мыши.
    pub slider_knob: Color32,
    // Фон полей ввода: поиск строки и значение параметра.
    pub field_bg: Color32,
    // Рамка поля поиска.
    pub field_border: Color32,
    // Цвет конфликта размещения: подсветка правки, которая задевает соседа.
    //
    // Он не участвует в оформлении контролов: это сигнал о непроведённой правке,
    // поэтому у него отдельное имя, а не «ещё один акцент».
    pub conflict: Color32,
}

// Реализация значений по умолчанию для тёмной темы.
impl Default for AppTheme {
    // Возвращаем тему, похожую по компоновке, но без фирменных цветов.
    fn default() -> Self {
        // Создаём структуру с подобранными нейтральными цветами.
        Self {
            // Фон рабочей области повторяет почти чёрный холст референса.
            window_bg: Color32::from_rgb(20, 20, 20),
            panel_bg: Color32::from_rgb(38, 38, 38),
            panel_header_bg: Color32::from_rgb(49, 49, 49),
            // Подтверждённая empty surface timeline имеет тот же нейтральный тон, что панели.
            timeline_bg: Color32::from_rgb(38, 38, 38),
            card_bg: Color32::from_rgb(56, 56, 56),
            text_primary: Color32::from_rgb(242, 242, 245),
            text_secondary: Color32::from_rgb(138, 138, 144),
            // Недоступный контрол виден, но заведомо тусклее: его нельзя спутать с рабочим.
            text_disabled: Color32::from_rgb(88, 88, 94),
            accent: Color32::from_rgb(0, 201, 204),
            accent_teal: Color32::from_rgb(0, 214, 216),
            // Кольцо фокуса почти белое с бирюзовым отливом: его видно и на заливке, и на панели.
            focus_ring: Color32::from_rgb(214, 246, 248),
            clip_video: Color32::from_rgb(16, 92, 98),
            clip_audio: Color32::from_rgb(24, 58, 72),
            clip_text: Color32::from_rgb(122, 62, 58),
            // Вторичная кнопка светлее панели, но темнее подсветки.
            surface_raised: Color32::from_rgb(56, 56, 56),
            // Подсветка под курсором одна для всех серых контролов.
            surface_hover: Color32::from_rgb(65, 65, 65),
            // Нажатие темнее покоя: кнопка выглядит вдавленной.
            surface_pressed: Color32::from_rgb(44, 44, 44),
            // Выбранная вкладка светлее подсветки.
            surface_selected: Color32::from_rgb(58, 58, 64),
            // Мягкая подсветка вкладки темнее обычной подсветки.
            // Рамка контролов светлее их заливки.
            border_control: Color32::from_rgb(62, 62, 68),
            // Курсор осветляет акцент.
            accent_hover: Color32::from_rgb(20, 230, 232),
            // Нажатие притемняет акцент.
            accent_pressed: Color32::from_rgb(0, 168, 170),
            // По акценту пишем почти чёрным для контраста.
            on_accent: Color32::from_rgb(8, 16, 18),
            // Активный инструмент подсвечен тёмно-бирюзовым, а не полным акцентом.
            tool_active_bg: Color32::from_rgb(42, 64, 66),
            // Выключенный тумблер — серая дорожка.
            switch_off: Color32::from_rgb(72, 72, 78),
            // Непройденная часть дорожки темнее пройденной.
            slider_track: Color32::from_rgb(58, 58, 64),
            // Пройденная часть — светло-серая.
            slider_fill: Color32::from_rgb(168, 168, 176),
            // Кружок светлее дорожки, чтобы его было видно.
            slider_knob: Color32::from_rgb(228, 228, 232),
            // Поле ввода темнее панели, почти как холст.
            field_bg: Color32::from_rgb(18, 18, 20),
            // Рамка поиска светлее его фона.
            field_border: Color32::from_rgb(48, 48, 52),
            // Красный сигнал конфликта: заметен на тёмном таймлайне и не спорит с выбором.
            conflict: Color32::from_rgb(226, 84, 76),
        }
    }
}

// Структура размеров: ширины и высоты панелей на уровне окна.
// Виджеты могут держать собственные внутренние размеры: это их локальная геометрия.
#[derive(Debug, Clone)]
// Объявляем публичную структуру геометрии интерфейса.
pub struct LayoutConfig {
    // Высота верхней шапки окна.
    pub top_bar_height: f32,
    // Высота нижней служебной полосы статуса.
    pub status_bar_height: f32,
    // Внешние отступы, зазоры и скругление поверхностей панелей.
    pub panel_chrome: PanelChrome,
    // Авто-режим размеров: пока пользователь не двигал кромку, панели считаются по долям окна.
    pub auto_layout: AutoLayoutShares,
    // Высота строки тулбара над дорожками таймлайна.
    pub timeline_toolbar_height: f32,
    // Высота полосы горизонтальной прокрутки таймлайна.
    pub timeline_scrollbar_height: f32,
    // Высота линейки времени с метками.
    pub ruler_height: f32,
    // Высота обычной дорожки видео и аудио.
    pub track_height: f32,
    // Высота узкой дорожки текста и эффектов.
    pub narrow_track_height: f32,
    // Ширина колонки заголовков дорожек слева.
    // Колонка обязана вмещать ряд мини-кнопок заголовка: значок типа, замок, глаз,
    // громкость (у звуковых дорожек) и дополнительные действия.
    pub track_header_width: f32,
    // Минимальный размер окна, чтобы панели не схлопывались.
    pub min_window_size: Vec2,
    // Минимальная ширина левой панели при перетаскивании кромки.
    pub min_library_width: f32,
    // Минимальная ширина правой панели при перетаскивании кромки.
    pub min_inspector_width: f32,
    // Минимальная высота таймлайна при перетаскивании кромки.
    pub min_timeline_height: f32,
    // Жёсткий минимум ширины центральной зоны: ниже него превью уже не читается.
    pub min_center_width: f32,
    // Жёсткий минимум высоты центральной зоны.
    pub min_center_height: f32,
    // Максимальная сторона texture thumbnail в библиотеке: ограничивает CPU и GPU на source.
    pub library_thumbnail_long_edge: u32,
}

/// Геометрия общих рисованных элементов, в egui points (не системных пикселях).
#[derive(Debug, Clone)]
pub struct WidgetLayout {
    pub panel_header_height: f32,
    pub empty_hint_icon_size: f32,
    pub empty_hint_gap: f32,
    pub empty_hint_font_size: f32,
    pub import_tile: fasticut_ui::import_tile::ImportTileMetrics,
    pub content_gap: f32,
}

/// Внешняя «оправа» панелей: отступ от края окна, зазоры между панелями и скругление.
///
/// Значения — в egui points и целые: `egui::Margin` хранит целые числа, а эталон задаёт
/// границы по целым физическим пикселям. Числа измерены на настоящем окне (см.
/// `docs/ui-parity-measurements.md`), а не подобраны «на глаз».
///
/// Отступ окна включает 1px рамку окна эталона: у Fasticut собственной рамки нет, поэтому
/// 8px отступа и 1px рамки сливаются в один отступ одного цвета с фоном окна.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelChrome {
    /// Отступ поверхностей панелей от левого, правого и нижнего края окна.
    pub window_inset: f32,
    /// Зазор между соседними панелями по горизонтали (библиотека, превью, инспектор).
    pub gutter_x: f32,
    /// Зазор между верхней зоной и таймлайном по вертикали.
    pub gutter_y: f32,
    /// Радиус скругления углов поверхности панели.
    pub corner_radius: f32,
}

impl Default for PanelChrome {
    fn default() -> Self {
        Self {
            window_inset: 9.0,
            gutter_x: 7.0,
            gutter_y: 6.0,
            corner_radius: 6.0,
        }
    }
}

impl PanelChrome {
    /// Сколько места вокруг поверхности боковой панели занимает её оправа по ширине.
    ///
    /// Библиотека и инспектор оба имеют отступ окна с одной стороны и зазор с другой,
    /// поэтому их «внешняя» ширина больше ширины поверхности на одну и ту же величину.
    pub fn side_panel_extent(&self) -> f32 {
        self.window_inset + self.gutter_x
    }
}

/// Доли авто-режима: как панели делят окно, пока пользователь не тянул кромки.
///
/// Эталон не использует фиксированные ширины: библиотека и превью берут долю свободной
/// ширины, инспектор забирает остаток, а высота верхней зоны — долю свободной высоты.
/// Доли подогнаны по четырём размерам окна (1268×650, 1360×780, 1366×768, 1920×1080),
/// значения вне этих размеров остаются экстраполяцией и проверяются отдельно.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoLayoutShares {
    /// Доля свободной ширины библиотеки.
    pub library_share: f32,
    /// Доля свободной ширины превью; остаток достаётся инспектору.
    pub preview_share: f32,
    /// Доля свободной высоты верхней зоны; остаток достаётся таймлайну.
    pub top_zone_share: f32,
    /// Минимальная ширина поверхности библиотеки в авто-режиме.
    pub library_min_surface: f32,
    /// Минимальная ширина поверхности инспектора в авто-режиме.
    pub inspector_min_surface: f32,
}

impl Default for AutoLayoutShares {
    fn default() -> Self {
        Self {
            library_share: 0.2994,
            preview_share: 0.4229,
            top_zone_share: 0.5427,
            library_min_surface: 398.0,
            inspector_min_surface: 368.0,
        }
    }
}

impl Default for WidgetLayout {
    fn default() -> Self {
        Self {
            panel_header_height: 28.0,
            empty_hint_icon_size: 14.0,
            empty_hint_gap: 10.0,
            empty_hint_font_size: 12.0,
            import_tile: fasticut_ui::import_tile::ImportTileMetrics::default(),
            content_gap: 8.0,
        }
    }
}

// Реализация значений по умолчанию для геометрии.
impl Default for LayoutConfig {
    // Возвращаем размеры, повторяющие компоновку оригинала по пропорциям.
    fn default() -> Self {
        // Создаём структуру с конкретными пикселями для окна 1600x900.
        Self {
            // Шапка окна фиксированной высоты.
            top_bar_height: 36.0,
            // Служебная полоса статуса тонкая.
            status_bar_height: 20.0,
            // Поверхности панелей и зазоры между ними повторяют замеры эталона.
            panel_chrome: PanelChrome::default(),
            // Доли авто-режима выведены из замеров эталона на четырёх размерах окна.
            auto_layout: AutoLayoutShares::default(),
            timeline_toolbar_height: 36.0,
            // Полоса прокрутки тонкая: она не должна отнимать место у дорожек.
            timeline_scrollbar_height: 12.0,
            ruler_height: 22.0,
            track_height: 52.0,
            narrow_track_height: 32.0,
            track_header_width: 112.0,
            // Минимум совпадает с суммой стартовых панелей и центра, иначе макет развалится.
            min_window_size: Vec2::new(1200.0, 640.0),
            // Левая панель может стать заметно уже стартовой, но не превратиться в полоску.
            min_library_width: 180.0,
            // Правая панель свойств уже почти не читается: ниже этого не тянем.
            min_inspector_width: 200.0,
            // Таймлайн ниже этого перестаёт показывать дорожки и линейку.
            min_timeline_height: 120.0,
            // Жёсткие минимумы центра: меньше превью уже не показывает кадр.
            min_center_width: 160.0,
            min_center_height: 160.0,
            // Thumbnail остаётся достаточно чёткой для сетки, но не растёт до размера project output.
            library_thumbnail_long_edge: 320,
        }
    }
}

// Реализация проверок для геометрии.
impl LayoutConfig {
    // Ширина центральной зоны, к которой стремится компоновка: превью должно читаться.
    pub const TARGET_CENTER_WIDTH: f32 = 360.0;
    // Порог прилипания таймлайна в экранных точках.
    //
    // Порог хранится в точках, а не во времени: он про руку пользователя, поэтому при любом
    // масштабе «почти попал» означает одно и то же расстояние на экране. Восемь точек — примерно
    // ширина полосы захвата края плашки, то есть привычная зона попадания.
    pub const TIMELINE_SNAP_THRESHOLD_PX: f32 = 8.0;
    // Доля ширины окна, которую центр забирает себе, если окно узкое.
    pub const CENTER_SHARE: f32 = 0.3;
    // Доля ширины окна, больше которой боковая панель не может отнять даже в минимуме.
    pub const SIDE_MIN_SHARE: f32 = 0.25;
    // Доля высоты окна, больше которой таймлайн не может отнять даже в минимуме.
    pub const TIMELINE_MIN_SHARE: f32 = 0.4;
    // Высота центральной зоны, к которой стремится компоновка.
    pub const TARGET_CENTER_HEIGHT: f32 = 320.0;
}

// Структура подписей: весь текст интерфейса в одном месте.
#[derive(Debug, Clone)]
// Объявляем публичную структуру текстов.
pub struct UiCopy {
    // Название приложения без чужой торговой марки.
    pub app_name: String,
    // Название проекта по умолчанию.
    pub project_name: String,
}

// Реализация значений по умолчанию для подписей.
impl Default for UiCopy {
    // Возвращаем нейтральные английские строки.
    fn default() -> Self {
        // Создаём структуру с безопасными названиями.
        Self {
            // Используем Fasticut вместо чужого бренда.
            app_name: String::from("Fasticut"),
            // Проект без названия, пользователь переименует сам.
            project_name: String::from("Untitled"),
        }
    }
}

/// До общего producer wake (S27) незавершённая фоновая работа получает
/// bounded следующий кадр. Интервал не является таймером playback или timeout.
#[derive(Debug, Clone)]
pub struct BackgroundProgressConfig {
    pub poll_interval: std::time::Duration,
    /// Помощник экспорта будит окно сам. Этот редкий кадр нужен, чтобы заметить зависшего.
    pub export_check_interval: std::time::Duration,
}

impl Default for BackgroundProgressConfig {
    fn default() -> Self {
        Self {
            poll_interval: std::time::Duration::from_millis(16),
            export_check_interval: std::time::Duration::from_millis(500),
        }
    }
}

/// Правила, по которым файлы становятся материалом монтажа.
#[derive(Debug, Clone)]
pub struct MediaConfig {
    /// У картинки нет своей длительности: столько она занимает на таймлайне.
    pub still_duration: std::time::Duration,
    /// Длина стоп-кадра, вставленного на месте курсора.
    pub freeze_duration: std::time::Duration,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            still_duration: std::time::Duration::from_secs(5),
            freeze_duration: std::time::Duration::from_secs(2),
        }
    }
}

/// Параметры native-окна и восстановления поверхности. Живут в конфиге, а не в
/// shell-коде, чтобы владелец мог менять бюджеты в одном месте и проверять их.
#[derive(Debug, Clone, PartialEq)]
pub struct ShellConfig {
    /// Логический размер окна при старте, если CLI не задал `--window`.
    pub start_window_size: Vec2,
    /// Через сколько повторять кадр, пропущенный из-за временного отказа surface.
    /// Полную wake/idle политику вводит S27.
    pub surface_retry_delay: std::time::Duration,
    /// Сколько колесо должно молчать, чтобы прокрутка без явного конца считалась законченной.
    pub wheel_quiet_time: std::time::Duration,
    /// Сколько подряд кадров можно потерять из-за отказа surface (Lost/Timeout/
    /// Validation/неудачный reconfigure), прежде чем это станет фатальной ошибкой.
    /// Окклюзия окна сюда не входит: она ждёт события окна, а не повторов.
    pub max_consecutive_surface_failures: u32,
    /// Предел ожидания уже отправленных GPU-команд перед разрушением устройства.
    pub gpu_drain_timeout: std::time::Duration,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            start_window_size: Vec2::new(1360.0, 780.0),
            surface_retry_delay: std::time::Duration::from_millis(16),
            wheel_quiet_time: std::time::Duration::from_millis(150),
            // 300 повторов по 16 мс ~ 5 секунд непрерывного отказа: дольше это уже не сбой кадра.
            max_consecutive_surface_failures: 300,
            gpu_drain_timeout: std::time::Duration::from_secs(5),
        }
    }
}

/// Причина, по которой значения [`ShellConfig`] нельзя использовать.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellConfigError {
    /// Стартовый размер окна не конечен или не положителен.
    InvalidStartWindowSize(Vec2),
    /// Нулевая задержка превратила бы повтор кадра в busy loop.
    ZeroSurfaceRetryDelay,
    /// Нулевой лимит сделал бы фатальным первый же пропущенный кадр.
    ZeroSurfaceFailureLimit,
    /// Нулевое ожидание GPU не даёт отправленным командам завершиться.
    ZeroGpuDrainTimeout,
}

impl std::fmt::Display for ShellConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStartWindowSize(size) => write!(
                f,
                "shell.start_window_size must be finite and positive, got {size:?}"
            ),
            Self::ZeroSurfaceRetryDelay => write!(f, "shell.surface_retry_delay must be > 0"),
            Self::ZeroSurfaceFailureLimit => {
                write!(f, "shell.max_consecutive_surface_failures must be > 0")
            }
            Self::ZeroGpuDrainTimeout => write!(f, "shell.gpu_drain_timeout must be > 0"),
        }
    }
}

impl std::error::Error for ShellConfigError {}

impl ShellConfig {
    /// Проверяет значения до создания окна: ошибка конфигурации не должна всплыть
    /// позже как зависание или мгновенный fatal.
    pub fn validate(&self) -> Result<(), ShellConfigError> {
        let size = self.start_window_size;
        if !(size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0) {
            return Err(ShellConfigError::InvalidStartWindowSize(size));
        }
        if self.surface_retry_delay.is_zero() {
            return Err(ShellConfigError::ZeroSurfaceRetryDelay);
        }
        if self.max_consecutive_surface_failures == 0 {
            return Err(ShellConfigError::ZeroSurfaceFailureLimit);
        }
        if self.gpu_drain_timeout.is_zero() {
            return Err(ShellConfigError::ZeroGpuDrainTimeout);
        }
        Ok(())
    }
}

// Корневой конфиг: собирает тему, геометрию и тексты вместе.
#[derive(Debug, Clone, Default)]
// Объявляем публичную структуру всего конфига.
pub struct AppConfig {
    pub background: BackgroundProgressConfig,
    /// Native-окно и восстановление surface; проверяется `ShellConfig::validate`.
    pub shell: ShellConfig,
    /// Правила вставки материала в монтаж.
    pub media: MediaConfig,
    // Общие widget tokens не дублируются в панели и painter-крейте.
    pub widget_layout: WidgetLayout,
    // Вложенная тёмная тема оформления.
    pub theme: AppTheme,
    // Вложенная геометрия панелей.
    pub layout: LayoutConfig,
    // Вложенные подписи интерфейса.
    pub copy: UiCopy,
}

// Тесты конфига: проверяем, что defaults не ломают макет.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля конфига.
    use super::*;
    // Проверяем, что жёсткий минимум центра ниже целевого размера: иначе предел был бы вывернут.
    #[test]
    fn center_minimum_stays_below_target() {
        // Создаём геометрию по умолчанию.
        let layout = LayoutConfig::default();
        // Минимум ширины обязан быть строго меньше целевой ширины центра.
        assert!(layout.min_center_width < LayoutConfig::TARGET_CENTER_WIDTH);
        // Минимум высоты обязан быть строго меньше целевой высоты центра.
        assert!(layout.min_center_height < LayoutConfig::TARGET_CENTER_HEIGHT);
    }
    // Проверяем, что минимальные размеры панелей и центра влезают в минимальное окно.
    #[test]
    fn minimum_panels_fit_minimum_window() {
        // Создаём геометрию по умолчанию.
        let layout = LayoutConfig::default();
        // Считаем минимальную занятую ширину: две боковые панели и жёсткий минимум центра.
        let used_width =
            layout.min_library_width + layout.min_inspector_width + layout.min_center_width;
        // Утверждаем, что минимум окна выдерживает эту сумму.
        assert!(used_width <= layout.min_window_size.x);
        // Считаем минимальную занятую высоту: шапка, статус, таймлайн и минимум центра.
        let used_height = layout.top_bar_height
            + layout.status_bar_height
            + layout.min_timeline_height
            + layout.min_center_height;
        // Утверждаем, что минимум окна выдерживает эту сумму.
        assert!(used_height <= layout.min_window_size.y);
    }
    // Defaults совпадают с прежними жёстко зашитыми значениями и проходят проверку.
    #[test]
    fn shell_defaults_keep_previous_values_and_validate() {
        let shell = ShellConfig::default();
        assert_eq!(shell.start_window_size, Vec2::new(1360.0, 780.0));
        assert_eq!(
            shell.surface_retry_delay,
            std::time::Duration::from_millis(16)
        );
        assert_eq!(shell.gpu_drain_timeout, std::time::Duration::from_secs(5));
        assert_eq!(shell.validate(), Ok(()));
    }

    // Каждое недопустимое значение даёт своё типизированное отклонение.
    #[test]
    fn shell_config_rejects_invalid_values() {
        let base = ShellConfig::default();
        let bad_size = ShellConfig {
            start_window_size: Vec2::new(f32::NAN, 780.0),
            ..base.clone()
        };
        assert!(matches!(
            bad_size.validate(),
            Err(ShellConfigError::InvalidStartWindowSize(_))
        ));
        let negative = ShellConfig {
            start_window_size: Vec2::new(-1.0, 780.0),
            ..base.clone()
        };
        assert!(matches!(
            negative.validate(),
            Err(ShellConfigError::InvalidStartWindowSize(_))
        ));
        let delay = ShellConfig {
            surface_retry_delay: std::time::Duration::ZERO,
            ..base.clone()
        };
        assert_eq!(
            delay.validate(),
            Err(ShellConfigError::ZeroSurfaceRetryDelay)
        );
        let limit = ShellConfig {
            max_consecutive_surface_failures: 0,
            ..base.clone()
        };
        assert_eq!(
            limit.validate(),
            Err(ShellConfigError::ZeroSurfaceFailureLimit)
        );
        let drain = ShellConfig {
            gpu_drain_timeout: std::time::Duration::ZERO,
            ..base
        };
        assert_eq!(drain.validate(), Err(ShellConfigError::ZeroGpuDrainTimeout));
    }

    // Проверяем, что название не содержит чужую марку.
    #[test]
    // Тест нейтральности названия приложения.
    fn app_name_has_no_foreign_brand() {
        // Создаём тексты по умолчанию.
        let copy = UiCopy::default();
        // Приводим название к нижнему регистру для проверки.
        let lower = copy.app_name.to_lowercase();
        // Утверждаем, что там нет слова capcut.
        assert!(!lower.contains("capcut"));
    }
}
