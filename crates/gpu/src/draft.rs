//! Черновик: вычисления, которые собирают в стороне от записи и вносят в неё целиком.
//!
//! Так в одну отправку складывают работу разных хозяев. Каждый шаг проверен, когда его добавляют в черновик,
//! поэтому отказ случается до записи: черновик бросают, и в чужой работе от него ничего не остаётся.
use crate::{
    buffer::Buffer,
    compute::{Computation, ComputePipeline, Dispatch, refuse_textures},
    error::Result,
    tape::{Access, Slice, buffers_of, check_copy},
};
use ash::vk;
use std::collections::HashMap;

/// Работа одного хозяина: шаги идут по порядку.
#[derive(Default)]
#[must_use = "черновик ничего не считает, пока его не внесли в запись"]
pub struct Draft {
    steps: Vec<Step>,
}

pub(crate) enum Step {
    Dispatch {
        pipeline: ComputePipeline,
        buffers: Vec<Buffer>,
        parameters: Vec<u8>,
        groups: [u32; 3],
    },
    Copy {
        from: (Buffer, u64),
        to: (Buffer, u64),
        bytes: u64,
    },
    Clear(Buffer),
}

impl Draft {
    /// Добавляет вычисление. Отказ, если шейдер ждёт других входов.
    pub fn dispatch(&mut self, work: &Dispatch<'_>) -> Result<()> {
        refuse_textures(work)?;
        buffers_of(work)?;
        self.steps.push(Step::Dispatch {
            pipeline: work.pipeline.clone(),
            buffers: work.buffers.iter().copied().cloned().collect(),
            parameters: work.parameters.to_vec(),
            groups: work.groups,
        });
        Ok(())
    }

    pub fn copy(&mut self, from: Slice<'_>, to: Slice<'_>, bytes: u64) -> Result<()> {
        check_copy(from, to, bytes)?;
        let owned = |slice: Slice<'_>| (slice.buffer.clone(), slice.offset);
        self.steps.push(Step::Copy {
            from: owned(from),
            to: owned(to),
            bytes,
        });
        Ok(())
    }

    /// Заполняет буфер нулями.
    pub fn clear(&mut self, buffer: &Buffer) {
        self.steps.push(Step::Clear(buffer.clone()));
    }
}

impl Step {
    /// Какие буферы шаг трогает и как. Входы проверены, когда шаг добавляли.
    pub(crate) fn buffers(&self) -> Vec<(&Buffer, Access)> {
        match self {
            Self::Dispatch {
                pipeline, buffers, ..
            } => {
                let uses = pipeline.interface().buffers.iter();
                let accesses = uses.map(|usage| Access::from(*usage));
                buffers.iter().zip(accesses).collect()
            }
            Self::Copy { from, to, .. } => {
                vec![(&from.0, Access::CopyFrom), (&to.0, Access::CopyTo)]
            }
            Self::Clear(buffer) => vec![(buffer, Access::CopyTo)],
        }
    }
}

impl Computation {
    /// Вносит черновики в запись. Шаги, у которых нет общей памяти, видеокарта вправе считать одновременно, чьи бы они
    /// ни были. Кому память нужна после соседа, ждёт его: черновики стоят в том порядке, в котором их отдали.
    pub fn add(&mut self, drafts: impl IntoIterator<Item = Draft>) {
        for stage in stages(drafts) {
            self.run_together(&stage);
        }
    }
}

/// На какой ступени память последний раз читали и писали. Ноль — ещё ни на какой.
#[derive(Clone, Copy, Default)]
struct LastUse {
    read: usize,
    written: usize,
}

/// Раскладывает шаги по ступеням. Внутри ступени общей памяти, которую кто-то пишет, нет, поэтому ожидание нужно одно на
/// ступень, а не на каждый шаг: сотня коротких проходов подряд простояла бы в очереди за свободным местом сто раз.
fn stages(drafts: impl IntoIterator<Item = Draft>) -> Vec<Vec<Step>> {
    let mut known: HashMap<vk::Buffer, LastUse> = HashMap::new();
    let mut stages: Vec<Vec<Step>> = Vec::new();
    for step in drafts.into_iter().flat_map(|draft| draft.steps) {
        let buffers = step.buffers();
        // Порядок ведётся по всей памяти, а не по её местам: так же стоят и барьеры.
        let after = buffers.iter().map(|(buffer, access)| {
            let last = known.get(&buffer.raw()).copied().unwrap_or_default();
            if access.only_reads() {
                last.written
            } else {
                last.written.max(last.read)
            }
        });
        let stage = after.max().unwrap_or(0) + 1;
        for (buffer, access) in buffers {
            let last = known.entry(buffer.raw()).or_default();
            if access.only_reads() {
                last.read = last.read.max(stage);
            } else {
                last.written = stage;
            }
        }
        if stages.len() < stage {
            stages.push(Vec::new());
        }
        stages[stage - 1].push(step);
    }
    stages
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{ComputeSpec, Gpu, Purpose, Validation};

    const DOUBLE: &str = "
@group(0) @binding(0) var<storage, read> source: array<u32>;
@group(0) @binding(1) var<storage, read_write> result: array<u32>;
@compute @workgroup_size(1) fn main() { result[0] = source[0] * 2u; }";

    /// Хозяева друг друга не ждут, а внутри одного порядок держится: и между шагами, и между его черновиками.
    #[test]
    fn strangers_share_a_stage_and_an_owner_keeps_its_order() {
        const OWNERS: usize = 64;
        let gpu = Gpu::headless(Validation::Strict).unwrap();
        let spec = ComputeSpec {
            label: "double",
            wgsl: DOUBLE,
            entry: "main",
        };
        let double = gpu.create_compute_pipeline(&spec).unwrap();
        let storage = || gpu.create_storage(Purpose::Sound, 4).unwrap();
        let common = storage();
        let owners: Vec<[Buffer; 2]> = (0..OWNERS).map(|_| [storage(), storage()]).collect();
        let draft = |[first, second]: &[Buffer; 2]| {
            let mut draft = Draft::default();
            // Общий вход все только читают: очереди из-за него нет.
            for (from, to) in [(&common, first), (first, second)] {
                let work = Dispatch {
                    pipeline: &double,
                    textures: &[],
                    buffers: &[from, to],
                    parameters: &[],
                    groups: [1; 3],
                };
                draft.dispatch(&work).unwrap();
            }
            draft
        };
        let sizes = |drafts: Vec<Draft>| -> Vec<usize> {
            let stages = stages(drafts);
            stages.iter().map(Vec::len).collect()
        };
        assert_eq!(sizes(owners.iter().map(draft).collect()), [OWNERS; 2]);
        let twice = owners.iter().chain(&owners).map(draft).collect();
        // Второй черновик пишет туда, откуда первый ещё читал: он начинает ступенью позже.
        assert_eq!(sizes(twice), [OWNERS, OWNERS, OWNERS, OWNERS]);
        let mut clearing = Draft::default();
        clearing.clear(&common);
        let cleared = vec![draft(&owners[0]), clearing, draft(&owners[1])];
        assert_eq!(sizes(cleared), [1, 2, 1, 1]);
    }
}
