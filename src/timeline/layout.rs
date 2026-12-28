//! Области панели таймлайна: тулбар, линейка, дорожки и полоса горизонтальной прокрутки.
//!
//! Панель делится один раз и без догадок. Внутри области дорожек время считается от левого края
//! области времени — туда же приходят координаты из [`TimelineView`], поэтому клипы, линейка,
//! плейхед, маркеры, полоса прокрутки и hit-test не могут разойтись между собой.
//!
//! Колонка заголовков дорожек закреплена по горизонтали самой конструкцией: дорожки прокручиваются
//! только по вертикали, а горизонтальное положение задаёт видимое окно времени. Линейка закреплена
//! по вертикали: она стоит отдельной полосой над дорожками и не уезжает вместе с прокруткой.

use egui::{Pos2, Rangef, Rect, Vec2};

use crate::config::AppConfig;
use crate::model::time::Time;
use crate::timeline::view::TimelineView;

// Просвет между колонкой заголовков и областью времени клипов.
pub const TRACK_GUTTER_PX: f32 = 8.0;
// Минимальная зона клика по короткому клипу: плашку длиной в пару точек мышью не поймать.
pub const MIN_CLIP_GRAB_PX: f32 = 12.0;
// Ширина зоны захвата у каждого края плашки: за неё край клипа тянут мышью.
//
// Зоны краёв проверяются раньше тела клипа: пользователь целится в границу, и попасть в неё
// должно быть можно, даже когда плашка узкая. Поэтому у очень короткого клипа зоны краёв
// сжимаются, но никогда не забирают всю зону клика целиком — тело остаётся.
pub const CLIP_EDGE_GRAB_PX: f32 = 6.0;

/// Постоянная геометрия таймлайна: она берётся из конфига и не зависит от документа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineLayout {
    // Ширина колонки заголовков дорожек.
    pub header_width: f32,
    // Высота полосы линейки времени.
    pub ruler_height: f32,
    // Высота полосы горизонтальной прокрутки.
    pub scrollbar_height: f32,
    // Минимальная ширина зоны клика по клипу.
    pub min_clip_grab: f32,
}

// Реализация сборки геометрии из конфига.
impl TimelineLayout {
    // Берём размеры таймлайна из общего конфига окна.
    pub fn from_config(config: &AppConfig) -> Self {
        // Размеры панели живут в конфиге: панель не хранит их сама.
        Self {
            // Ширина колонки заголовков уже задана геометрией окна.
            header_width: config.layout.track_header_width,
            // Высота линейки уже задана геометрией окна.
            ruler_height: config.layout.ruler_height,
            // Высота полосы прокрутки задана там же.
            scrollbar_height: config.layout.timeline_scrollbar_height,
            // Минимальная зона захвата — внутренняя геометрия таймлайна.
            min_clip_grab: MIN_CLIP_GRAB_PX,
        }
    }
}

/// Высоты полос над дорожками.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelHeights {
    pub toolbar: f32,
    pub path: f32,
    pub keyframes: f32,
    pub notes: f32,
}

/// Разделы панели таймлайна: тулбар сверху, тело в середине, полоса прокрутки снизу.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelSections {
    // Верхняя строка с инструментами и зумом.
    pub toolbar: Rect,
    /// Путь по составным клипам; в главном монтаже пуст.
    pub path: Rect,
    // Раскрываемая область keyframe-lanes между toolbar и основным телом таймлайна.
    pub keyframes: Rect,
    // Тело панели: линейка сверху и область дорожек под ней.
    pub body: Rect,
    /// Сетка нот под дорожками; пустая, когда её нет.
    pub notes: Rect,
    // Нижняя полоса горизонтальной прокрутки.
    pub scrollbar: Rect,
}

// Реализация деления панели на разделы.
impl PanelSections {
    // Делим отведённое панели место сверху вниз: тулбар, тело, полоса прокрутки.
    pub fn split(panel: Rect, layout: TimelineLayout, heights: PanelHeights) -> Self {
        // Тулбар не может быть выше самой панели.
        let toolbar_height = heights.toolbar.max(0.0).min(panel.height());
        // Тулбар идёт от верхнего края панели во всю её ширину.
        let toolbar = Rect::from_min_size(panel.min, Vec2::new(panel.width(), toolbar_height));
        // Путь стоит сразу под тулбаром: он называет монтаж, который лежит ниже.
        let path_height = heights.path.min(panel.height() - toolbar_height);
        let path =
            Rect::from_min_size(toolbar.left_bottom(), Vec2::new(panel.width(), path_height));
        let maximum_lanes = (panel.height()
            - toolbar_height
            - path_height
            - layout.scrollbar_height
            - layout.ruler_height
            - 48.0)
            .max(0.0);
        let lanes_height = heights.keyframes.min(maximum_lanes);
        let keyframes =
            Rect::from_min_size(path.left_bottom(), Vec2::new(panel.width(), lanes_height));
        // Дорожкам остаётся не меньше, чем при раскрытых ключах: ноты берут только лишнее.
        let notes_height = heights.notes.min(maximum_lanes - lanes_height);
        // Остаток панели делится между телом, сеткой нот и полосой прокрутки.
        let rest = Rect::from_min_max(Pos2::new(panel.min.x, keyframes.max.y), panel.max);
        // Полоса прокрутки не может быть выше остатка панели.
        let scrollbar_height = layout.scrollbar_height.max(0.0).min(rest.height());
        // Тело занимает всё, кроме полосы прокрутки.
        let body = Rect::from_min_max(
            rest.min,
            Pos2::new(rest.max.x, rest.max.y - scrollbar_height - notes_height),
        );
        let notes = Rect::from_min_size(
            Pos2::new(rest.min.x, body.max.y),
            Vec2::new(rest.width(), notes_height),
        );
        // Полоса прокрутки прижата к нижнему краю панели.
        let scrollbar = Rect::from_min_max(Pos2::new(rest.min.x, notes.max.y), rest.max);
        // Возвращаем готовые разделы.
        Self {
            toolbar,
            path,
            keyframes,
            body,
            notes,
            scrollbar,
        }
    }
}

/// Геометрия одного кадра таймлайна: области дорожек, заголовков, времени и линейки.
///
/// Область дорожек задана в координатах панели. Горизонтальные координаты области времени
/// в панели и в содержимом прокрутки совпадают (по горизонтали таймлайн не прокручивается),
/// а вертикальные — нет: содержимое прокрутки начинается со своего верхнего края и едет
/// вместе с прокруткой. Поэтому дорожка получает область клипов методом [`TimelineFrame::clips_at`],
/// который берёт горизонталь из панели, а вертикаль — из строки дорожки в координатах прокрутки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineFrame {
    // Видимая область дорожек в координатах панели.
    tracks: Rect,
    // Постоянная геометрия панели.
    layout: TimelineLayout,
}

// Реализация областей кадра.
impl TimelineFrame {
    // Собираем кадр по видимой области дорожек.
    pub fn new(layout: TimelineLayout, tracks: Rect) -> Self {
        // Все остальные области выводятся из этой, поэтому кадр и есть их владелец.
        Self { tracks, layout }
    }

    // Отдаём видимую область дорожек.
    pub const fn tracks(self) -> Rect {
        // Возвращаем область, из которой считаются остальные.
        self.tracks
    }

    // Отдаём колонку заголовков дорожек.
    pub fn header(self) -> Rect {
        // Колонка начинается у левого края дорожек и не выходит за их пределы.
        let width = self.layout.header_width.min(self.tracks.width());
        // По вертикали колонка совпадает с дорожками: она прокручивается вместе с ними.
        Rect::from_min_size(self.tracks.min, Vec2::new(width, self.tracks.height()))
    }

    // Отдаём горизонтальные границы области времени.
    //
    // Горизонталь одна на панель и на содержимое прокрутки: таймлайн не прокручивается вбок,
    // а ширину задаёт панель. Поэтому её можно брать из координат панели.
    pub fn clips_x(self) -> Rangef {
        // Область начинается за колонкой заголовков и просветом.
        let left = self.tracks.min.x + self.layout.header_width + TRACK_GUTTER_PX;
        // Правая граница не заходит левее начала даже на схлопнутой панели.
        Rangef::new(left, self.tracks.max.x.max(left))
    }

    // Отдаём область времени панели: горизонталь области времени и вертикаль дорожек.
    pub fn clips(self) -> Rect {
        // Прямоугольник собирается из горизонтали области времени и вертикали дорожек.
        Rect::from_x_y_ranges(self.clips_x(), self.tracks.y_range())
    }

    // Отдаём область клипов одной дорожки: горизонталь панели и вертикаль строки прокрутки.
    pub fn clips_at(self, row: Rect) -> Rect {
        // Плашка живёт в области времени панели, но на вертикали своей строки.
        Rect::from_x_y_ranges(self.clips_x(), row.y_range())
    }

    // Отдаём ширину области времени: по ней считаются видимый диапазон и вписывание.
    pub fn clips_width(self) -> f32 {
        // Ширина области времени берётся из её горизонтальных границ.
        self.clips_x().span()
    }

    // Отдаём полосу линейки: она стоит над дорожками и не прокручивается.
    pub fn ruler(self) -> Rect {
        // Линейка занимает полную ширину дорожек и высоту из конфига.
        Rect::from_min_size(
            Pos2::new(
                self.tracks.min.x,
                self.tracks.min.y - self.layout.ruler_height,
            ),
            Vec2::new(self.tracks.width(), self.layout.ruler_height),
        )
    }

    // Отдаём полосу времени внутри линейки: колонка заголовков в неё не входит.
    pub fn ruler_clips(self) -> Rect {
        // Полоса времени линейки совпадает с областью времени по горизонтали.
        let ruler = self.ruler();
        let clips = self.clips();
        Rect::from_min_max(
            Pos2::new(clips.min.x, ruler.min.y),
            Pos2::new(clips.max.x, ruler.max.y),
        )
    }

    // Отдаём вертикальный отрезок, по которому рисуется плейхед: линейка и дорожки вместе.
    pub fn playhead_span(self) -> Rangef {
        // Плейхед идёт от верха линейки до низа дорожек.
        Rangef::new(self.ruler().min.y, self.tracks.max.y)
    }

    // Переводим время в экранную координату: начало области времени прибавляется здесь и только здесь.
    pub fn screen_x(self, view: TimelineView, time: Time) -> f32 {
        // Относительная координата плюс левый край области времени.
        self.clips().min.x + view.x_for_time(time)
    }

    // Переводим экранную координату во время документа.
    pub fn time_at_screen_x(self, view: TimelineView, x: f32) -> Time {
        // Сначала вычитаем левый край области времени: дальше работает чистая геометрия времени.
        view.time_at_x(x - self.clips().min.x)
    }

    // Считаем зону клика по клипу: короткий клип расширяется, но не залезает к соседям.
    pub fn clip_hit_range(self, visual: Rangef, free_left_px: f32, free_right_px: f32) -> Rangef {
        // Недостающая до минимальной зоны ширина: у длинного клипа её нет вовсе.
        let missing = (self.layout.min_clip_grab - visual.span()).max(0.0);
        // Место слева может быть отрицательным, если сосед перекрывает клип: тогда расширения нет.
        let free_left = if free_left_px.is_finite() {
            free_left_px.max(0.0)
        } else {
            0.0
        };
        // Требования к свободному месту справа те же, что и слева.
        let free_right = if free_right_px.is_finite() {
            free_right_px.max(0.0)
        } else {
            0.0
        };
        // Слева берём не больше половины недостающего и не больше свободного места.
        let left = (missing / 2.0).min(free_left);
        // Остаток расширения уходит вправо, тоже не залезая на соседей.
        let right = (missing - left).min(free_right);
        // Возвращаем расширенную зону клика.
        Rangef::new(visual.min - left, visual.max + right)
    }
}

// Тесты областей панели: деление места, области кадра и зона захвата короткого клипа.
#[cfg(test)]
// Модуль тестов собирается только для cargo test и не требует окна.
mod tests {
    // Импортируем всё из родительского модуля областей.
    use super::*;

    // Геометрия теста: размеры панели берём из конфига приложения.
    fn layout() -> TimelineLayout {
        // Конфиг по умолчанию — тот же, с которым запускается окно.
        TimelineLayout::from_config(&AppConfig::default())
    }

    // Панель теста: ширина окна приёмки и высота таймлайна из конфига.
    fn panel() -> Rect {
        // Положение панели в окне для чистой геометрии не важно: важны её размеры.
        let config = AppConfig::default();
        // Высота — внешняя высота таймлайна из плана компоновки окна 1360×780 без ручных правок.
        let height = crate::workspace::PanelPlan::for_window(
            Vec2::new(1360.0, 780.0),
            &config.layout,
            crate::workspace::limits::PanelRequests::default(),
            crate::workspace::PanelVisibility::default(),
        )
        .sizes
        .timeline;
        // Панель шириной как окно 1360 точек.
        Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1360.0, height))
    }

    // Область дорожек внутри панели теста: линейка сверху, дорожки под ней.
    fn tracks(layout: TimelineLayout, panel: Rect) -> Rect {
        // Линейка занимает верх тела панели.
        Rect::from_min_max(
            Pos2::new(panel.min.x, panel.min.y + layout.ruler_height),
            panel.max,
        )
    }

    // Проверяем деление панели: разделы идут сверху вниз и не пересекаются.
    #[test]
    fn panel_sections_do_not_overlap() {
        // Высота тулбара приходит из конфига приложения.
        let toolbar_height = AppConfig::default().layout.timeline_toolbar_height;
        let sections = PanelSections::split(panel(), layout(), only_toolbar(toolbar_height));
        // Тулбар сверху, тело в середине, полоса прокрутки снизу.
        assert_eq!(sections.toolbar.min.y, panel().min.y);
        assert_eq!(sections.keyframes.min.y, sections.toolbar.max.y);
        assert_eq!(sections.keyframes.height(), 0.0);
        assert_eq!(sections.body.min.y, sections.keyframes.max.y);
        assert_eq!(sections.scrollbar.min.y, sections.body.max.y);
        assert_eq!(sections.scrollbar.max.y, panel().max.y);
        // Полоса прокрутки занимает свою высоту из конфига.
        assert!((sections.scrollbar.height() - layout().scrollbar_height).abs() < 0.001);
        // В теле помещаются линейка и хотя бы одна дорожка.
        assert!(sections.body.height() > layout().ruler_height);
    }

    const fn only_toolbar(toolbar: f32) -> PanelHeights {
        PanelHeights {
            toolbar,
            path: 0.0,
            keyframes: 0.0,
            notes: 0.0,
        }
    }

    /// Путь и дорожки ключей встают друг под другом, а дорожкам всё равно остаётся место.
    #[test]
    fn the_path_takes_its_strip_between_the_toolbar_and_the_keyframes() {
        let heights = PanelHeights {
            toolbar: 36.0,
            path: 28.0,
            keyframes: 10_000.0,
            notes: 10_000.0,
        };
        let sections = PanelSections::split(panel(), layout(), heights);
        assert_eq!(sections.path.min.y, sections.toolbar.max.y);
        assert_eq!(sections.path.height(), 28.0);
        assert_eq!(sections.keyframes.min.y, sections.path.max.y);
        assert!(sections.body.height() >= layout().ruler_height + 48.0 - 0.01);
    }

    /// Ноты стоят под дорожками, над полосой прокрутки, и берут место у дорожек, а не у неё.
    #[test]
    fn the_notes_take_their_place_under_the_tracks() {
        let without = PanelSections::split(panel(), layout(), only_toolbar(36.0));
        let heights = PanelHeights {
            notes: 90.0,
            ..only_toolbar(36.0)
        };
        let sections = PanelSections::split(panel(), layout(), heights);
        assert_eq!(sections.notes.height(), 90.0);
        assert_eq!(sections.notes.min.y, sections.body.max.y);
        assert_eq!(sections.scrollbar, without.scrollbar);
        assert_eq!(sections.body.min, without.body.min);
        assert!((without.body.height() - sections.body.height() - 90.0).abs() < 0.01);
    }

    // Проверяем, что схлопнутая панель не даёт отрицательных размеров.
    #[test]
    fn tiny_panel_stays_non_negative() {
        // Панель высотой меньше тулбара и полосы прокрутки вместе.
        let tiny = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(40.0, 10.0));
        let sections = PanelSections::split(tiny, layout(), only_toolbar(36.0));
        // Ни один раздел не имеет отрицательной высоты и не выходит за панель.
        assert!(sections.toolbar.height() >= 0.0);
        assert!(sections.body.height() >= 0.0);
        assert!(sections.scrollbar.height() >= 0.0);
        assert!(sections.scrollbar.max.y <= tiny.max.y + 0.001);
        // Ширина области времени не отрицательна даже на узкой панели.
        let frame = TimelineFrame::new(layout(), tracks(layout(), sections.body));
        assert!(frame.clips_width() >= 0.0);
    }

    // Проверяем области кадра: линейка стоит над дорожками, заголовки — слева от времени.
    #[test]
    fn frame_areas_are_pinned_apart() {
        let sections = PanelSections::split(panel(), layout(), only_toolbar(36.0));
        let track_area = tracks(layout(), sections.body);
        let frame = TimelineFrame::new(layout(), track_area);
        // Линейка стоит ровно над дорожками и той же ширины.
        assert_eq!(frame.ruler().max.y, track_area.min.y);
        assert!((frame.ruler().height() - layout().ruler_height).abs() < 0.001);
        assert_eq!(frame.ruler().width(), track_area.width());
        // Область времени стоит справа от колонки заголовков и просвета.
        assert_eq!(
            frame.clips().min.x,
            track_area.min.x + layout().header_width + TRACK_GUTTER_PX
        );
        assert_eq!(frame.clips().max.x, track_area.max.x);
        // Колонка заголовков не заходит в область времени.
        assert_eq!(
            frame.header().max.x,
            track_area.min.x + layout().header_width
        );
        assert!(frame.header().max.x < frame.clips().min.x);
        // Плейхед идёт от верха линейки до низа дорожек.
        assert_eq!(frame.playhead_span().min, frame.ruler().min.y);
        assert_eq!(frame.playhead_span().max, track_area.max.y);
    }

    // Проверяем зону захвата короткого клипа: она расширяется, но не залезает к соседям.
    #[test]
    fn short_clip_grab_grows_but_not_into_neighbours() {
        let frame = TimelineFrame::new(layout(), tracks(layout(), panel()));
        // Клип шириной четыре точки без свободного места по бокам: соседи вплотную.
        let tight = frame.clip_hit_range(Rangef::new(100.0, 104.0), 0.0, 0.0);
        // Зона совпадает с плашкой: расширяться некуда.
        assert_eq!(tight, Rangef::new(100.0, 104.0));
        // Тот же клип с местом по бокам: зона расширяется до минимальной ширины захвата.
        let roomy = frame.clip_hit_range(Rangef::new(100.0, 104.0), 20.0, 20.0);
        assert!(roomy.span() >= layout().min_clip_grab - 0.001);
        // Расширение симметрично при равном месте слева и справа.
        assert!((roomy.min - 96.0).abs() < 0.001 && (roomy.max - 108.0).abs() < 0.001);
        // Зона захвата не пересекается с соседней: у клипов вплотную границы совпадают.
        let left = frame.clip_hit_range(Rangef::new(100.0, 104.0), 0.0, 0.0);
        let right = frame.clip_hit_range(Rangef::new(104.0, 108.0), 0.0, 0.0);
        assert_eq!(left.max, right.min);
        // Место есть только справа: всё расширение уходит вправо.
        let right_only = frame.clip_hit_range(Rangef::new(100.0, 104.0), 0.0, 30.0);
        assert_eq!(right_only.min, 100.0);
        assert!(right_only.span() >= layout().min_clip_grab - 0.001);
    }

    // Проверяем перевод экранных координат: он один и тот же для клипов, линейки и плейхеда.
    #[test]
    fn screen_coordinates_use_one_translation() {
        // Окно времени: десять пикселей на секунду, видно с двадцатой секунды.
        let view = TimelineView::new(
            Time::try_from_secs_f64(20.0).expect("начало диапазона верно"),
            10.0,
        );
        let frame = TimelineFrame::new(layout(), tracks(layout(), panel()));
        // Время начала видимого диапазона стоит на левом крае области времени.
        assert_eq!(
            frame.screen_x(view, view.visible_start()),
            frame.clips().min.x
        );
        // Время через сто пикселей после начала диапазона стоит на сто точек правее.
        let at = Time::try_from_secs_f64(30.0).expect("время верно");
        assert!((frame.screen_x(view, at) - (frame.clips().min.x + 100.0)).abs() < 0.001);
        // Обратный перевод возвращает то же время.
        assert_eq!(frame.time_at_screen_x(view, frame.screen_x(view, at)), at);
    }
}
