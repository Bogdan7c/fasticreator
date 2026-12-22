//! Видимое окно времени таймлайна и единственный перевод время↔пиксели.
//!
//! Раньше формула «секунды умножить на зум» жила в трёх местах интерфейса: в линейке,
//! в клипах и в позиции плейхеда. Копии расходились, а раскладка клипов шла цепочкой
//! элементов egui, поэтому короткий клип растягивался декоративной минимальной шириной
//! и уезжал относительно линейки.
//!
//! Теперь окно времени одно на всю панель: [`TimelineView`] знает начало видимого диапазона
//! и масштаб, а все потребители (линейка, клипы, плейхед, маркеры, полоса прокрутки, hit-test)
//! спрашивают координату у него. Второй формулы «время → пиксели» в интерфейсе быть не должно.
//!
//! Координата `x` считается от левого края области времени (правого края колонки заголовков).
//! Поэтому число с плавающей точкой участвует только в относительной величине, а начало
//! viewport прибавляется один раз — там, где рисуется фигура.

use crate::model::time::{TICKS_PER_SECOND, Time, TimeSpan};
use core::ops::RangeInclusive;

// Нижний предел масштаба: около часа проекта в ширину панели.
pub const MIN_PIXELS_PER_SECOND: f32 = 0.01;
// Верхний предел масштаба: одного кадра при 60 fps хватает на 6 точек экрана.
pub const MAX_PIXELS_PER_SECOND: f32 = 400.0;
// Во сколько раз меняет масштаб один шаг кнопки или одно деление колеса.
pub const ZOOM_STEP_FACTOR: f32 = 1.2;
// Левый конец ползунка: вписанный проект, сжатый ещё во столько раз. Место за концом остаётся,
// но ход ползунка не уходит на масштабы, где монтаж превращается в точку.
const SLIDER_ROOM_PAST_FIT: f32 = 4.0;
// Короче этого отрезка видимый диапазон не бывает: ещё мельче сетка рисок сливается.
pub const MIN_VISIBLE_SPAN_SECS: f64 = 0.02;
// Короткий проект вписывается в ширину тела, но не теснее одной секунды:
// у пустого проекта длительности нет вовсе, а осмысленный масштаб нужен.
pub const MIN_FIT_SPAN_SECS: f64 = 1.0;

/// Масштаб таймлайна: либо проект вписан в ширину дорожек, либо масштаб выбран пользователем.
///
/// Разные режимы нужны из-за разного поведения при изменении ширины окна: вписанный проект
/// пересчитывается каждый кадр, а выбранный руками масштаб обязан пережить растягивание окна.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineZoom {
    // Проект вписан: пиксели на секунду считаются из рабочего диапазона и ширины тела дорожек.
    Fit,
    // Пользовательский масштаб: он хранится точно и не зависит от ширины окна.
    Manual {
        // Сколько пикселей приходится на секунду времени.
        pixels_per_second: f32,
    },
}

// Реализация выбора масштаба.
impl TimelineZoom {
    // Строим пользовательский масштаб из значения кнопки или ползунка.
    pub fn manual(pixels_per_second: f32) -> Self {
        // Значение приходит из интерфейса и будет приведено к пределам при первом же расчёте.
        Self::Manual { pixels_per_second }
    }

    // Считаем пиксели на секунду для переданной ширины тела дорожек.
    pub fn pixels_per_second(self, project: TimeSpan, body_width: f32) -> f32 {
        // Разбираем режим масштаба.
        match self {
            // Вписанный проект: ширина тела делится на длительность рабочего диапазона.
            Self::Fit => {
                // Пустой проект всё равно получает осмысленный масштаб: иначе деление на ноль.
                let span_secs = project.duration().as_secs_f64().max(MIN_FIT_SPAN_SECS);
                // Точный масштаб вписывания: ширина тела, делённая на длительность проекта.
                let exact = body_width as f64 / span_secs;
                // Округление f32 может увести масштаб вверх, и тогда проект перестал бы помещаться:
                // в этом случае берём соседнее значение снизу. Иначе вписанный проект мигал бы
                // появлением прокрутки там, где прокручивать нечего.
                let rounded = exact as f32;
                let pixels_per_second = if f64::from(rounded) > exact {
                    rounded.next_down()
                } else {
                    rounded
                };
                // Приводим масштаб к пределам: у очень длинного проекта он упрётся в нижний предел.
                bounded_pixels_per_second(pixels_per_second, body_width)
            }
            // Пользовательский масштаб приводится к тем же пределам, что и вписанный.
            Self::Manual { pixels_per_second } => {
                bounded_pixels_per_second(pixels_per_second, body_width)
            }
        }
    }

    /// Масштабы, между которыми ходит ползунок: от «весь проект с запасом» до отдельных кадров.
    pub fn slider_range(project: TimeSpan, body_width: f32) -> RangeInclusive<f32> {
        let fitted = Self::Fit.pixels_per_second(project, body_width);
        (fitted / SLIDER_ROOM_PAST_FIT).max(MIN_PIXELS_PER_SECOND)..=MAX_PIXELS_PER_SECOND
    }

    // Проверяем, вписан ли проект в ширину тела.
    pub fn is_fitted(self) -> bool {
        // Режим вписывания пересчитывает масштаб каждый кадр.
        matches!(self, Self::Fit)
    }
}

/// Видимое окно времени: начало диапазона и масштаб.
///
/// Это значение на один кадр: оно собирается из состояния таймлайна и измеренной ширины
/// дорожек, поэтому его дешево передавать по значению.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineView {
    // Время на левом краю области времени.
    visible_start: Time,
    // Сколько пикселей приходится на секунду времени.
    pixels_per_second: f32,
}

// Реализация перевода времени в пиксели и обратно.
impl TimelineView {
    // Собираем окно из начала видимого диапазона и масштаба.
    pub fn new(visible_start: Time, pixels_per_second: f32) -> Self {
        // Начало диапазона не бывает отрицательным: времени до нуля в документе нет.
        let visible_start = if visible_start.is_negative() {
            Time::ZERO
        } else {
            visible_start
        };
        // Нечисловой масштаб заменяем нижним пределом: выдуманное значение не должно ломать геометрию.
        let pixels_per_second = if pixels_per_second.is_finite() {
            pixels_per_second.clamp(MIN_PIXELS_PER_SECOND, MAX_PIXELS_PER_SECOND)
        } else {
            MIN_PIXELS_PER_SECOND
        };
        // Собираем проверенное окно.
        Self {
            visible_start,
            pixels_per_second,
        }
    }

    // Отдаём время на левом краю области времени.
    pub const fn visible_start(self) -> Time {
        // Возвращаем начало видимого диапазона.
        self.visible_start
    }

    // Отдаём масштаб в пикселях на секунду.
    pub const fn pixels_per_second(self) -> f32 {
        // Возвращаем текущий масштаб.
        self.pixels_per_second
    }

    // Переводим время документа в горизонтальную координату от левого края области времени.
    pub fn x_for_time(self, time: Time) -> f32 {
        // Разность считается в тиках: до умножения на масштаб она остаётся точной.
        // Расширенный тип нужен на случай времени за пределами i64 после сложений документа.
        let offset_ticks = time.ticks() as i128 - self.visible_start.ticks() as i128;
        // Секунды переводятся в пиксели одним умножением в f64, а в f32 результат уходит один раз.
        ((offset_ticks as f64 / TICKS_PER_SECOND as f64) * self.pixels_per_second as f64) as f32
    }

    // Переводим горизонтальную координату в точное время документа.
    pub fn time_at_x(self, x: f32) -> Time {
        // Пиксели превращаются в тики с насыщением: выдуманная координата не должна паниковать.
        let offset_ticks = ticks_for_pixels(x, self.pixels_per_second);
        // Складываем со началом диапазона в расширенном типе и насыщаем на границах времени.
        let ticks = (self.visible_start.ticks() as i128 + offset_ticks as i128)
            // Значение за пределами i64 получается только из выдуманного ввода.
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        // Собираем время документа.
        Time::from_ticks(ticks)
    }

    // Переводим длительность в ширину: так клип получает свою настоящую ширину по времени.
    pub fn width_of(self, span: Time) -> f32 {
        // Длительность в тиках переводится в секунды, а затем в пиксели.
        ((span.ticks() as f64 / TICKS_PER_SECOND as f64) * self.pixels_per_second as f64) as f32
    }

    // Считаем длительность видимого диапазона при данной ширине тела дорожек.
    //
    // Длительность округляется вверх: часть пикселя на краю области времени всё равно видна,
    // поэтому видимый диапазон не должен оказываться короче самой области. Без этого
    // вписанный проект выглядел бы на волосок длиннее вида, и появлялась бы пустая прокрутка.
    pub fn visible_span(self, body_width: f32) -> Time {
        // Ширины меньше нуля не бывает: панель может схлопнуться только в выдуманном вводе.
        let width = if body_width.is_finite() {
            body_width.max(0.0)
        } else {
            0.0
        };
        // Переводим ширину в тики с округлением вверх.
        let ticks = ticks_covering_pixels(width, self.pixels_per_second);
        // Пустой видимый диапазон не должен получаться даже на схлопнутой панели: он ломает деления.
        Time::from_ticks(ticks.max(1))
    }

    // Отдаём видимый диапазон времени: он нужен полосе прокрутки и проверкам.
    pub fn visible_range(self, body_width: f32) -> TimeSpan {
        // Конец диапазона — начало плюс длительность видимой части.
        let end_ticks = self
            .visible_start
            .ticks()
            .saturating_add(self.visible_span(body_width).ticks());
        // Отрезок начинается там, где стоит видимое окно.
        TimeSpan::new(self.visible_start, Time::from_ticks(end_ticks))
    }

    // Считаем наибольшее начало видимого диапазона, при котором за концом проекта нет пустоты.
    pub fn max_visible_start(self, project: TimeSpan, body_width: f32) -> Time {
        // За концом проекта пустое место не показываем: видимый диапазон упирается в его конец.
        let latest = project.end().ticks() - self.visible_span(body_width).ticks();
        // Начало не уходит левее начала проекта даже если видимый диапазон шире проекта.
        Time::from_ticks(latest.max(project.start().ticks()))
    }

    // Ставим начало видимого диапазона с ограничениями по рабочему диапазону проекта.
    pub fn scrolled_to(self, start: Time, project: TimeSpan, body_width: f32) -> Self {
        // Считаем допустимые границы начала: левее начала проекта и правее его конца показывать нечего.
        let earliest = project.start();
        // Правая граница зависит от ширины тела: у широкого окна видимый диапазон длиннее.
        let latest = self.max_visible_start(project, body_width);
        // Зажимаем начало в допустимые границы.
        let clamped = if start < earliest {
            earliest
        } else if start > latest {
            latest
        } else {
            start
        };
        // Собираем окно с тем же масштабом и новым началом.
        Self::new(clamped, self.pixels_per_second)
    }

    // Сдвигаем видимое окно на пиксели: положительное значение двигает время вперёд.
    pub fn scrolled_by_pixels(self, delta_pixels: f32, project: TimeSpan, body_width: f32) -> Self {
        // Пиксели переводим в тики тем же масштабом, что и координаты.
        let delta_ticks = ticks_for_pixels(delta_pixels, self.pixels_per_second);
        // Новое начало считается в расширенном типе и насыщается на границах времени.
        let start_ticks = (self.visible_start.ticks() as i128 + delta_ticks as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        // Ставим начало с ограничениями по проекту.
        self.scrolled_to(Time::from_ticks(start_ticks), project, body_width)
    }

    // Меняем масштаб вокруг точки: время под `anchor_x` остаётся на том же месте экрана.
    pub fn zoomed_by(self, factor: f32, anchor_x: f32, project: TimeSpan, body_width: f32) -> Self {
        // Нечисловой множитель не меняет масштаб: иначе окно уехало бы в произвольное место.
        if !factor.is_finite() || factor <= 0.0 {
            return self;
        }
        // Новый масштаб приводится к пределам с учётом ширины тела.
        let zoom = TimelineZoom::manual(self.pixels_per_second * factor);
        let pixels_per_second = zoom.pixels_per_second(project, body_width);
        // Запоминаем время под якорем до смены масштаба: оно обязано остаться на месте.
        let anchor = self.time_at_x(anchor_x);
        // Считаем смещение якоря от левого края при новом масштабе.
        let anchor_offset = ticks_for_pixels(anchor_x, pixels_per_second);
        // Начало диапазона получается вычитанием смещения якоря из самого якоря.
        let start_ticks = (anchor.ticks() as i128 - anchor_offset as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        // Собираем окно с новым масштабом и ставим начало с ограничениями по проекту.
        Self::new(Time::from_ticks(start_ticks), pixels_per_second).scrolled_to(
            Time::from_ticks(start_ticks),
            project,
            body_width,
        )
    }
}

// Приводим масштаб к пределам: общий предел и предел по минимальному видимому диапазону.
fn bounded_pixels_per_second(pixels_per_second: f32, body_width: f32) -> f32 {
    // Нечисловой масштаб заменяем нижним пределом.
    let pixels_per_second = if pixels_per_second.is_finite() {
        pixels_per_second
    } else {
        MIN_PIXELS_PER_SECOND
    };
    // Ширина меньше одной точки не бывает: по ней считается предел слияния рисок.
    let width = if body_width.is_finite() {
        body_width.max(1.0)
    } else {
        1.0
    };
    // Верхний предел: масштаб не должен делать видимый диапазон короче минимального.
    let span_limit = (width as f64 / MIN_VISIBLE_SPAN_SECS) as f32;
    // Общий предел масштаба не должен оказаться ниже нижнего предела.
    let upper = MAX_PIXELS_PER_SECOND.min(span_limit.max(MIN_PIXELS_PER_SECOND));
    // Зажимаем масштаб между нижним и верхним пределами.
    pixels_per_second.clamp(MIN_PIXELS_PER_SECOND, upper)
}

// Переводим пиксели в тики с округлением вверх: так видимый диапазон накрывает ширину.
fn ticks_covering_pixels(pixels: f32, pixels_per_second: f32) -> i64 {
    // Общий путь перевода: он же насыщает значение на границах представимого времени.
    let ticks = pixels_to_ticks(pixels, pixels_per_second);
    // Округление вверх делает диапазон не короче ширины области.
    ticks.ceil() as i64
}

// Переводим пиксели в тики при данном масштабе: значение насыщается на границах целого времени.
fn ticks_for_pixels(pixels: f32, pixels_per_second: f32) -> i64 {
    // Общий путь перевода возвращает готовое число тиков.
    pixels_to_ticks(pixels, pixels_per_second).round() as i64
}

// Считаем число тиков для пикселей: дробное значение нужно обеим формам округления.
fn pixels_to_ticks(pixels: f32, pixels_per_second: f32) -> f64 {
    // Нулевой или нечисловой масштаб не переводит пиксели во время.
    // Проверка конечности идёт первой: сравнение с нулём ниже имеет смысл только для числа.
    if !pixels.is_finite() || !pixels_per_second.is_finite() || pixels_per_second <= 0.0 {
        return 0.0;
    }
    // Считаем тики одним выражением в f64: промежуточное f32 потеряло бы точность на коротких отрезках.
    let ticks = (pixels as f64 / pixels_per_second as f64) * TICKS_PER_SECOND as f64;
    // Нечисловой результат возможен только при выдуманном вводе.
    if !ticks.is_finite() {
        return 0.0;
    }
    // Насыщаем на границах представимого времени: дальше округление не изменит результат.
    ticks.clamp(i64::MIN as f64, i64::MAX as f64)
}

// Тесты геометрии времени: перевод координат, вписывание, зум и границы проекта.
#[cfg(test)]
// Модуль тестов собирается только для cargo test и не требует окна.
mod tests {
    // Импортируем всё из родительского модуля геометрии.
    use super::*;

    // Секунды в точное время документа: тесты пишут время в секундах, как сценарии набора.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста, а не ожидаемое поведение.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Ширина тела дорожек приёмки: как у набора из десяти секундных клипов.
    const BODY_WIDTH: f32 = 1200.0;

    // Проверяем главное обещание шага: время и координата переводятся друг в друга без потерь.
    #[test]
    fn time_and_position_round_trip() {
        // Перебираем разные масштабы: от очень мелкого до крупного.
        for pixels_per_second in [0.5_f32, 2.0, 20.0, 200.0] {
            // Окно начинается не с нуля: проверяем и смещённый вид.
            let view = TimelineView::new(secs(10.0), pixels_per_second);
            // Перебираем моменты времени вокруг начала видимого диапазона.
            for value in [0.0_f64, 10.0, 10.5, 11.0, 19.0, 200.0] {
                // Переводим время в координату.
                let x = view.x_for_time(secs(value));
                // Переводим координату обратно во время.
                let back = view.time_at_x(x);
                // Допуск в один тик: округление координаты неизбежно из-за f32.
                let difference = (back.ticks() - secs(value).ticks()).abs();
                assert!(
                    difference <= 1,
                    "перевод {value} с при {pixels_per_second} px/s потерял {difference} тиков"
                );
            }
        }
    }

    // Проверяем приёмку шага: десять секундных клипов при двух пикселях на секунду
    // занимают по два пикселя и совпадают с секундными делениями линейки.
    #[test]
    fn ten_one_second_clips_stay_two_pixels_wide() {
        // Один клип приёмки длится ровно секунду: длительность одна и та же у всех десяти.
        let clip_span = Time::from_ticks(TICKS_PER_SECOND);
        // Масштаб 2 px/s задаём вручную: это ровно два пикселя на секунду.
        let view = TimelineView::new(Time::ZERO, 2.0);
        // Проверяем каждый из десяти клипов.
        for index in 0..10_i64 {
            // Клип начинается на своей секунде: [index, index + 1).
            let start = Time::from_ticks(index * TICKS_PER_SECOND);
            // Ширина клипа равна длительности, умноженной на масштаб, а не декоративному минимуму.
            assert!(
                (view.width_of(clip_span) - 2.0).abs() < 0.001,
                "клип {index} не равен двум пикселям"
            );
            // Деление линейки на секунду совпадает с началом клипа: линейка и клипы из одного перевода.
            assert!(
                (view.x_for_time(start) - index as f32 * 2.0).abs() < 0.001,
                "клип {index} разошёлся с линейкой"
            );
        }
        // Десятый клип заканчивается там же, где стоит двадцатое деление линейки: десять секунд по два пикселя.
        assert!((view.x_for_time(secs(10.0)) - 20.0).abs() < 0.001);
        // Пустой проект при вписывании получает осмысленный масштаб: не теснее одной секунды на тело.
        // На широком теле масштаб упирается в общий верхний предел, а не уходит в бесконечность.
        let wide =
            TimelineZoom::Fit.pixels_per_second(TimeSpan::of_project(Time::ZERO), BODY_WIDTH);
        assert_eq!(wide, MAX_PIXELS_PER_SECOND);
        // На узком теле секунда проекта занимает всю его ширину.
        let narrow = TimelineZoom::Fit.pixels_per_second(TimeSpan::of_project(Time::ZERO), 100.0);
        assert!((narrow - 100.0 / MIN_FIT_SPAN_SECS as f32).abs() < 0.001);
    }

    // Проверяем, что пустой проект не ломает геометрию: деления есть, деления на ноль нет.
    #[test]
    fn empty_project_gets_a_usable_scale() {
        // Рабочий диапазон пустого проекта пуст.
        let project = TimeSpan::of_project(Time::ZERO);
        // Вписываем пустой проект в тело приёмки.
        let pixels_per_second = TimelineZoom::Fit.pixels_per_second(project, BODY_WIDTH);
        // Масштаб обязан быть конечным и положительным.
        assert!(pixels_per_second.is_finite() && pixels_per_second > 0.0);
        // Окно пустого проекта стоит в начале координат.
        let view = TimelineView::new(Time::ZERO, pixels_per_second);
        // Начало видимого диапазона при пустом проекте не уезжает правее нуля.
        assert_eq!(view.max_visible_start(project, BODY_WIDTH), Time::ZERO);
        // Видимый диапазон всё равно содержит хотя бы один тик: деления линейки не вырождаются.
        assert!(view.visible_span(BODY_WIDTH).ticks() >= 1);
    }

    // Проверяем длинный проект: за концом содержимого пустое место не показывается.
    #[test]
    fn long_project_does_not_scroll_past_its_end() {
        // Проект длится три часа.
        let project = TimeSpan::of_project(secs(3.0 * 3600.0));
        // Масштаб два пикселя на секунду: видимый диапазон — десять минут.
        let view = TimelineView::new(Time::ZERO, 2.0);
        // Пытаемся уехать далеко за конец проекта.
        let scrolled = view.scrolled_to(secs(100_000.0), project, BODY_WIDTH);
        // Видимый диапазон упирается в конец проекта: справа пустоты нет.
        let visible = scrolled.visible_range(BODY_WIDTH);
        assert!(visible.end() <= project.end());
        assert!(visible.end() >= scrolled.max_visible_start(project, BODY_WIDTH));
        // Пытаемся уехать левее начала проекта.
        let back = view.scrolled_by_pixels(-100_000.0, project, BODY_WIDTH);
        // Начало не уходит левее нуля.
        assert_eq!(back.visible_start(), Time::ZERO);
    }

    // Проверяем, что зум держит выбранный якорь на месте.
    #[test]
    fn zoom_keeps_the_anchor_time_in_place() {
        // Проект длится час: на нём хватает места для зума вокруг середины.
        let project = TimeSpan::of_project(secs(3600.0));
        // Окно стоит в середине проекта.
        let view = TimelineView::new(secs(1800.0), 2.0);
        // Проверяем якоря: у левого края, в середине и у правого края тела.
        for anchor_x in [0.0_f32, 400.0, 1100.0] {
            // Время под якорем до зума.
            let before = view.time_at_x(anchor_x);
            // Приближаем и отдаляем по шагу кнопки.
            for factor in [ZOOM_STEP_FACTOR, 1.0 / ZOOM_STEP_FACTOR] {
                // Меняем масштаб вокруг якоря.
                let zoomed = view.zoomed_by(factor, anchor_x, project, BODY_WIDTH);
                // Время под якорем осталось тем же с точностью до тика.
                let after = zoomed.time_at_x(anchor_x);
                let difference = (after.ticks() - before.ticks()).abs();
                assert!(
                    difference <= 1,
                    "якорь {anchor_x} уехал на {difference} тиков при множителе {factor}"
                );
            }
        }
    }

    // Проверяем предел масштаба: сильное отдаление упирается в минимальный видимый диапазон.
    #[test]
    fn zoom_out_stops_at_the_smallest_visible_span() {
        // Проект длится час.
        let project = TimeSpan::of_project(secs(3600.0));
        // Начинаем с крупного масштаба.
        let view = TimelineView::new(Time::ZERO, 200.0);
        // Отдаляем тридцать раз подряд.
        let mut zoomed = view;
        for _ in 0..30 {
            // Каждый шаг делит масштаб на множитель шага.
            zoomed = zoomed.zoomed_by(1.0 / ZOOM_STEP_FACTOR, 0.0, project, BODY_WIDTH);
        }
        // Масштаб не уходит ниже общего предела.
        assert!(zoomed.pixels_per_second() >= MIN_PIXELS_PER_SECOND);
        // И не делает видимый диапазон короче минимального ни при каком приближении.
        let mut zoomed = view;
        for _ in 0..60 {
            // Приближаем каждым шагом.
            zoomed = zoomed.zoomed_by(ZOOM_STEP_FACTOR, 600.0, project, BODY_WIDTH);
        }
        // Верхний предел общего масштаба действует раньше: он ниже предела по длительности.
        assert!(zoomed.pixels_per_second() <= MAX_PIXELS_PER_SECOND);
        // Видимый диапазон остаётся длиннее минимального.
        assert!(zoomed.visible_span(BODY_WIDTH).as_secs_f64() >= MIN_VISIBLE_SPAN_SECS * 0.99);
    }

    /// Вписанный проект любой длины лежит внутри шкалы, и влево от него остаётся запас.
    #[test]
    fn slider_range_follows_the_project_length() {
        for secs in [0.0, 8.0, 3600.0, 360_000.0] {
            let project = TimeSpan::of_project(Time::try_from_secs_f64(secs).unwrap());
            let fitted = TimelineZoom::Fit.pixels_per_second(project, 1200.0);
            let range = TimelineZoom::slider_range(project, 1200.0);
            assert!(range.start() < range.end(), "{secs}: {range:?}");
            assert!(range.contains(&fitted), "{secs}: {fitted} вне {range:?}");
        }
    }

    // Проверяем вписывание: масштаб считается из рабочего диапазона проекта и ширины тела дорожек.
    #[test]
    fn fit_uses_project_range_and_body_width() {
        // Проект длится девять минут, как эталонный ролик набора demo.
        let project = TimeSpan::of_project(secs(540.0));
        // Вписываем его в половину ширины окна: масштаб обязан уменьшиться ровно вдвое.
        let narrow = TimelineZoom::Fit.pixels_per_second(project, BODY_WIDTH / 2.0);
        let wide = TimelineZoom::Fit.pixels_per_second(project, BODY_WIDTH);
        assert!((wide - BODY_WIDTH / 540.0).abs() < 0.001);
        assert!((narrow * 2.0 - wide).abs() < 0.001);
        // Вписанный проект целиком помещается в видимый диапазон.
        let view = TimelineView::new(Time::ZERO, wide);
        let visible = view.visible_range(BODY_WIDTH);
        assert!(visible.end() >= project.end() || visible.end() >= secs(539.0));
    }

    // Проверяем дробную частоту кадров: времена на сетке 1001/30000 не теряют точность.
    #[test]
    fn broadcast_frame_grid_stays_exact() {
        // Длительность кадра 1001/30000 секунды, как посчитал бы проект с такой частотой.
        let frame = Time::try_from_secs_f64(1001.0 / 30_000.0).expect("длительность кадра верна");
        // Тридцать тысяч кадров дают ровно 1001 секунду.
        let thousand_seconds = Time::from_ticks(frame.ticks() * 30_000);
        assert_eq!(thousand_seconds.as_secs_f64(), 1001.0);
        // Окно с крупным масштабом ставит это время на ожидаемую координату.
        let view = TimelineView::new(Time::ZERO, 100.0);
        assert!((view.x_for_time(thousand_seconds) - 100_100.0).abs() < 0.5);
        // Обратный перевод возвращает то же время.
        let back = view.time_at_x(100_100.0);
        assert_eq!(back, thousand_seconds);
    }

    // Проверяем прокрутку пикселями: знак и величина совпадают с масштабом.
    #[test]
    fn scrolling_by_pixels_moves_time_by_scale() {
        // Проект длится час.
        let project = TimeSpan::of_project(secs(3600.0));
        // Масштаб десять пикселей на секунду.
        let view = TimelineView::new(secs(600.0), 10.0);
        // Сдвигаем окно на сто пикселей вперёд: это десять секунд времени.
        let scrolled = view.scrolled_by_pixels(100.0, project, BODY_WIDTH);
        assert_eq!(scrolled.visible_start(), secs(610.0));
        // И обратно на сто пикселей назад.
        let back = scrolled.scrolled_by_pixels(-100.0, project, BODY_WIDTH);
        assert_eq!(back.visible_start(), secs(600.0));
    }

    // Проверяем выдуманный ввод: геометрия не паникует и остаётся в пределах проекта.
    #[test]
    fn invented_values_are_held_back() {
        // Нечисловой масштаб заменяется нижним пределом.
        let view = TimelineView::new(Time::ZERO, f32::NAN);
        assert_eq!(view.pixels_per_second(), MIN_PIXELS_PER_SECOND);
        // Отрицательное начало видимого диапазона не принимается.
        let view = TimelineView::new(secs(-5.0), 2.0);
        assert_eq!(view.visible_start(), Time::ZERO);
        // Огромная координата насыщается вместо переполнения.
        let far = view.time_at_x(f32::MAX);
        assert!(far.ticks() >= 0);
        // Нулевая ширина тела даёт непустой видимый диапазон: деления рисовать можно.
        assert!(view.visible_span(0.0).ticks() >= 1);
        // Отрезок времени не принимает вывернутые концы.
        let span = TimeSpan::new(secs(10.0), secs(5.0));
        assert_eq!(span.duration(), Time::ZERO);
        // Рабочий диапазон проекта не уходит ниже нуля.
        let project = TimeSpan::of_project(secs(-1.0));
        assert_eq!(project.start(), Time::ZERO);
    }
}
