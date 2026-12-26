//! Зоны: где на картинке копии выглядят иначе.
//!
//! Зона смотрит, где копия стоит, а не какой у неё номер. То же самое делает `changed_by_zones` в `copies.wgsl`:
//! менять можно только вместе.
use super::{CopiesLook, CopyLook};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneOutline {
    Ellipse,
    Box,
}

/// Одна зона в какой-то момент. Все места — в пикселях проекта от середины клипа.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CopyZone {
    pub outline: ZoneOutline,
    pub place: [f64; 2],
    /// От середины до края по каждой оси.
    pub reach: [f64; 2],
    /// Какая доля зоны затухает к краю: ноль — край резкий.
    pub soft: f64,
    /// Зона меняет копии снаружи, а не внутри.
    pub is_outside: bool,
    /// Что она делает с копией в самой середине.
    pub look: CopyLook,
    /// Цвет, каким его видно на экране. Прозрачность — сила краски; ноль — копии не красят.
    pub paint: [f32; 4],
}

/// Стороны короче этого, в пикселях, делить не на что.
pub(crate) const LEAST_REACH: f64 = 1e-3;

impl CopyZone {
    /// Насколько зона действует на копию в `place`: от нуля до единицы.
    pub fn strength(&self, place: [f64; 2]) -> f64 {
        let away = [0, 1].map(|axis| {
            let reach = self.reach[axis].abs().max(LEAST_REACH);
            ((place[axis] - self.place[axis]) / reach).abs()
        });
        let away = match self.outline {
            ZoneOutline::Ellipse => away[0].hypot(away[1]),
            ZoneOutline::Box => away[0].max(away[1]),
        };
        let soft = self.soft.clamp(0.0, 1.0);
        let inside = if soft > 0.0 {
            let part = ((1.0 - away) / soft).clamp(0.0, 1.0);
            part * part * (3.0 - 2.0 * part)
        } else {
            f64::from(u8::from(away <= 1.0))
        };
        if self.is_outside {
            1.0 - inside
        } else {
            inside
        }
    }
}

impl CopiesLook {
    /// Что все зоны вместе делают с копией, которая без движений стоит в `place`.
    pub(super) fn zoned(&self, place: [f64; 2]) -> CopyLook {
        self.zones.iter().fold(CopyLook::PLAIN, |known, zone| {
            let strength = zone.strength(place);
            let part = |of: f64| 1.0 + (of - 1.0) * strength;
            CopyLook {
                offset: [0, 1].map(|axis| known.offset[axis] + zone.look.offset[axis] * strength),
                turn_degrees: known.turn_degrees + zone.look.turn_degrees * strength,
                size: known.size * part(zone.look.size),
                opacity: known.opacity * part(zone.look.opacity),
            }
        })
    }
}
