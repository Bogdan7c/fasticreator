//! Действия, общие у инструментов. В каждом `node.wgsl` они записаны заново: узел из папки живёт сам по себе.
use crate::wave::{Phase, fall, noise, sine};

/// Кривая без изломов от нуля до единицы.
pub(super) fn eased(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Громкость ноты, которую держат: атака, а после отпускания спад до полной тишины. Время в секундах; `released`
/// меньше нуля, пока ноту держат.
pub(super) fn held(age: f32, released: f32, attack: f32, release: f32) -> f32 {
    let passed = released.max(0.0);
    let left = (1.0 - passed / release).clamp(0.0, 1.0);
    eased((age - passed) / attack) * left * left * left
}

/// Громкость голоса с местом `pan` в этом канале: мощность каналов вместе постоянна, а посередине каждый звучит как
/// единственный. Место голосу есть только у первых двух каналов.
pub(super) fn panned(pan: f32, channel: usize, channels: usize) -> f32 {
    if channels == 1 {
        return 1.0;
    }
    match channel {
        0 => (1.0 - pan.clamp(-1.0, 1.0)).sqrt(),
        1 => (1.0 + pan.clamp(-1.0, 1.0)).sqrt(),
        _ => 0.0,
    }
}

/// Доли оборота в целой фазе. Больше половины оборота за раз не теряется: лишние обороты отбрасываются.
pub(super) fn turned(turns: f32) -> Phase {
    let near = turns - turns.round_ties_even();
    // Чуть меньше 2³²: половина оборота обязана поместиться в число со знаком.
    Phase(((near * 4_294_967_040.0) as i32).cast_unsigned())
}

/// Случайная доля от нуля до единицы, единица не включена.
pub(super) fn chance(seed: u32, number: u32) -> f32 {
    noise(seed, number) * 0.5 + 0.5
}

/// Случайная фаза.
pub(super) fn any_phase(seed: u32, number: u32) -> Phase {
    Phase((chance(seed, number) * 4_294_967_296.0) as u32)
}

/// Шаг фазы медленного качания. Делятся целые числа: дробное деление у видеокарты вольно ошибиться в последнем
/// разряде, и за минуту фаза разошлась бы.
pub(super) fn slow_step(hertz: f32, rate: u32) -> u32 {
    (hertz * 4_294_967_296.0) as u32 / rate
}

/// Доля, на которую за отсчёт приближается к цели то, что за `seconds` проходит всё, кроме одной тысячной.
pub(super) fn approach(seconds: f32, rate: f32) -> f32 {
    1.0 - fall(6.907_755 / (seconds * rate))
}

/// Доля, на которую за отсчёт сдвигается простейший фильтр со срезом `hertz`.
pub(super) fn follow(hertz: f32, rate: f32) -> f32 {
    1.0 - fall(std::f32::consts::TAU * hertz / rate)
}

/// Не даёт тишине превратиться в числа меньше обычных: на них процессор считает в сотню раз медленнее.
pub(super) fn quieted(sample: f32) -> f32 {
    if sample.abs() < 1e-20 { 0.0 } else { sample }
}

/// Фильтр на двух накопителях, каждый — точный интеграл по трапециям. Устойчив при любых `slope` и `damping` больше
/// нуля, как бы быстро они ни менялись.
#[derive(Clone, Copy, Default)]
pub(super) struct Swing {
    pub(super) first: f32,
    pub(super) second: f32,
}

/// Что фильтр отдал: низ, полоса с единицей на своей частоте и верх.
pub(super) struct Bands {
    pub(super) low: f32,
    pub(super) band: f32,
    pub(super) high: f32,
}

impl Swing {
    pub(super) fn pass(&mut self, input: f32, slope: f32, damping: f32) -> Bands {
        let share = 1.0 / (1.0 + slope * (slope + damping));
        let ahead = input - self.second;
        let band = share * (self.first + slope * ahead);
        let low = self.second + slope * band;
        self.first = quieted(2.0 * band - self.first);
        self.second = quieted(2.0 * low - self.second);
        Bands {
            low,
            band: damping * band,
            high: input - damping * band - low,
        }
    }
}

/// Наклон накопителя для среза `hertz`: тангенс половины шага фазы.
pub(super) fn slope(hertz: f32, rate: f32) -> f32 {
    let half = (hertz.clamp(1.0, 0.45 * rate) / rate * 0.5 * 4_294_967_296.0) as u32;
    sine(Phase(half)) / sine(Phase(half.wrapping_add(1 << 30)))
}

/// На шаг ближе к цели: на долю пути и ещё чуть-чуть, но не дальше неё. Без этой добавки число с плавающей точкой
/// застряло бы на полдороге: малая доля малого пути уже не меняет его разрядов.
pub(super) fn nearer(from: f32, to: f32, share: f32, least: f32) -> f32 {
    let left = to - from;
    if left.abs() <= least {
        return to;
    }
    from + left * share + left.signum() * least
}
