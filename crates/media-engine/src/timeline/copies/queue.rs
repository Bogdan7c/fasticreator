//! Очередь копий: кто движется раньше, а кто позже.
//!
//! Движение приходит готовой таблицей поз — от первого в очереди до последнего. Видеокарта только находит место
//! копии в очереди и берёт позу из таблицы, поэтому таблица одного размера и для десяти копий, и для миллиона.
//! То же самое делает `moved_by_waves` в `copies.wgsl`: менять можно только вместе.
use super::{Arrangement, CopiesLook, CopyLook, cells_inside};
use std::sync::Arc;

/// Кто идёт первым.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOrder {
    /// По номерам.
    Forward,
    Backward,
    /// От середины стены к её краям: по расстоянию на картинке, а не по номерам.
    FromCenter,
    ToCenter,
    Random,
    LeftToRight,
    TopToBottom,
}

/// Движение, которое идёт по копиям волной.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyWave {
    pub order: CopyOrder,
    /// Позы через равные доли очереди: первая — у первой копии, последняя — у последней.
    pub poses: Arc<[CopyLook]>,
}

impl CopyWave {
    /// Поза на доле очереди от нуля до единицы.
    fn pose(&self, share: f64) -> CopyLook {
        let last = self.poses.len().saturating_sub(1);
        let place = share.clamp(0.0, 1.0) * last as f64;
        let read = |place: f64| self.poses.get(place as usize).copied();
        let (Some(one), Some(other)) = (read(place.floor()), read(place.ceil())) else {
            return CopyLook::PLAIN;
        };
        let part = place.fract();
        let mix = |one: f64, other: f64| one + (other - one) * part;
        CopyLook {
            offset: [0, 1].map(|axis| mix(one.offset[axis], other.offset[axis])),
            turn_degrees: mix(one.turn_degrees, other.turn_degrees),
            size: mix(one.size, other.size),
            opacity: mix(one.opacity, other.opacity),
        }
    }

    /// Самый большой размер, какой бывает в этой волне.
    pub(super) fn largest(&self) -> f64 {
        self.poses.iter().map(|pose| pose.size).fold(0.0, f64::max)
    }
}

/// Где стоит стена: по этому месту копии и узнают, кто ближе к середине, а кто левее.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stand {
    /// Копии стоят цепочкой: середина у неё — средний номер, а не середина картинки.
    pub(crate) is_chain: bool,
    pub(crate) middle: [f64; 2],
    /// От середины до самой дальней копии.
    pub(crate) farthest: f64,
    pub(crate) corner: [f64; 2],
    pub(crate) sides: [f64; 2],
}

/// Стороны короче этого, в пикселях, делить не на что: все копии стоят на одной линии.
const SHORTEST: f64 = 1e-3;

impl CopiesLook {
    pub(crate) fn stand(&self) -> Stand {
        let around = |middle: [f64; 2], sides: [f64; 2], farthest: f64, is_chain| Stand {
            is_chain,
            middle,
            farthest: farthest.max(SHORTEST),
            corner: [0, 1].map(|axis| middle[axis] - sides[axis] / 2.0),
            sides: sides.map(|side| side.max(SHORTEST)),
        };
        match &self.arrangement {
            Arrangement::Grid { columns, spacing } => {
                let columns = (*columns).max(1);
                let rows = self.count().div_ceil(columns).max(1);
                // Последняя строка бывает неполной, а единственная — короче, чем просили.
                let columns = columns.min(self.count().max(1));
                let sides = [columns, rows];
                let sides = [0, 1].map(|axis| f64::from(sides[axis] - 1) * spacing[axis].abs());
                around([0.0; 2], sides, sides[0].hypot(sides[1]) / 2.0, false)
            }
            Arrangement::Circle { radius, .. } => {
                let side = radius.abs() * 2.0;
                around([0.0; 2], [side; 2], radius.abs(), true)
            }
            Arrangement::Along { guide, .. } => {
                let [left, top, right, bottom] = guide.bounds();
                let middle = [(left + right) / 2.0, (top + bottom) / 2.0];
                around(middle, [right - left, bottom - top], 0.0, true)
            }
            Arrangement::Inside { guide, spacing } => {
                let [left, top, right, bottom] = guide.bounds();
                let (_, middle) = cells_inside(guide, *spacing);
                let farthest = guide.farthest_from(middle);
                around(middle, [right - left, bottom - top], farthest, false)
            }
        }
    }

    /// Место копии в очереди: ноль — она первая, единица — последняя. `number` — номер волны: у двух случайных
    /// порядков очереди разные.
    fn turn_of(
        &self,
        (index, place): (u32, [f64; 2]),
        order: CopyOrder,
        (number, stand): (usize, &Stand),
    ) -> f64 {
        let last = f64::from(self.count().saturating_sub(1).max(1));
        let step = f64::from(index);
        let from_middle = || {
            if stand.is_chain {
                (step - last / 2.0).abs() / (last / 2.0)
            } else {
                let away = [0, 1].map(|axis| place[axis] - stand.middle[axis]);
                away[0].hypot(away[1]) / stand.farthest
            }
        };
        let along = |axis: usize| (place[axis] - stand.corner[axis]) / stand.sides[axis];
        let turn = match order {
            CopyOrder::Forward => step / last,
            CopyOrder::Backward => 1.0 - step / last,
            CopyOrder::FromCenter => from_middle(),
            CopyOrder::ToCenter => 1.0 - from_middle(),
            CopyOrder::Random => {
                let seed = self.scatter.seed + WAVE_SEED + number as f32;
                f64::from(formula::random(index as f32, seed))
            }
            CopyOrder::LeftToRight => along(0),
            CopyOrder::TopToBottom => along(1),
        };
        turn.clamp(0.0, 1.0)
    }

    /// Что все волны вместе делают с копией, которая без них стоит в `place`.
    pub(super) fn waved(&self, index: u32, place: [f64; 2]) -> CopyLook {
        if self.waves.is_empty() {
            return CopyLook::PLAIN;
        }
        let stand = self.stand();
        let poses = self.waves.iter().enumerate().map(|(number, wave)| {
            wave.pose(self.turn_of((index, place), wave.order, (number, &stand)))
        });
        poses.fold(CopyLook::PLAIN, |known, pose| CopyLook {
            offset: [0, 1].map(|axis| known.offset[axis] + pose.offset[axis]),
            turn_degrees: known.turn_degrees + pose.turn_degrees,
            size: known.size * pose.size,
            opacity: known.opacity * pose.opacity,
        })
    }

    /// Во сколько раз волны и зоны вместе увеличивают копии. Число округлено вверх крупными ступенями: иначе картинку пришлось
    /// бы готовить заново в каждом кадре.
    pub(super) fn growth_on_the_way(&self) -> f64 {
        const STEP: f64 = std::f64::consts::SQRT_2;
        let waves: f64 = self.waves.iter().map(CopyWave::largest).product();
        // Копия вне зоны остаётся прежней, поэтому меньше единицы зона не даёт.
        let zones: f64 = self
            .zones
            .iter()
            .map(|zone| zone.look.size.max(1.0))
            .product();
        let growth = waves * zones;
        STEP.powf(growth.max(1.0).log(STEP).ceil())
    }
}

/// Случайная очередь не должна повторять случайный разброс тех же копий.
pub(crate) const WAVE_SEED: f32 = 100.0;
