//! Адаптивная линейка: шаг делений выбирается из масштаба и частоты кадров проекта.
//!
//! Прежняя линейка знала только целые секунды и подписывала минуты: при обычном масштабе
//! между подписями не было ничего, а при крупном сетка не показывала отдельные кадры.
//! Теперь шаг выбирается лестницей: сначала кадровые деления (они видны, когда кадр шире
//! нескольких точек), затем секунды и минуты. Мажорные деления не мельче минорных, поэтому
//! подписи не идут чаще рисок, а сетка совпадает сама с собой.
//!
//! Модуль не знает ни про egui, ни про подписи текста: он отдаёт времена делений и то,
//! чем их подписывать (секундами или кадрами). Форматирование — дело панели.

use crate::model::settings::FrameRate;
use crate::model::time::{TICKS_PER_SECOND, Time};
use crate::timeline::view::TimelineView;

// Минимальный просвет между рисками: мельче сетка сливается в сплошную полосу.
pub const MIN_TICK_SPACING_PX: f32 = 7.0;
// Минимальный просвет между подписями: подпись шире риски и не должна налезать на соседнюю.
// Длина подписи с кадром при мелком шрифте — около семидесяти точек.
pub const MIN_LABEL_SPACING_PX: f32 = 72.0;
// Высота высокой риски мажорного деления.
pub const MAJOR_TICK_HEIGHT_PX: f32 = 8.0;
// Высота короткой риски минорного деления.
pub const MINOR_TICK_HEIGHT_PX: f32 = 4.0;

// Кадровые шаги лестницы: они идут до секунды и показывают отдельные кадры.
const FRAME_STEP_MULTIPLES: [u32; 5] = [1, 2, 5, 10, 15];
// Секундные и минутные шаги: они продолжают лестницу после кадровых.
const SECOND_STEP_MULTIPLES: [i64; 12] = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];

/// Чем подписывать мажорное деление.
///
/// Шаг мельче секунды показывает кадры: подпись «00:00» повторилась бы на соседних делениях,
/// поэтому там нужен кадр внутри секунды.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelPrecision {
    // Подпись — минуты и секунды: так выглядит линейка от секундного шага и крупнее.
    Seconds,
    // Подпись — часы, минуты, секунды и кадр: так выглядит линейка кадровых делений.
    Frames,
}

/// Деление линейки: время и его вес.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Division {
    // Момент времени деления.
    pub at: Time,
    // Вес деления: от него зависит высота риски и наличие подписи.
    pub kind: TickKind,
}

/// Вес деления линейки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickKind {
    // Короткая риска без подписи.
    Minor,
    // Высокая риска с подписью.
    Major,
}

/// Шаги делений линейки для текущего масштаба.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RulerPlan {
    // Шаг коротких рисок.
    minor: Time,
    // Шаг высоких рисок с подписями: он не мельче шага коротких.
    major: Time,
    // Чем подписывать высокие риски.
    precision: LabelPrecision,
}

// Реализация выбора шагов делений.
impl RulerPlan {
    // Выбираем деления по масштабу окна и частоте кадров проекта.
    pub fn for_view(view: TimelineView, frame_rate: FrameRate) -> Self {
        // Лестница шагов идёт от кадровых делений к минутам: перебираем её по возрастанию.
        let minor = first_step_at_least(view, frame_rate, MIN_TICK_SPACING_PX);
        // Подписи не мельче рисок: тот же перебор, но с просветом подписи.
        let major = first_step_at_least(view, frame_rate, MIN_LABEL_SPACING_PX).max(minor);
        // Шаг мельче секунды подписывается кадром: иначе соседние подписи совпали бы.
        let precision = if major.ticks() < TICKS_PER_SECOND {
            LabelPrecision::Frames
        } else {
            LabelPrecision::Seconds
        };
        // Собираем готовый план делений.
        Self {
            minor,
            major,
            precision,
        }
    }

    // Отдаём точность подписи.
    pub const fn precision(self) -> LabelPrecision {
        // Возвращаем способ подписи для панели.
        self.precision
    }

    // Перебираем деления линейки в диапазоне времени: рисовать дальше конца диапазона нечего.
    pub fn divisions(self, from: Time, to: Time) -> Divisions {
        // Первое деление — ближайшее кратное шагу время не раньше начала диапазона.
        let first = Time::from_ticks(align_up(from.ticks(), self.minor.ticks()));
        // Перебираем деления до конца диапазона включительно.
        Divisions {
            next_at: Some(first),
            minor: self.minor,
            major: self.major,
            end: to,
        }
    }
}

/// Перебор делений линейки: он идёт по точной сетке тиков и ничего не выделяет в памяти.
#[derive(Debug, Clone)]
pub struct Divisions {
    // Следующее время деления: `None` означает, что перебор закончен.
    next_at: Option<Time>,
    // Шаг коротких рисок.
    minor: Time,
    // Шаг высоких рисок.
    major: Time,
    // Последнее время, которое ещё рисуется.
    end: Time,
}

// Реализация перебора делений.
impl Iterator for Divisions {
    // Отдаём по одному делению за шаг.
    type Item = Division;

    // Возвращаем очередное деление или `None` на конце диапазона.
    fn next(&mut self) -> Option<Division> {
        // Берём время следующего деления; без него перебор уже закончен.
        let at = self.next_at?;
        // За концом диапазона деления не рисуются.
        if at > self.end {
            // Запоминаем, что перебор закончен: следующий вызов не должен ничего вернуть.
            self.next_at = None;
            return None;
        }
        // Двигаем перебор на шаг коротких рисок; переполнение тиков недостижимо для реальных проектов.
        self.next_at = at.checked_add(self.minor).ok();
        // Деление высокое, если его время кратно шагу высоких рисок.
        let kind = if self.major.ticks() > 0 && at.ticks() % self.major.ticks() == 0 {
            TickKind::Major
        } else {
            TickKind::Minor
        };
        // Отдаём деление с его весом.
        Some(Division { at, kind })
    }
}

// Ищем первый шаг лестницы, у которого просвет между делениями не меньше заданного.
fn first_step_at_least(view: TimelineView, frame_rate: FrameRate, minimum_spacing: f32) -> Time {
    // Перебираем лестницу по возрастанию: первый подходящий шаг и будет выбран.
    let mut chosen = None;
    // Последний шаг лестницы нужен как запасной: он подойдёт для любого масштаба.
    let mut last = None;
    // Идём по кадровым, затем по секундным шагам.
    for step in ladder_steps(frame_rate) {
        // Запоминаем самый крупный шаг как запасной вариант.
        last = Some(step);
        // Проверяем просвет между соседними делениями этого шага.
        if view.width_of(step) >= minimum_spacing {
            // Запоминаем первый подходящий шаг.
            chosen = Some(step);
            break;
        }
    }
    // Если подходящего шага нет (очень мелкий масштаб), берём самый крупный: рисок будет мало.
    chosen
        .or(last)
        .unwrap_or(Time::from_ticks(TICKS_PER_SECOND))
}

// Перебираем шаги лестницы по возрастанию: кадры мельче секунды, затем секунды и минуты.
fn ladder_steps(frame_rate: FrameRate) -> impl Iterator<Item = Time> {
    // Длительность кадра точна для типовых частот проекта: 1/25 и 1001/30000 дают целые тики.
    let frame = frame_rate.frame_duration();
    // Секунда в тиках: отделяет кадровые шаги от секундных.
    let second = Time::from_ticks(TICKS_PER_SECOND);
    // Кадровые шаги идут первыми и только мельче секунды: секунда идёт отдельным шагом.
    let frames = FRAME_STEP_MULTIPLES.into_iter().map(move |multiple| {
        // Умножаем длительность кадра на число кадров шага.
        Time::from_ticks(frame.ticks().saturating_mul(i64::from(multiple)))
    });
    // Секундные и минутные шаги продолжают лестницу.
    let seconds = SECOND_STEP_MULTIPLES
        .into_iter()
        .map(|multiple| Time::from_ticks(TICKS_PER_SECOND.saturating_mul(multiple)));
    // Кадровые шаги отдаём только мельче секунды, чтобы не повторять секунду дважды.
    frames.filter(move |step| *step < second).chain(seconds)
}

// Округляем число тиков вверх до кратного шагу: так первое деление попадает в диапазон.
fn align_up(ticks: i64, step: i64) -> i64 {
    // Нулевой шаг не задаёт сетку: без делений линейка пуста, а не зациклена.
    if step <= 0 {
        return ticks;
    }
    // Считаем в расширенном типе: шаг и время могут быть большими.
    let ticks = ticks as i128;
    let step = step as i128;
    // Остаток от деления всегда неотрицателен при положительном шаге.
    let remainder = ticks.rem_euclid(step);
    // Дополняем время до следующего кратного шагу.
    let aligned = ticks + (step - remainder) % step;
    // Насыщаем на границах представимого времени.
    aligned.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

// Тесты линейки: выбор шага, кадровые деления и перебор.
#[cfg(test)]
// Модуль тестов собирается только для cargo test и не требует окна.
mod tests {
    // Импортируем всё из родительского модуля линейки.
    use super::*;

    // Частота кадров по умолчанию для тестов линейки.
    fn frame_rate() -> FrameRate {
        // Тридцать кадров в секунду: типовая частота проекта.
        FrameRate::whole(30).expect("частота кадров теста верна")
    }

    // Секунды в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Собираем деления линейки за минуту: только мажорные, то есть те, что получают подпись.
    fn majors_in_first_minute(view: TimelineView) -> Vec<f64> {
        // План делений выбирается по масштабу и частоте кадров.
        let plan = RulerPlan::for_view(view, frame_rate());
        // Мажорные деления отдают время подписи.
        plan.divisions(Time::ZERO, secs(60.0))
            .filter(|division| division.kind == TickKind::Major)
            .map(|division| division.at.as_secs_f64())
            .collect()
    }

    // Собираем все деления линейки за первую секунду: времена и вес.
    fn divisions_in_first_second(view: TimelineView, rate: FrameRate) -> Vec<(Time, TickKind)> {
        // План делений выбирается по масштабу и частоте кадров проекта.
        let plan = RulerPlan::for_view(view, rate);
        // Перебираем деления первой секунды.
        plan.divisions(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND))
            .map(|division| (division.at, division.kind))
            .collect()
    }

    // Проверяем, что при обычном масштабе подписи стоят чаще минуты: прежде линейка знала только минуты.
    #[test]
    fn ordinary_zoom_labels_every_ten_seconds() {
        // Десять пикселей на секунду: масштаб, при котором прежде подписывались только минуты.
        let view = TimelineView::new(Time::ZERO, 10.0);
        // Подписи обязаны идти через десять секунд: сто точек на подпись.
        assert_eq!(
            majors_in_first_minute(view),
            vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0]
        );
        // Между подписями стоят короткие риски: их шаг — одна секунда.
        let plan = RulerPlan::for_view(view, frame_rate());
        let minors: Vec<f64> = plan
            .divisions(Time::ZERO, secs(3.0))
            .filter(|division| division.kind == TickKind::Minor)
            .map(|division| division.at.as_secs_f64())
            .collect();
        assert_eq!(minors, vec![1.0, 2.0, 3.0]);
        // Подписи идут секундами, а не кадрами.
        assert_eq!(plan.precision(), LabelPrecision::Seconds);
    }

    // Проверяем, что при крупном масштабе линейка показывает отдельные кадры.
    #[test]
    fn deep_zoom_shows_frames() {
        // Двести сорок пикселей на секунду: кадр занимает восемь точек.
        let view = TimelineView::new(Time::ZERO, 240.0);
        let plan = RulerPlan::for_view(view, frame_rate());
        // Шаг мелких рисок — одно кадровое деление.
        let frame = frame_rate().frame_duration();
        let divisions = divisions_in_first_second(view, frame_rate());
        // Соседние деления отстоят друг от друга ровно на один кадр.
        for pair in divisions.windows(2) {
            assert_eq!(pair[1].0.ticks() - pair[0].0.ticks(), frame.ticks());
        }
        // Подписи идут кадрами: секундная подпись повторилась бы на соседних делениях.
        assert_eq!(plan.precision(), LabelPrecision::Frames);
        // Мажорные деления стоят реже коротких: их ровно одно на десять кадров.
        let majors = divisions
            .iter()
            .filter(|(_, kind)| *kind == TickKind::Major)
            .count();
        assert!(majors > 0 && majors < divisions.len());
    }

    // Проверяем, что подпись не повторяется: соседние мажорные деления различимы.
    #[test]
    fn neighbour_labels_differ() {
        // Перебираем типовые масштабы от обзора проекта до покадрового.
        for pixels_per_second in [0.5_f32, 2.0, 10.0, 30.0, 120.0, 240.0, 400.0] {
            // Окно начинается с нуля: проверяем подписи у начала линейки.
            let view = TimelineView::new(Time::ZERO, pixels_per_second);
            // Собираем мажорные деления за минуту.
            let majors = majors_in_first_minute(view);
            // Мажорные деления обязаны существовать: без них линейка нечитаема.
            assert!(
                !majors.is_empty(),
                "при {pixels_per_second} px/s подписей нет вовсе"
            );
            // Проверяем, что шаг между подписями не меньше просвета подписи.
            for pair in majors.windows(2) {
                // Считаем шаг между соседними подписями.
                let step_px = (pair[1] - pair[0]) as f32 * pixels_per_second;
                assert!(
                    step_px >= MIN_LABEL_SPACING_PX - 0.001,
                    "подписи сомкнулись при {pixels_per_second} px/s: {step_px} точек"
                );
            }
        }
    }

    // Проверяем перебор делений: он начинается с кратного шагу времени и доходит до конца диапазона.
    #[test]
    fn divisions_start_at_the_grid_and_stop_at_the_end() {
        // Один пиксель на секунду: шаг рисок — десять секунд.
        let view = TimelineView::new(Time::ZERO, 1.0);
        let plan = RulerPlan::for_view(view, frame_rate());
        // Начинаем с середины шага: первое деление обязано встать на кратное время.
        let from = secs(3.5);
        let to = secs(25.0);
        let times: Vec<f64> = plan
            .divisions(from, to)
            .map(|division| division.at.as_secs_f64())
            .collect();
        // Первое деление — десятая секунда, дальше с шагом сетки.
        assert_eq!(times.first().copied(), Some(10.0));
        assert_eq!(times.last().copied(), Some(20.0));
        // Деления за концом диапазона не рисуются: перебор останавливается.
        assert!(times.iter().all(|seconds| *seconds <= 25.0));
    }

    // Проверяем частоты набора: 25, 30 и дробная 30000/1001 дают осмысленную сетку.
    #[test]
    fn typical_frame_rates_give_a_grid() {
        // Перебираем частоты, которые обязан поддержать проект.
        let rates = [
            FrameRate::whole(25).expect("25 fps верно"),
            FrameRate::whole(30).expect("30 fps верно"),
            FrameRate::new(30_000, 1001).expect("29.97 fps верно"),
        ];
        for rate in rates {
            // Крупный масштаб: линейка обязана показать кадровые деления.
            let view = TimelineView::new(Time::ZERO, 300.0);
            let divisions = divisions_in_first_second(view, rate);
            // Деления обязаны существовать и стоять на кадровой сетке.
            assert!(!divisions.is_empty(), "нет делений при частоте {rate:?}");
            for (at, _) in &divisions {
                assert_eq!(
                    at.ticks() % rate.frame_duration().ticks(),
                    0,
                    "деление попало между кадрами при частоте {rate:?}"
                );
            }
            // Между соседними делениями всегда целое число кадров: шаг кратен кадру.
            for pair in divisions.windows(2) {
                let step = pair[1].0.ticks() - pair[0].0.ticks();
                assert!(step > 0);
                assert_eq!(step % rate.frame_duration().ticks(), 0);
            }
        }
    }
}
