//! Край предмета, который ведёт физика, для окна: рамка выделения, щелчок, ход верёвки. Это единственное место, где
//! позы читает процессор, и ответ одного размера, сколько бы ни было букв и узелков.
use super::{passes::POSTURE, posture::Order as Standing};
use crate::{error::Result, timeline::Posture};
use bytemuck::{bytes_of, cast_slice};
use gpu::{Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice};
use std::time::Duration;

const GLANCE: &str = include_str!("shaders/glance.wgsl");
const SURROUND: &str = include_str!("shaders/surround.wgsl");
/// Колец в ответе и точек в кольце самое большее. Это ограничение ответа, а не вида: частей больше — соседние делят
/// одну рамку.
const MOST_RINGS: usize = 16;
const MOST_POINTS: usize = 64;
const PATIENCE: Duration = Duration::from_secs(10);
const GROUP: usize = 64;

/// Спрашивает у видеокарты, где сейчас край.
pub struct Glance {
    stand: ComputePipeline,
    stand_beyond: ComputePipeline,
    point_out: ComputePipeline,
    enclose: ComputePipeline,
    surround: ComputePipeline,
}

/// Что спросить: точки по местам или рамки вокруг частей.
struct Wanted {
    entries: Vec<[u32; 2]>,
    groups: Vec<[u32; 2]>,
    /// Сколько точек в каждом кольце. Пусто — это рамки.
    rings: Vec<usize>,
}

impl Glance {
    pub fn build(gpu: &Gpu) -> Result<Self> {
        let pipeline = |label, wgsl, entry| {
            let spec = ComputeSpec { label, wgsl, entry };
            gpu.create_compute_pipeline(&spec)
        };
        Ok(Self {
            stand: pipeline(POSTURE.file, POSTURE.text, "stand")?,
            stand_beyond: pipeline(POSTURE.file, POSTURE.text, "stand_beyond")?,
            point_out: pipeline("glance.wgsl", GLANCE, "point_out")?,
            enclose: pipeline("glance.wgsl", GLANCE, "enclose")?,
            surround: pipeline("surround.wgsl", SURROUND, "surround")?,
        })
    }

    /// Кольца вокруг частей, в пикселях проекта от середины кадра. У линии вместо кольца — точки её хода.
    pub fn rings(&self, gpu: &Gpu, posture: &Posture) -> Result<Vec<Vec<[f32; 2]>>> {
        let skeleton = &posture.skeleton;
        if skeleton.is_breakable {
            return self.broken_rings(gpu, posture);
        }
        let wanted = Wanted::of(posture);
        if wanted.entries.is_empty() {
            return Ok(Vec::new());
        }
        let count = if wanted.rings.is_empty() {
            wanted.groups.len()
        } else {
            wanted.entries.len()
        };
        let answer = gpu.create_storage(Purpose::Simulation, bytes(count))?;
        let entries = gpu.create_geometry(&[cast_slice(&wanted.entries)])?;
        let groups: &[[u32; 2]] = if wanted.groups.is_empty() {
            &[[0; 2]]
        } else {
            &wanted.groups
        };
        let groups = gpu.create_geometry(&[cast_slice(groups)])?;
        let mut work = gpu.computation()?;
        let places = self.stood(&mut work, posture)?;
        let buffers = [&places, &entries, &groups, &answer];
        let order = [count as u32, u32::from(skeleton.is_rigid)];
        if wanted.rings.is_empty() {
            run(&mut work, &self.enclose, &buffers, bytes_of(&order), count)?;
        } else {
            let groups = count.div_ceil(GROUP);
            run(
                &mut work,
                &self.point_out,
                &buffers,
                bytes_of(&order),
                groups,
            )?;
        }
        let whole = Slice {
            buffer: &answer,
            offset: 0,
        };
        let told = work.download(whole, bytes(count))?;
        let submission = work.submit()?;
        let told = told.read(gpu, submission, PATIENCE)?;
        let told: Vec<[f32; 4]> = bytemuck::pod_collect_to_vec(told);
        Ok(wanted.answered(&told))
    }

    /// Рамка вокруг целого или вокруг всех его осколков: по одной на часть.
    fn broken_rings(&self, gpu: &Gpu, posture: &Posture) -> Result<Vec<Vec<[f32; 2]>>> {
        let skeleton = &posture.skeleton;
        let parts = skeleton.heads.iter().flatten().count().min(MOST_RINGS);
        if parts == 0 {
            return Ok(Vec::new());
        }
        let shards = posture.after.shards_or(&skeleton.bones)?;
        let answer = gpu.create_storage(Purpose::Simulation, bytes(parts * 2))?;
        let mut work = gpu.computation()?;
        let places = self.stood(&mut work, posture)?;
        let buffers = [&places, &skeleton.cells, &shards, &answer];
        let pixels = posture.units.pixels;
        let order = [skeleton.cell_count as f32, pixels];
        run(&mut work, &self.surround, &buffers, bytes_of(&order), parts)?;
        let whole = Slice {
            buffer: &answer,
            offset: 0,
        };
        let told = work.download(whole, bytes(parts * 2))?;
        let submission = work.submit()?;
        let told = told.read(gpu, submission, PATIENCE)?;
        let told: Vec<[f32; 2]> = bytemuck::pod_collect_to_vec(told);
        let rings = told.chunks(4).map(<[_]>::to_vec);
        // У части, от которой ничего не видно, углов нет.
        Ok(rings
            .filter(|ring| ring.iter().flatten().all(|side| side.is_finite()))
            .collect())
    }

    /// Ставит позу и отдаёт буфер с её местами.
    fn stood(&self, work: &mut Computation, posture: &Posture) -> Result<Buffer> {
        let skeleton = &posture.skeleton;
        let gpu = work.gpu().clone();
        let places = gpu.create_storage(Purpose::Simulation, bytes(skeleton.slots))?;
        let nothing = [[0.0_f32; 2]];
        let leads: &[[f32; 2]] = if posture.leads.is_empty() {
            &nothing
        } else {
            &posture.leads
        };
        let leads = gpu.create_geometry(&[cast_slice(leads)])?;
        let order = Standing::of(posture, [0.0; 2], 0);
        let shards = posture.after.shards_or(&skeleton.bones)?;
        let before = posture.before.records.buffer()?;
        let after = posture.after.records.buffer()?;
        let buffers = [
            &skeleton.bones,
            &skeleton.tears,
            &skeleton.patches,
            &skeleton.beyond,
            &before,
            &after,
            &leads,
            &places,
            &shards,
        ];
        let slots = skeleton.slots.div_ceil(GROUP);
        run(work, &self.stand, &buffers, bytes_of(&order), slots)?;
        if skeleton.patch_count > 0 {
            let patches = skeleton.patch_count;
            run(
                work,
                &self.stand_beyond,
                &buffers,
                bytes_of(&order),
                patches,
            )?;
        }
        Ok(places)
    }

    /// Все места позы, по списку на часть. Только для проверок: в работе места видеопамять не покидают.
    #[cfg(any(test, feature = "test-support"))]
    pub fn places(&self, gpu: &Gpu, posture: &Posture) -> Result<Vec<Option<Vec<[f32; 4]>>>> {
        let skeleton = &posture.skeleton;
        let mut work = gpu.computation()?;
        let places = self.stood(&mut work, posture)?;
        let whole = Slice {
            buffer: &places,
            offset: 0,
        };
        let told = work.download(whole, bytes(skeleton.slots))?;
        let submission = work.submit()?;
        let told = told.read(gpu, submission, PATIENCE)?;
        let told: Vec<[f32; 4]> = bytemuck::pod_collect_to_vec(told);
        let mut sides = skeleton.sides.iter();
        let parts = skeleton.heads.iter().map(|head| {
            let head = (*head)?;
            // У твёрдой части два числа: поворот и место. У гибкой сетка стоит за двумя записями о ней самой.
            let own = match skeleton.is_rigid {
                true => head..head + 2,
                false => {
                    let [columns, rows] = sides.next()?;
                    head + 2..head + 2 + columns * rows
                }
            };
            Some(told[own].to_vec())
        });
        Ok(parts.collect())
    }
}

const fn bytes(places: usize) -> u64 {
    let places = if places == 0 { 1 } else { places };
    places as u64 * 16
}

fn run(
    work: &mut Computation,
    pipeline: &ComputePipeline,
    buffers: &[&Buffer],
    parameters: &[u8],
    groups: usize,
) -> Result<()> {
    Ok(work.dispatch(&Dispatch {
        pipeline,
        textures: &[],
        buffers,
        parameters,
        groups: [groups as u32, 1, 1],
    })?)
}

impl Wanted {
    fn of(posture: &Posture) -> Self {
        let skeleton = &posture.skeleton;
        let heads: Vec<usize> = skeleton.heads.iter().flatten().copied().collect();
        let mut wanted = Self {
            entries: Vec::new(),
            groups: Vec::new(),
            rings: Vec::new(),
        };
        if skeleton.is_rigid {
            // Место части лежит во второй её записи.
            let parts = heads.iter().map(|head| [*head as u32 + 1, 1]);
            wanted.entries = parts.collect();
            wanted.groups = shared_out(wanted.entries.len());
            return wanted;
        }
        let is_line = skeleton.sides.iter().all(|[_, rows]| *rows == 1);
        if heads.len() > MOST_RINGS && !is_line {
            let parts = heads.iter().zip(&skeleton.sides);
            let parts =
                parts.map(|(head, [columns, rows])| [*head as u32 + 2, (columns * rows) as u32]);
            wanted.entries = parts.collect();
            wanted.groups = shared_out(wanted.entries.len());
            return wanted;
        }
        // Из сотни прядей ход показывают те, что стоят поровну.
        let every = heads.len().div_ceil(MOST_RINGS).max(1);
        let parts = heads
            .iter()
            .zip(&skeleton.sides)
            .skip(every / 2)
            .step_by(every);
        for (head, sides) in parts {
            let border = border(*sides, usize::from(skeleton.patch_count > 0));
            let every = border.len().div_ceil(MOST_POINTS).max(1);
            let last = border.len().saturating_sub(1);
            let is_open = sides[1] == 1;
            let kept = border.iter().enumerate();
            // Конец линии нужен всегда, а кольцо замкнётся само.
            let kept = kept.filter(|(number, _)| number % every == 0 || is_open && *number == last);
            let before = wanted.entries.len();
            wanted
                .entries
                .extend(kept.map(|(_, place)| [(head + 2 + place) as u32, 1]));
            wanted.rings.push(wanted.entries.len() - before);
        }
        wanted
    }

    fn answered(&self, told: &[[f32; 4]]) -> Vec<Vec<[f32; 2]>> {
        if self.rings.is_empty() {
            let boxes = told.iter().map(|[left, top, right, bottom]| {
                vec![
                    [*left, *top],
                    [*right, *top],
                    [*right, *bottom],
                    [*left, *bottom],
                ]
            });
            return boxes.collect();
        }
        let mut told = told.iter().map(|[x, y, ..]| [*x, *y]);
        let rings = self.rings.iter();
        rings
            .map(|count| told.by_ref().take(*count).collect())
            .collect()
    }
}

/// Делит части на соседние группы поровну.
fn shared_out(parts: usize) -> Vec<[u32; 2]> {
    let size = parts.div_ceil(MOST_RINGS).max(1);
    let firsts = (0..parts).step_by(size);
    firsts
        .map(|first| [first as u32, size.min(parts - first) as u32])
        .collect()
}

/// Места по краю сетки, обойдённому по кругу; у линии — все подряд. `inset` — сколько рядов от края отступить: сетка
/// мягкого шире его самого на клетку.
fn border([columns, rows]: [usize; 2], inset: usize) -> Vec<usize> {
    if rows < 2 || columns < 2 {
        return (0..columns * rows).collect();
    }
    let inset = if columns.min(rows) > 2 * inset + 1 {
        inset
    } else {
        0
    };
    let (right, low) = (columns - inset - 1, rows - inset - 1);
    let above = (inset..right).map(|column| (column, inset));
    let aside = (inset..low).map(|row| (right, row));
    let below = (inset + 1..=right).rev().map(|column| (column, low));
    let back = (inset + 1..=low).rev().map(|row| (inset, row));
    let around = above.chain(aside).chain(below).chain(back);
    around.map(|(column, row)| row * columns + column).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_border_goes_around_once() {
        assert_eq!(border([3, 3], 0), [0, 1, 2, 5, 8, 7, 6, 3]);
        assert_eq!(border([5, 5], 1), [6, 7, 8, 13, 18, 17, 16, 11]);
        assert_eq!(
            border([3, 3], 1).len(),
            8,
            "внутри рамки ничего не осталось бы"
        );
        assert_eq!(border([4, 1], 0), [0, 1, 2, 3]);
        assert_eq!(border([0, 0], 0), Vec::<usize>::new());
    }

    /// Частей сколько угодно, а рамок не больше отведённого, и каждая часть попала ровно в одну.
    #[test]
    fn the_answer_does_not_grow_with_parts() {
        for parts in [1, 16, 17, 50, 5000] {
            let groups = shared_out(parts);
            assert!(groups.len() <= MOST_RINGS, "{parts}");
            let mut next = 0;
            for [first, count] in groups {
                assert_eq!(first, next);
                next += count;
            }
            assert_eq!(next as usize, parts);
        }
        assert_eq!(shared_out(0), Vec::<[u32; 2]>::new());
    }
}
