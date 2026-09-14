//! Геометрия полосы горизонтальной прокрутки таймлайна: ползунок и перевод его места во время.
//!
//! Полоса своя, а не встроенная: встроенная прокрутка egui меняет координаты содержимого,
//! и время перестаёт однозначно переводиться в место на экране. Здесь же полоса — чистая
//! функция от видимого диапазона и рабочего диапазона проекта, поэтому её можно проверить
//! без окна, а панель только рисует прямоугольник ползунка и отдаёт перетаскивание сюда.

use eframe::egui::Rangef;

use crate::model::time::{Time, TimeSpan};

// Минимальная длина ползунка: по короткому ползунку нельзя попасть мышью.
pub const MIN_THUMB_LENGTH_PX: f32 = 28.0;
// Минимальный свободный ход ползунка: меньше точки — это округление, а не возможность прокрутки.
pub const MIN_THUMB_TRAVEL_PX: f32 = 1.0;

/// Геометрия полосы: дорожка полосы и минимальная длина ползунка.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollBarGeometry {
    // Горизонтальный отрезок дорожки полосы на экране.
    track: Rangef,
    // Минимальная длина ползунка в точках.
    min_length: f32,
}

// Реализация расчёта ползунка и перетаскивания.
impl ScrollBarGeometry {
    // Собираем геометрию полосы по её дорожке.
    pub fn new(track: Rangef, min_length: f32) -> Self {
        // Нечисловые и вывернутые границы бьют по геометрии: приводим их к пустой дорожке.
        let track = if track.min.is_finite() && track.max.is_finite() && track.max >= track.min {
            track
        } else {
            Rangef::new(0.0, 0.0)
        };
        // Минимальная длина не бывает отрицательной и не превышает дорожку.
        let min_length = if min_length.is_finite() {
            min_length.max(0.0).min(track.max - track.min)
        } else {
            0.0
        };
        // Собираем проверенную геометрию.
        Self { track, min_length }
    }

    // Отдаём длину дорожки полосы.
    pub fn track_length(&self) -> f32 {
        // Дорожка непустая по построению.
        self.track.max - self.track.min
    }

    // Проверяем, есть ли что прокручивать.
    //
    // Признак считается по свободному ходу ползунка, а не сравнением длительностей: при
    // вписанном проекте длительности совпадают лишь с точностью до округления в тики,
    // и сравнение «меньше» давало бы мигающую прокрутку там, где прокручивать нечего.
    pub fn can_scroll(&self, visible: TimeSpan, project: TimeSpan) -> bool {
        // Длина ползунка для текущих диапазонов.
        let thumb = self.thumb(visible, project);
        // Ход ползунка — остаток дорожки за его длиной.
        self.track_length() - thumb.span() > MIN_THUMB_TRAVEL_PX
    }

    // Считаем отрезок ползунка для текущего видимого диапазона.
    pub fn thumb(&self, visible: TimeSpan, project: TimeSpan) -> Rangef {
        // Длина дорожки в точках.
        let track_length = self.track_length();
        // Пустая дорожка не рисует ползунка.
        if track_length <= 0.0 {
            return Rangef::new(self.track.min, self.track.min);
        }
        // Длительность проекта в тиках: она задаёт долю видимой части.
        let project_ticks = project.duration().ticks().max(1);
        // Доля видимой части не превышает единицу: больше проекта показать нельзя.
        let visible_fraction = (visible.duration().ticks() as f64 / project_ticks as f64).min(1.0);
        // Длина ползунка не короче минимальной и не длиннее дорожки.
        let length = ((track_length as f64 * visible_fraction) as f32)
            .max(self.min_length)
            .min(track_length);
        // Свободный ход ползунка: остаток дорожки за его длиной.
        let travel = track_length - length;
        // Доля пройденного пути от начала проекта до видимого диапазона.
        let offset_ticks = (visible.start().ticks() - project.start().ticks()).max(0) as f64;
        // Остаток времени, который может уйти за левый край.
        let scrollable_ticks =
            (project.duration().ticks() - visible.duration().ticks()).max(1) as f64;
        // Доля пути тоже не превышает единицу.
        let start_fraction = (offset_ticks / scrollable_ticks).clamp(0.0, 1.0);
        // Начало ползунка идёт по свободному ходу дорожки.
        let start = self.track.min + (travel as f64 * start_fraction) as f32;
        // Возвращаем отрезок ползунка.
        Rangef::new(start, start + length)
    }

    // Сдвигаем ползунок на пиксели перетаскивания и отдаём новое начало видимого диапазона.
    pub fn moved_by_pixels(&self, delta_pixels: f32, visible: TimeSpan, project: TimeSpan) -> Time {
        // Ползунок едет за мышью на то же расстояние по дорожке.
        let current = self.thumb(visible, project).min;
        // Сдвиг не должен выходить за дорожку: зажимаем его границами.
        let moved = current
            + if delta_pixels.is_finite() {
                delta_pixels
            } else {
                0.0
            };
        // Дальше расчёт общий с перетаскиванием и щелчком.
        self.start_at_thumb(moved, visible, project)
    }

    // Переводим положение ползунка во время начала видимого диапазона.
    pub fn start_at_thumb(&self, thumb_start: f32, visible: TimeSpan, project: TimeSpan) -> Time {
        // Длительность проекта в тиках.
        let project_ticks = project.duration().ticks().max(1);
        // Длина дорожки полосы в точках.
        let track_length = self.track_length();
        // Длина ползунка берётся из текущего состояния: при перетаскивании она не меняется.
        let thumb = self.thumb(visible, project);
        let thumb_length = thumb.max - thumb.min;
        // Свободный ход ползунка: остаток дорожки за его длиной.
        let travel = (track_length - thumb_length).max(0.0);
        // Деления на ноль быть не должно: при полной дорожке прокручивать нечего.
        if travel <= 0.0 {
            // Видимый диапазон начинается с начала проекта.
            return project.start();
        }
        // Доля пути ползунка по дорожке.
        let fraction = ((thumb_start - self.track.min) / travel).clamp(0.0, 1.0) as f64;
        // Остаток времени, который может уйти за левый край.
        let scrollable_ticks = (project_ticks - visible.duration().ticks()).max(0);
        // Начало диапазона — это доля пути, умноженная на остаток времени.
        let ticks = project
            .start()
            .ticks()
            .saturating_add((scrollable_ticks as f64 * fraction) as i64);
        // Возвращаем точное время документа.
        Time::from_ticks(ticks)
    }

    // Переводим щелчок по дорожке в новое начало видимого диапазона:
    // ползунок встаёт серединой под курсор.
    pub fn start_at_click(&self, pointer_x: f32, visible: TimeSpan, project: TimeSpan) -> Time {
        // Длина ползунка берётся из текущего состояния.
        let thumb = self.thumb(visible, project);
        // Середина ползунка должна встать под курсор.
        let thumb_start = pointer_x - (thumb.max - thumb.min) / 2.0;
        // Дальше расчёт общий с перетаскиванием.
        self.start_at_thumb(thumb_start, visible, project)
    }
}

// Тесты геометрии полосы прокрутки: длина ползунка, путь и перевод места во время.
#[cfg(test)]
// Модуль тестов собирается только для cargo test и не требует окна.
mod tests {
    // Импортируем всё из родительского модуля полосы.
    use super::*;
    // Импортируем число тиков в секунде для читаемых длительностей.
    use crate::model::time::TICKS_PER_SECOND;

    // Секунды в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Полоса шириной тысяча точек, как у окна приёмки.
    fn bar() -> ScrollBarGeometry {
        // Дорожка идёт от нуля до тысячи точек.
        ScrollBarGeometry::new(Rangef::new(0.0, 1000.0), MIN_THUMB_LENGTH_PX)
    }

    // Проверяем приёмку вписанного проекта: прокручивать нечего, ползунок занимает дорожку целиком.
    // Проверка идёт через настоящую геометрию окна времени, а не через выдуманные длительности.
    #[test]
    fn fitted_project_has_nothing_to_scroll() {
        use crate::timeline::view::{TimelineView, TimelineZoom};
        // Час проекта: длительность заведомо не круглая в пикселях.
        let project = TimeSpan::of_project(secs(3600.0));
        // Ширина тела дорожек как у окна приёмки.
        let width = 1240.0;
        // Вписанный проект: масштаб считается из ширины и длительности.
        let pixels_per_second = TimelineZoom::Fit.pixels_per_second(project, width);
        let view = TimelineView::new(Time::ZERO, pixels_per_second);
        // Видимый диапазон после ограничений по проекту.
        let visible = view.visible_range(width);
        // Прокручивать нечего: ползунок занимает дорожку целиком.
        assert!(!bar().can_scroll(visible, project));
        // Достаточно немного приблизить — и прокрутка появляется.
        let zoomed = TimelineView::new(Time::ZERO, pixels_per_second * 2.0);
        assert!(bar().can_scroll(zoomed.visible_range(width), project));
    }

    // Проверяем, что проект целиком не даёт прокрутки: ползунок занимает всю дорожку.
    #[test]
    fn whole_project_fills_the_track() {
        // Проект длится минуту и виден целиком.
        let project = TimeSpan::of_project(secs(60.0));
        let visible = project;
        let bar = bar();
        // Прокручивать нечего.
        assert!(!bar.can_scroll(visible, project));
        // Ползунок занимает всю дорожку.
        let thumb = bar.thumb(visible, project);
        assert!((thumb.min - 0.0).abs() < 0.001 && (thumb.max - 1000.0).abs() < 0.001);
        // Щелчок по дорожке не двигает вид: начала дальше проекта нет.
        assert_eq!(bar.start_at_click(500.0, visible, project), project.start());
    }

    // Проверяем длину ползунка: она пропорциональна видимой части проекта.
    #[test]
    fn thumb_length_reflects_the_visible_part() {
        // Час проекта, видно десять минут: шестая часть.
        let project = TimeSpan::of_project(secs(3600.0));
        let visible = TimeSpan::new(secs(600.0), secs(1200.0));
        let bar = bar();
        assert!(bar.can_scroll(visible, project));
        let thumb = bar.thumb(visible, project);
        // Длина ползунка — шестая часть дорожки.
        assert!(((thumb.max - thumb.min) - 1000.0 / 6.0).abs() < 0.5);
        // Ползунок стоит не у левого края: видимый диапазон начинается в середине проекта.
        assert!(thumb.min > 0.0);
    }

    // Проверяем минимальную длину: короткая видимая часть всё равно даёт ловимый ползунок.
    #[test]
    fn tiny_visible_part_keeps_a_grabbable_thumb() {
        // Час проекта, видно одну секунду: доля была бы в тысячные доли точки.
        let project = TimeSpan::of_project(secs(3600.0));
        let visible = TimeSpan::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND));
        let thumb = bar().thumb(visible, project);
        // Ползунок не короче минимальной длины.
        assert!((thumb.max - thumb.min) - MIN_THUMB_LENGTH_PX < 0.001);
        assert!(thumb.max - thumb.min >= MIN_THUMB_LENGTH_PX - 0.001);
    }

    // Проверяем перевод места во время: перетаскивание и обратный расчёт совпадают.
    #[test]
    fn thumb_position_and_time_round_trip() {
        // Час проекта и видимая часть в десять минут.
        let project = TimeSpan::of_project(secs(3600.0));
        // Перебираем начала видимого диапазона по всему проекту.
        for start_secs in [0.0_f64, 600.0, 1800.0, 3000.0] {
            // Видимый диапазон длится десять минут в любом месте проекта.
            let visible = TimeSpan::new(secs(start_secs), secs(start_secs + 600.0));
            let bar = bar();
            // Место ползунка для этого диапазона.
            let thumb = bar.thumb(visible, project);
            // Обратный расчёт обязан вернуть то же начало: проверяем в пикселях дорожки,
            // потому что положение ползунка считается числом с плавающей точкой.
            let back = bar.start_at_thumb(thumb.min, visible, project);
            let back_end = Time::from_ticks(back.ticks() + visible.duration().ticks());
            let back_thumb = bar.thumb(TimeSpan::new(back, back_end), project);
            let shift_px = (back_thumb.min - thumb.min).abs();
            assert!(
                shift_px < 0.05,
                "начало {start_secs} с уехало на {shift_px} точек дорожки"
            );
        }
    }

    // Проверяем перетаскивание ползунка: сдвиг мыши двигает видимый диапазон по проекту.
    #[test]
    fn dragging_the_thumb_moves_the_visible_range() {
        // Час проекта, видно десять минут в начале.
        let project = TimeSpan::of_project(secs(3600.0));
        let visible = TimeSpan::new(Time::ZERO, secs(600.0));
        let bar = bar();
        // Сдвигаем ползунок вправо на четверть дорожки: видимый диапазон уезжает вперёд.
        let moved = bar.moved_by_pixels(250.0, visible, project);
        assert!(moved > visible.start(), "перетаскивание не двинуло вид");
        assert!(moved < project.end());
        // Сдвиг мыши с той же величиной назад возвращает начало с точностью до тика.
        // Конец сдвинутого диапазона считается тем же шагом в десять минут.
        let moved_end = Time::from_ticks(moved.ticks() + secs(600.0).ticks());
        let back = bar.moved_by_pixels(-250.0, TimeSpan::new(moved, moved_end), project);
        assert!((back.ticks() - visible.start().ticks()).abs() <= 1);
        // Нечисловой сдвиг не двигает вид.
        assert_eq!(
            bar.moved_by_pixels(f32::NAN, visible, project),
            visible.start()
        );
    }

    // Проверяем, что перетаскивание за границы дорожки зажимается по проекту.
    #[test]
    fn dragging_beyond_the_track_is_clamped() {
        // Час проекта, видно десять минут.
        let project = TimeSpan::of_project(secs(3600.0));
        let visible = TimeSpan::new(secs(600.0), secs(1200.0));
        let bar = bar();
        // Тянем ползунок далеко влево: вид встаёт на начало проекта.
        assert_eq!(
            bar.start_at_thumb(-10_000.0, visible, project),
            project.start()
        );
        // Тянем далеко вправо: вид упирается в конец проекта.
        let end = bar.start_at_thumb(10_000.0, visible, project);
        assert_eq!(end, secs(3000.0));
    }

    // Проверяем выдуманный ввод: полоса не паникует и остаётся пустой.
    #[test]
    fn invented_track_is_held_back() {
        // Вывернутая дорожка превращается в пустую.
        let bar = ScrollBarGeometry::new(Rangef::new(100.0, 0.0), MIN_THUMB_LENGTH_PX);
        assert_eq!(bar.track_length(), 0.0);
        // Ползунок пустой дорожки имеет нулевую длину и стоит в её начале.
        let project = TimeSpan::of_project(secs(60.0));
        let visible = TimeSpan::new(Time::ZERO, secs(10.0));
        let thumb = bar.thumb(visible, project);
        assert_eq!(thumb.min, thumb.max);
        // Нечисловая минимальная длина не ломает геометрию.
        let bar = ScrollBarGeometry::new(Rangef::new(0.0, 100.0), f32::NAN);
        assert!(bar.thumb(visible, project).span() >= 0.0);
    }
}
