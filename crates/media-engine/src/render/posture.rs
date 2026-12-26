//! Ставит клипы туда, куда их увела физика. Всё считает видеокарта, прямо перед рисованием: процессор передаёт только
//! номера шагов.
use super::passes::{DRAPE_ORDER, POSTURE, Passes};
use crate::{error::Result, timeline::Posture};
use gpu::{Buffer, Compute, Graph, Purpose};

/// Столько мест или клеток берёт группа: `workgroup_size` в шейдерах.
const GROUP: usize = 64;
/// Байтов на место.
const PLACE: u64 = 16;

/// Поля те же, что у `Order` в `posture.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Order {
    step: i32,
    part: f32,
    pixels: f32,
    count: u32,
    shift: [f32; 2],
    origin: [f32; 2],
    before: u32,
    after: u32,
    first: u32,
    unused: u32,
}

impl Order {
    /// `first` — куда в общем буфере лечь этой позе.
    pub(super) fn of(posture: &Posture, origin: [f32; 2], first: usize) -> Self {
        Self {
            step: posture.step,
            part: posture.part,
            pixels: posture.units.pixels,
            count: posture.skeleton.slots as u32,
            shift: posture.units.shift,
            origin,
            before: posture.before.first as u32,
            after: posture.after.first as u32,
            first: first as u32,
            unused: 0,
        }
    }
}

/// Места поз одного клипа. Все позы одинаковой длины и лежат подряд.
pub(super) struct Standing {
    pub(super) places: Buffer,
    /// Мест в одной позе.
    pub(super) length: usize,
}

/// Считает позы одного скелета. `origin` — середина кадра в отсчёте того, кто рисует.
pub(super) fn stand(
    passes: &mut Passes,
    graph: &mut Graph,
    postures: &[&Posture],
    origin: [f32; 2],
) -> Result<Standing> {
    let gpu = passes.gpu().clone();
    let length = postures.first().map_or(0, |one| one.skeleton.slots);
    let bytes = (length * postures.len()).max(1) as u64 * PLACE;
    let places = gpu.create_storage(Purpose::Canvas, bytes)?;
    for (number, posture) in postures.iter().enumerate() {
        let skeleton = &posture.skeleton;
        // Без точек анимации список пуст, а пустых буферов не бывает.
        let nothing = [[0.0_f32; 2]];
        let leads: &[[f32; 2]] = if posture.leads.is_empty() {
            &nothing
        } else {
            &posture.leads
        };
        let leads = gpu.create_geometry(&[bytemuck::cast_slice(leads)])?;
        // Без осколков читать нечего: вход занимает сам скелет.
        let shards = posture.after.shards_or(&skeleton.bones)?;
        let sides = [&posture.before, &posture.after];
        let [before, after] = sides.map(|side| side.records.buffer());
        let (before, after) = (before?, after?);
        let order = Order::of(posture, origin, number * length);
        let mut add = |entry, groups: usize| -> Result<()> {
            graph.compute(Compute {
                label: "Physics places".to_owned(),
                pipeline: passes.tool(POSTURE, entry)?,
                inputs: Vec::new(),
                buffers: vec![
                    skeleton.bones.clone(),
                    skeleton.tears.clone(),
                    skeleton.patches.clone(),
                    skeleton.beyond.clone(),
                    before.clone(),
                    after.clone(),
                    leads.clone(),
                    places.clone(),
                    shards.clone(),
                ],
                parameters: bytemuck::bytes_of(&order).to_vec(),
                groups: [groups as u32, 1, 1],
            });
            Ok(())
        };
        if skeleton.slots > 0 {
            add("stand", skeleton.slots.div_ceil(GROUP))?;
        }
        if skeleton.patch_count > 0 {
            add("stand_beyond", skeleton.patch_count)?;
        }
    }
    Ok(Standing { places, length })
}

/// Клетки позы от дальних к ближним.
pub(super) fn drape_order(
    passes: &mut Passes,
    graph: &mut Graph,
    posture: &Posture,
    standing: &Standing,
) -> Result<Buffer> {
    let gpu = passes.gpu().clone();
    let count = posture.skeleton.cell_count;
    let depths = gpu.create_storage(Purpose::Canvas, count.max(1) as u64 * 4)?;
    let ordered = gpu.create_storage(Purpose::Canvas, count.max(1) as u64 * PLACE)?;
    for entry in ["measure", "arrange"] {
        graph.compute(Compute {
            label: "Fold order".to_owned(),
            pipeline: passes.tool(DRAPE_ORDER, entry)?,
            inputs: Vec::new(),
            buffers: vec![
                standing.places.clone(),
                posture.skeleton.cells.clone(),
                depths.clone(),
                ordered.clone(),
            ],
            parameters: bytemuck::bytes_of(&(count as u32)).to_vec(),
            groups: [count.div_ceil(GROUP) as u32, 1, 1],
        });
    }
    Ok(ordered)
}
