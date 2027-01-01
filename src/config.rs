//! Модуль конфига: тема, геометрия панелей и подписи в одном месте.
//! Правило: панели не хардкодят цвета, размеры оконных зон и весь текст — только отсюда.
//! Виджеты могут держать собственные внутренние размеры: это их локальная геометрия.

/// Цвета живут отдельно: две палитры и роли описаны в [`crate::theme`].
pub use crate::theme::AppTheme;
// Импортируем вектор для минимального размера окна.
use crate::model::time::Time;
use egui::Vec2;

// Структура размеров: ширины и высоты панелей на уровне окна.
// Виджеты могут держать собственные внутренние размеры: это их локальная геометрия.
#[derive(Debug, Clone)]
// Объявляем публичную структуру геометрии интерфейса.
pub struct LayoutConfig {
    /// Насколько проступает спрятанное маской, пока её поправляют: от нуля до единицы.
    pub hidden_by_mask_share: f32,
    // Высота верхней шапки окна.
    pub top_bar_height: f32,
    // Высота нижней служебной полосы статуса.
    pub status_bar_height: f32,
    // Внешние отступы, зазоры и скругление поверхностей панелей.
    pub panel_chrome: PanelChrome,
    pub connections: ConnectionsLayout,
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
    /// Ширина плитки эффекта в точках: вдвое больше места на панели, для чётких экранов.
    pub effect_tile_width: u32,
    pub motion_path: MotionPathLayout,
    pub curves: CurvesLayout,
    pub notes: NotesLayout,
    pub inspector_rows: InspectorRowsLayout,
    /// На что указывают чужие программы.
    pub pointing: PointingLayout,
    pub works: WorksLayout,
    pub variants: VariantsLayout,
    /// Знак на клипе, у которого что-то держится на прежнем видео.
    pub former_mark: FormerMarkLayout,
}

/// Знак в углу клипа.
#[derive(Debug, Clone)]
pub struct FormerMarkLayout {
    pub side: f32,
    /// Отступ от краёв клипа.
    pub inset: f32,
}

/// Как сжимаются ряды инспектора в узкой панели.
#[derive(Debug, Clone)]
pub struct InspectorRowsLayout {
    /// Ползунок такой длины ещё не заставляет названия ужиматься.
    pub roomy_slider: f32,
    /// Короче этого ползунок не рисуется: остаётся одно число.
    pub shortest_slider: f32,
    /// Уже этого столбец названий не делается.
    pub narrowest_label: f32,
}

/// Меню веток в шапке и панель «Take changes».
#[derive(Debug, Clone)]
pub struct VariantsLayout {
    pub menu_width: f32,
    /// Выше этого список веток прокручивается.
    pub menu_height: f32,
    /// Дальше этого имя ветки на кнопке в шапке обрезается.
    pub button_text: f32,
    /// Отступ ветки, которая выросла не из главной, и дел под строкой меню.
    pub indent: f32,
    /// Строка объекта и строка одной его перемены.
    pub object_row: f32,
    pub change_row: f32,
    /// Сторона галочки.
    pub tick: f32,
    /// Обводка клипа на таймлайне и штрих с пробелом у убранного.
    pub mark: f32,
    pub dash: [f32; 2],
}

/// То, на что указала чужая программа, и подпись об этом в служебной полосе.
#[derive(Debug, Clone)]
pub struct PointingLayout {
    /// Рамка вокруг указанного и её штрих с пробелом.
    pub line: f32,
    pub dash: [f32; 2],
    /// Ярлык с именем программы: высота, буквы и ширина, дальше которой имя обрезается.
    pub tag: f32,
    pub tag_text: f32,
    pub tag_width: f32,
    /// Кнопки подписи ниже обычных: полоса узкая.
    pub button: f32,
    pub button_text: f32,
    /// Доля свободного места полосы, которую подпись занимает, пока рядом стоит сообщение.
    pub beside_notice: f32,
}

/// Работы, которых ждёт человек, в служебной полосе. Кнопки у них те же, что у подписи о чужой программе.
#[derive(Debug, Clone)]
pub struct WorksLayout {
    /// Дальше этого слова обрезаются.
    pub width: f32,
    pub gap: f32,
    /// Сделанное быстрее в полосе не мелькает.
    pub appears_after: std::time::Duration,
}

/// Сетка нот под дорожками.
#[derive(Debug, Clone)]
pub struct NotesLayout {
    /// Высота строк, пока её не меняли, и наименьшая.
    pub height: f32,
    pub least_height: f32,
    /// Высота строки одной ноты.
    pub row: f32,
    /// Полоса у правого края ноты, за которую тянут её длину.
    pub edge: f32,
    /// Ближе этого линии сетки сливаются, и рисуются только доли покрупнее.
    pub least_step: f32,
}

/// График анимации под тулбаром таймлайна.
#[derive(Debug, Clone)]
pub struct CurvesLayout {
    /// Высота, пока её не меняли, и наименьшая.
    pub height: f32,
    pub least_height: f32,
    /// Пустое поле сверху и снизу: крайние ключи и усы видны целиком.
    pub margin: f32,
    /// С какого расстояния мышь попадает по кривой, ключу и усу.
    pub reach: f32,
    /// С какого расстояния ус и ключ прилипают к ровному месту.
    pub magnet: f32,
    pub tip_radius: f32,
}

/// Путь клипа и точка его вращения поверх кадра. Всё в точках окна: от увеличения кадра размер
/// ручек не зависит.
#[derive(Debug, Clone)]
pub struct MotionPathLayout {
    pub line_width: f32,
    /// Насколько далеко от линии её ещё можно схватить.
    pub line_reach: f32,
    /// То же у точки, уса и точки вращения: область захвата больше того, что нарисовано.
    pub point_reach: f32,
    pub whisker_radius: f32,
    pub frame_dot_radius: f32,
    /// Точки кадров теснее этого не показываются: скорость по ним уже не прочесть.
    pub frame_dot_gap: f32,
    pub pivot_radius: f32,
    /// Булавка, которой картинка приколота.
    pub pin_radius: f32,
}

/// Геометрия общих рисованных элементов, в egui points (не системных пикселях).
#[derive(Debug, Clone)]
pub struct WidgetLayout {
    pub panel_header_height: f32,
    pub empty_hint_icon_size: f32,
    pub empty_hint_gap: f32,
    pub empty_hint_font_size: f32,
    pub import_tile: fasticreator_ui::import_tile::ImportTileMetrics,
    pub content_gap: f32,
}

/// Списки прав и ролей на странице подключений.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConnectionsLayout {
    /// Ширина списка пределов отданного и поля своего предела.
    pub limit_width: f32,
    pub own_limit_width: f32,
    /// Ширина списка ролей в карточке программы.
    pub role_width: f32,
    /// Просветы перед группой прав, перед списком ролей и между карточками ролей.
    pub group_gap: f32,
    pub list_gap: f32,
    pub card_gap: f32,
    /// Кегли заголовка списка и названий внутри него.
    pub heading_size: f32,
    pub name_size: f32,
}

impl Default for ConnectionsLayout {
    fn default() -> Self {
        Self {
            limit_width: 150.0,
            own_limit_width: 90.0,
            role_width: 250.0,
            group_gap: 8.0,
            list_gap: 12.0,
            card_gap: 6.0,
            heading_size: 14.0,
            name_size: 13.0,
        }
    }
}

/// Внешняя «оправа» панелей: отступ от края окна, зазоры между панелями и скругление.
///
/// Значения — в egui points и целые: `egui::Margin` хранит целые числа, а граница по целому
/// пикселю чёткая.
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
            corner_radius: 10.0,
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
/// Фиксированных ширин нет: библиотека и превью берут долю свободной ширины, инспектор забирает остаток, а высота верхней зоны — долю свободной высоты.
/// Доли проверены на четырёх размерах окна: 1268×650, 1360×780, 1366×768, 1920×1080.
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
            panel_header_height: 32.0,
            empty_hint_icon_size: crate::theme::shape::TOOL_ICON,
            empty_hint_gap: 8.0,
            empty_hint_font_size: 12.0,
            import_tile: fasticreator_ui::import_tile::ImportTileMetrics::default(),
            content_gap: 8.0,
        }
    }
}

// Реализация значений по умолчанию для геометрии.
impl Default for LayoutConfig {
    fn default() -> Self {
        // Создаём структуру с конкретными пикселями для окна 1600x900.
        Self {
            // Шапка окна фиксированной высоты.
            top_bar_height: 44.0,
            // Видно, что добавить, но готовый край ещё различим.
            hidden_by_mask_share: 0.4,
            // Служебная полоса статуса тонкая.
            status_bar_height: 24.0,
            panel_chrome: PanelChrome::default(),
            connections: ConnectionsLayout::default(),
            auto_layout: AutoLayoutShares::default(),
            timeline_toolbar_height: 40.0,
            // Полоса прокрутки тонкая: она не должна отнимать место у дорожек.
            timeline_scrollbar_height: 12.0,
            ruler_height: 24.0,
            track_height: 58.0,
            narrow_track_height: 34.0,
            track_header_width: 132.0,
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
            effect_tile_width: 224,
            motion_path: MotionPathLayout {
                line_width: 1.5,
                line_reach: 6.0,
                point_reach: 11.0,
                whisker_radius: 3.5,
                frame_dot_radius: 1.2,
                frame_dot_gap: 5.0,
                pivot_radius: 5.0,
                pin_radius: 5.0,
            },
            curves: CurvesLayout {
                height: 200.0,
                least_height: 90.0,
                margin: 16.0,
                reach: 7.0,
                magnet: 6.0,
                tip_radius: 4.0,
            },
            notes: NotesLayout {
                height: 180.0,
                least_height: 72.0,
                row: 18.0,
                edge: 7.0,
                least_step: 7.0,
            },
            inspector_rows: InspectorRowsLayout {
                roomy_slider: 56.0,
                shortest_slider: 24.0,
                narrowest_label: 60.0,
            },
            former_mark: FormerMarkLayout {
                side: 16.0,
                inset: 3.0,
            },
            variants: VariantsLayout {
                menu_width: 250.0,
                menu_height: 420.0,
                button_text: 150.0,
                indent: 24.0,
                object_row: 28.0,
                change_row: 26.0,
                tick: 16.0,
                mark: 2.0,
                dash: [4.0, 3.0],
            },
            works: WorksLayout {
                width: 340.0,
                gap: 8.0,
                appears_after: std::time::Duration::from_millis(400),
            },
            pointing: PointingLayout {
                line: 2.0,
                dash: [7.0, 4.0],
                tag: 15.0,
                tag_text: 10.0,
                tag_width: 110.0,
                button: 18.0,
                button_text: 11.0,
                beside_notice: 0.6,
            },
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
            // Используем Fasticreator вместо чужого бренда.
            app_name: String::from("Fasticreator"),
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
    /// Как часто смотреть, не решился ли сам собой вопрос, с которым закрывают окно. Ответ человека виден сразу, а этот срок — для свёрнутого окна.
    pub question_check_interval: std::time::Duration,
    /// Как часто обновлять открытую страницу «Diagnostics».
    pub diagnostics_interval: std::time::Duration,
    /// Сколько плеер должен простоять на кадре, прежде чем на нём ищут поверхности.
    pub surface_settle: std::time::Duration,
    /// Как часто смотреть на личные файлы и папки человека, пока система молчит. О переменах она рассказывает сама, и тогда смотрят в темпе, который назван
    /// ниже; этот срок — на случай потерянной новости. Сетевой папки он не касается: о чужой правке там не расскажут, и смотрят на неё всё время в темпе ниже.
    pub quiet_check_interval: std::time::Duration,
    /// Как часто заглядывать в папку эффектов, пока в ней что-то меняется. Правка файла видна через два обхода.
    pub effect_folder_interval: std::time::Duration,
    /// Как часто заглядывать в папку шаблонов, пока в ней что-то меняется. Новый файл виден через два обхода.
    pub template_check_interval: std::time::Duration,
    /// Сколько мышь стоит на плитке эффекта, прежде чем он появится в просмотре.
    pub hover_preview_delay: std::time::Duration,
    /// Сколько ждать следующей перемены настроек, прежде чем записать файл: ползунок под рукой пишет его один раз.
    pub settings_write_delay: std::time::Duration,
    /// Дольше этого перемена настроек файла не ждёт, хоть бы за ней всё время шли новые.
    pub settings_write_deadline: std::time::Duration,
    /// Как часто смотреть на файл настроек, пока его пишет кто-то другой. Чужая правка видна через два взгляда.
    pub settings_check_interval: std::time::Duration,
    /// Не чаще этого рассказывать другим программам, что настройки сменились.
    pub settings_news_interval: std::time::Duration,
}

impl Default for BackgroundProgressConfig {
    fn default() -> Self {
        Self {
            poll_interval: std::time::Duration::from_millis(16),
            question_check_interval: std::time::Duration::from_millis(250),
            diagnostics_interval: std::time::Duration::from_millis(500),
            surface_settle: std::time::Duration::from_millis(250),
            quiet_check_interval: std::time::Duration::from_secs(10),
            effect_folder_interval: std::time::Duration::from_millis(300),
            template_check_interval: std::time::Duration::from_millis(500),
            hover_preview_delay: std::time::Duration::from_millis(250),
            settings_write_delay: std::time::Duration::from_secs(1),
            settings_write_deadline: std::time::Duration::from_secs(30),
            settings_check_interval: std::time::Duration::from_millis(500),
            settings_news_interval: std::time::Duration::from_millis(250),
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

impl MediaConfig {
    /// Сколько картинка длится в монтаже, временем документа.
    pub fn still_time(&self) -> anyhow::Result<Time> {
        let seconds = self.still_duration.as_secs_f64();
        Time::try_from_secs_f64(seconds)
            .map_err(|error| anyhow::anyhow!("Недопустимая длительность картинки: {error:?}"))
    }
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
    /// Палитра, которая сейчас на экране. Меняет её [`crate::theme::ThemeChoice`].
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
