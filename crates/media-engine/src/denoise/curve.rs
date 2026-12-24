//! Сколько шума при какой яркости. В тенях его больше: камера вытягивала их сильнее всего.
use crate::error::Result;
use gpu::{Buffer, Gpu, Purpose, Slice};

/// На сколько ступеней яркости поделена кривая.
pub(super) const STEPS: usize = 12;
/// Какая доля клеток тише взятой. Больше половины клеток движение или узор портят чужой разницей, а в самых тихих
/// шум случайно мал.
const QUIET: f64 = 0.3;
/// Во сколько раз дисперсия тихой клетки меньше средней: проверено на ролике с известным шумом.
const QUIET_IS_LESS: f32 = 1.12;
/// По меньшему числу клеток судить нельзя.
const FEWEST: usize = 60;
/// Меньшая разница — округление повторённого кадра.
const COPIED: f32 = 1e-7;
/// Меньше четверти ступени восьми бит шум не бывает: это уже округление.
const LEAST: f32 = 0.001;

/// Дисперсия шума яркости и двух цветов на каждой ступени.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NoiseCurve([[f32; 3]; STEPS]);

impl NoiseCurve {
    /// `cells` — разница соседних кадров в клетках: три дисперсии и яркость. `None` — судить не по чему.
    pub(super) fn of(cells: &[[f32; 4]]) -> Option<Self> {
        let mut steps: Vec<Vec<[f32; 3]>> = vec![Vec::new(); STEPS];
        for [luma, tint, other_tint, light] in cells {
            // Клетка, скопированная из прошлого кадра вместе с шумом, о его силе молчит.
            if *luma < COPIED {
                continue;
            }
            let step = (light * STEPS as f32).clamp(0.0, STEPS as f32 - 1.0) as usize;
            steps[step].push([*luma, *tint, *other_tint]);
        }
        let known: Vec<Option<[f32; 3]>> = steps.iter().map(|step| quiet(step)).collect();
        // Ступень, которой в кадре нет, живёт по ближайшей.
        let nearest = |place: usize| {
            let steps = known.iter().enumerate();
            let known =
                steps.filter_map(|(at, value)| value.map(|value| (at.abs_diff(place), value)));
            known.min_by_key(|(away, _)| *away).map(|(_, value)| value)
        };
        let whole: Option<Vec<[f32; 3]>> = (0..STEPS).map(nearest).collect();
        let whole = whole?;
        // Соседние ступени меряли по разным клеткам: без сглаживания на плавном небе видна была бы граница.
        let smooth = std::array::from_fn(|place| {
            let around = [place.saturating_sub(1), place, (place + 1).min(STEPS - 1)];
            std::array::from_fn(|channel| {
                let sum: f32 = around.iter().map(|at| whole[*at][channel]).sum();
                (sum / around.len() as f32).max(LEAST * LEAST)
            })
        });
        Some(Self(smooth))
    }

    /// Общая сила шума: по ней сравнивают замеры.
    pub(super) fn strength(&self) -> f32 {
        self.0.iter().flatten().sum()
    }

    /// Кривая на доле `share` пути к `other`.
    pub(super) fn towards(&self, other: &Self, share: f32) -> Self {
        Self(std::array::from_fn(|step| {
            std::array::from_fn(|channel| {
                let (own, next) = (self.0[step][channel], other.0[step][channel]);
                own + (next - own) * share
            })
        }))
    }

    /// Кривая для шейдеров.
    pub(super) fn upload(&self, gpu: &Gpu) -> Result<Buffer> {
        let rows = self.0.map(|[luma, tint, other]| [luma, tint, other, 0.0]);
        let bytes: &[u8] = bytemuck::cast_slice(&rows);
        let buffer = gpu.create_storage(Purpose::Table, bytes.len() as u64)?;
        let mut computation = gpu.computation()?;
        computation.write(
            Slice {
                buffer: &buffer,
                offset: 0,
            },
            bytes,
        )?;
        computation.submit()?;
        Ok(buffer)
    }

    #[cfg(test)]
    pub(super) const fn steps(&self) -> &[[f32; 3]; STEPS] {
        &self.0
    }
}

/// Дисперсия тихих клеток.
fn quiet(cells: &[[f32; 3]]) -> Option<[f32; 3]> {
    if cells.len() < FEWEST {
        return None;
    }
    Some(std::array::from_fn(|channel| {
        let mut values: Vec<f32> = cells.iter().map(|cell| cell[channel]).collect();
        let place = (cells.len() as f64 * QUIET) as usize;
        let (_, value, _) = values.select_nth_unstable_by(place, f32::total_cmp);
        *value * QUIET_IS_LESS
    }))
}
