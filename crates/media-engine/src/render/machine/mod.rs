//! Эффекты со своим расчётом и памятью: код из папки помнит прошлое, а память живёт в видеокарте.
//!
//! - [`words`] — какой память видна шейдеру автора;
//! - [`forge`] — сборка его шагов и прямоугольников;
//! - [`store`] — состояния и снимки: доводит расчёт до показанного момента.
//!
//! Код чужой, поэтому работа ограничена со всех сторон: обороты циклов (`fusion::guard`), выход за край памяти (сборка),
//! число мест и повторов (описание), объём видеопамяти и длина одной отправки (здесь).
mod forge;
mod rehearsal;
mod store;
mod words;

#[cfg(test)]
mod tests;

pub(super) use forge::{HELPERS, QuadsProgram};
pub(super) use rehearsal::StepCost;
pub(super) use store::{MachineStore, Need};
pub(super) mod memory {
    pub(in crate::render) use super::words::{Access, Remembered, Slot, moment};
}

use super::{
    catalog,
    fusion::guard::LOOP_BUDGET,
    passes::{Passes, common_text},
};
use crate::error::{EngineError, Result};
use effect_catalog::{Effect, Machine, MemoryShape, Settings, Shader};
use forge::StepProgram;
use gpu::{Buffer, GpuError};
use std::{collections::HashMap, sync::Arc};
use words::{MemoryCopy, NOW_ROWS, Slot};

/// Больше памяти одному инструменту не дать: рядом живут кадры, кеши и соседние расчёты.
const MOST_BYTES: u64 = 512 * 1024 * 1024;
/// Клеток в сетке: у вытянутой картинки столбцов иначе вышло бы без счёта.
const MOST_CELLS: u32 = 2 * 1024 * 1024;
/// Столько полных кадров покрывают все прямоугольники вместе. Больше — работа, которой видеокарта не видит конца.
const MOST_COVER: f32 = 64.0;

type Rows = [[f32; 4]; NOW_ROWS as usize];

/// Шаги одного эффекта, готовые к работе.
struct Work {
    steps: Vec<StepProgram>,
    /// Байтов на место у каждой памяти.
    item_bytes: Vec<u64>,
}

/// Сколько мест в каждой памяти: столбцы и ряды, у списка — длина и единица.
#[derive(Clone, Debug, PartialEq)]
struct Sizes(Vec<[u32; 2]>);

impl Sizes {
    fn of(machine: &Machine, settings: &Settings, aspect: f64) -> Self {
        let sizes = machine
            .memories()
            .iter()
            .map(|memory| match memory.shape() {
                MemoryShape::List(count) => [settings.count(count), 1],
                MemoryShape::Grid(rows) => {
                    let rows = settings.count(rows);
                    // Дробь за пределами `u32` приводится к его краю.
                    let columns = (f64::from(rows) * aspect).round() as u32;
                    [columns.clamp(1, (MOST_CELLS / rows).max(1)), rows]
                }
            });
        Self(sizes.collect())
    }

    fn count(&self, memory: usize) -> u32 {
        let [columns, rows] = self.0[memory];
        columns * rows
    }

    /// Момент и размеры в том виде, в котором их читает [`words::moment`].
    fn rows(&self, clock: [f32; 4], air: [f32; 4], number: u32) -> Rows {
        let mut rows = [[0.0; 4]; NOW_ROWS as usize];
        rows[0] = clock;
        rows[1] = air;
        rows[2] = [number as f32, 0.0, f32::from(LOOP_BUDGET), 0.0];
        for (place, [columns, lines]) in self.0.iter().enumerate() {
            let row = &mut rows[3 + place / 2];
            row[place % 2 * 2] = *columns as f32;
            row[place % 2 * 2 + 1] = *lines as f32;
        }
        rows
    }
}

/// Одна память в видеокарте.
#[derive(Clone)]
struct Kept {
    current: Buffer,
    before: Option<Buffer>,
}

impl Kept {
    fn buffers(&self) -> impl Iterator<Item = &Buffer> {
        [Some(&self.current), self.before.as_ref()]
            .into_iter()
            .flatten()
    }
}

fn bound(memories: &[Kept], slots: &[Slot]) -> Vec<Buffer> {
    let buffer = |slot: &Slot| {
        let own = &memories[slot.memory];
        match slot.copy {
            MemoryCopy::Current => &own.current,
            // Вторую копию шейдер видит, только если она описана.
            MemoryCopy::Before => own.before.as_ref().unwrap_or(&own.current),
        }
    };
    slots.iter().map(buffer).cloned().collect()
}

/// Расчёт, доведённый до показанного момента: из него рисуют.
pub(super) struct Standing {
    effect: Arc<Effect>,
    memories: Vec<Kept>,
    sizes: Sizes,
    rows: Rows,
    moment: Buffer,
    /// Высота картинки в точках проекта.
    height: f64,
}

impl Standing {
    pub(super) const fn effect(&self) -> &Arc<Effect> {
        &self.effect
    }

    pub(super) const fn height(&self) -> f64 {
        self.height
    }

    /// Буферы прохода по картинке: момент, а за ним память.
    pub(super) fn with_moment(&self, slots: &[Slot]) -> Vec<Buffer> {
        let moment = std::iter::once(self.moment.clone());
        moment.chain(bound(&self.memories, slots)).collect()
    }

    /// Буферы прохода с прямоугольниками и числа для него.
    pub(super) fn quads(
        &self,
        program: &QuadsProgram,
        over: usize,
        values: &super::fusion::Parameters,
    ) -> (Vec<u8>, Vec<Buffer>, u32) {
        let count = self.sizes.count(over);
        let mut rows = self.rows.to_vec();
        let aspect = rows[0][3];
        if count as f32 > MOST_COVER {
            rows[2][1] = (MOST_COVER * aspect / count as f32).sqrt() / 2.0;
        }
        program.form.pack(values, &mut rows);
        let buffers = bound(&self.memories, program.slots());
        (bytemuck::cast_slice(&rows).to_vec(), buffers, count)
    }
}

/// Собранные инструменты. Собираются один раз: текст эффекта известен по отпечатку.
#[derive(Default)]
struct Forged {
    works: HashMap<effect_catalog::Fingerprint, std::result::Result<Arc<Work>, GpuError>>,
    quads: HashMap<
        (effect_catalog::Fingerprint, effect_catalog::Fingerprint),
        std::result::Result<QuadsProgram, GpuError>,
    >,
}

impl Forged {
    fn work(
        &mut self,
        passes: &mut Passes,
        effect: &Effect,
        machine: &Machine,
    ) -> Result<Arc<Work>> {
        let work = self
            .works
            .entry(effect.fingerprint())
            .or_insert_with(|| Work::new(passes, effect, machine).map(Arc::new));
        work.clone().map_err(EngineError::from)
    }

    fn quads(
        &mut self,
        passes: &mut Passes,
        effect: &Effect,
        (shader, over): (&Shader, usize),
    ) -> Result<QuadsProgram> {
        let key = (effect.fingerprint(), shader.fingerprint());
        let Some(machine) = effect.machine() else {
            return Err(EngineError::Gpu("у эффекта нет памяти".into()));
        };
        let program = self.quads.entry(key).or_insert_with(|| {
            let gpu = passes.gpu().clone();
            let common = common_text(passes.texts());
            forge::quads(&gpu, passes.texts(), common, machine, (shader, over))
        });
        program.clone().map_err(EngineError::from)
    }
}

impl Work {
    fn new(
        passes: &mut Passes,
        effect: &Effect,
        machine: &Machine,
    ) -> std::result::Result<Self, GpuError> {
        let gpu = passes.gpu().clone();
        let mut item_bytes = vec![0; machine.memories().len()];
        let mut steps = Vec::new();
        for step in machine.steps() {
            let over = machine.place_of(step.over()).unwrap_or_default();
            let program = forge::step(&gpu, passes.texts(), machine, (step.shader(), over))?;
            // Первый буфер — числа шага, дальше память по порядку.
            let bytes = &program.pipeline.interface().item_bytes[1..];
            for (slot, bytes) in program.slots.iter().zip(bytes) {
                item_bytes[slot.memory] = u64::from(*bytes);
            }
            steps.push(program);
        }
        if let Some(idle) = item_bytes.iter().position(|bytes| *bytes == 0) {
            let name = machine.memories()[idle].id();
            return Err(GpuError::Shader {
                label: format!("{}/effect.toml", effect.id()),
                fault: format!("no step ever touches the memory `{name}`").into(),
            });
        }
        Ok(Self { steps, item_bytes })
    }

    fn bytes(&self, machine: &Machine, sizes: &Sizes) -> u64 {
        let own = machine.memories().iter().enumerate();
        own.map(|(place, memory)| {
            let copies = if memory.turns() { 2 } else { 1 };
            u64::from(sizes.count(place)) * self.item_bytes[place] * copies
        })
        .sum()
    }
}

/// Значения ручек шага в том виде, в каком их ждёт шейдер. Длины здесь — доли высоты картинки: расчёт не должен зависеть от
/// того, насколько крупно его показывают.
fn knob_values(
    settings: &Settings,
    fixed: impl Fn(&str) -> Option<property::KnobValue>,
    form: &forge::ParamsForm,
    (label, height): (&str, f64),
) -> std::result::Result<super::fusion::Parameters, GpuError> {
    let per_pixel = height.max(1.0).recip();
    catalog::parameters(settings, fixed, form.fields(), per_pixel).map_err(|reason| {
        GpuError::Shader {
            label: label.to_owned(),
            fault: reason.into(),
        }
    })
}
