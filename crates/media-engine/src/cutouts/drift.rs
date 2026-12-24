//! Куда между соседними кадрами сдвинулось то, что видно у края предмета. По этим сдвигам показ сравнивает маски
//! соседних кадров и убирает дрожание.
use super::{
    film::Cover,
    moves::{Moves, calm_node},
};
use crate::error::Result;
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Recorder, Size, Slice, Texture,
};
use std::time::Duration;

/// Узел стоит посередине клетки из стольких точек кадра. Столько же в клетке плёнки: у пустой клетки края нет.
pub(crate) const CELL: u32 = 8;
/// Самая крупная картинка, на которой ищут: вдвое меньше кадра. Мельче — одно зерно.
const FINEST: u32 = 1;
/// Самая мелкая: в 32 раза меньше кадра. На ней находят сдвиги примерно до восьмой доли высоты.
const COARSEST: u32 = 5;
/// Дольше исправная видеокарта один кадр не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Сдвиги между двумя соседними кадрами файла.
pub(super) struct Pair {
    /// Откуда взять точку раннего кадра в позднем.
    pub(super) forth: Moves,
    /// И точку позднего в раннем.
    pub(super) back: Moves,
}

pub(super) struct Drift {
    gpu: Gpu,
    luma: ComputePipeline,
    shrink: ComputePipeline,
    seek: ComputePipeline,
    size: Size,
    /// Яркость прошлого и нынешнего кадра во всех размерах.
    seen: [Buffer; 2],
    shifts: Buffer,
    /// Сколько кадров показали.
    count: usize,
    /// Сдвиги между двумя последними, если их уже измерили.
    way: Option<Way>,
}

/// Куда ушла картинка между двумя последними кадрами. Сдвиги — в точках кадра.
pub(super) struct Way {
    pub(super) size: Size,
    pub(super) nodes: Size,
    /// Из прошлого кадра в новый.
    pub(super) there: Vec<[f32; 2]>,
    /// Из нового в прошлый.
    pub(super) back: Vec<[f32; 2]>,
}

impl Way {
    /// Куда ушла точка прошлого кадра и на сколько не сошёлся обратный путь.
    pub(super) fn step(&self, at: [f32; 2]) -> ([f32; 2], f32) {
        let there = self.around(&self.there, at);
        let back = self.around(&self.back, [at[0] + there[0], at[1] + there[1]]);
        (there, (there[0] + back[0]).hypot(there[1] + back[1]))
    }

    /// Сдвиг между узлами. Одинокий промах узла соседи поправляют.
    fn around(&self, shifts: &[[f32; 2]], at: [f32; 2]) -> [f32; 2] {
        let place = at.map(|at| at / CELL as f32 - 0.5);
        let first = place.map(f32::floor);
        let mut sum = [0.0; 2];
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let step = [x as f32, y as f32];
            let weight: f32 = [0, 1]
                .map(|axis| {
                    let share = place[axis] - first[axis];
                    step[axis] * share + (1.0 - step[axis]) * (1.0 - share)
                })
                .iter()
                .product();
            let node = [first[0] as i32 + x, first[1] as i32 + y];
            let own = calm_node(self.nodes, shifts, node);
            sum = [0, 1].map(|axis| sum[axis] + own[axis] * weight);
        }
        sum
    }
}

impl Drift {
    pub(super) fn new(gpu: Gpu, size: Size) -> Result<Self> {
        let shared = include_str!("../tracking/shaders/pyramid.wgsl");
        let build = |label, text| {
            let wgsl = format!(
                "const FINEST = {FINEST}u;\nconst COARSEST = {COARSEST}u;\n{shared}\n{text}"
            );
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        let points: u64 = (0..=COARSEST).map(|number| area(level(size, number))).sum();
        let nodes: u64 = (FINEST..=COARSEST).map(|it| area(nodes(size, it))).sum();
        gpu.make_room(points * 8 + nodes * 8)?;
        let luma = || gpu.create_storage(Purpose::Table, points * 4);
        Ok(Self {
            luma: build(
                "cutouts/luma",
                include_str!("../tracking/shaders/luma.wgsl"),
            )?,
            shrink: build(
                "cutouts/shrink",
                include_str!("../tracking/shaders/shrink.wgsl"),
            )?,
            seek: build("cutouts/drift", include_str!("shaders/drift.wgsl"))?,
            size,
            seen: [luma()?, luma()?],
            shifts: gpu.create_storage(Purpose::Table, nodes * 8)?,
            count: 0,
            way: None,
            gpu,
        })
    }

    /// Показывает следующий кадр прохода. Помнится он и тот, что был перед ним.
    pub(super) fn see(&mut self, picture: &Texture) -> Result<()> {
        self.count += 1;
        self.way = None;
        let mut recorder = self.gpu.recorder()?;
        let base = [self.size.width, self.size.height];
        let newest = &self.seen[self.count % 2];
        recorder.dispatch(&Dispatch {
            pipeline: &self.luma,
            textures: &[picture],
            buffers: &[newest],
            parameters: bytemuck::cast_slice(&base),
            groups: groups(self.size, 8),
        })?;
        for number in 1..=COARSEST {
            recorder.dispatch(&Dispatch {
                pipeline: &self.shrink,
                textures: &[],
                buffers: &[newest],
                parameters: bytemuck::cast_slice(&[base[0], base[1], number, 0]),
                groups: groups(level(self.size, number), 8),
            })?;
        }
        recorder.submit()?;
        Ok(())
    }

    /// Сдвиги между двумя последними кадрами повсюду. `None` — кадр пока один.
    pub(super) fn way(&mut self) -> Result<Option<&Way>> {
        if self.count < 2 {
            return Ok(None);
        }
        if self.way.is_none() {
            self.way = Some(Way {
                size: self.size,
                nodes: nodes(self.size, FINEST),
                there: self.shifts(self.count + 1)?,
                back: self.shifts(self.count)?,
            });
        }
        Ok(self.way.as_ref())
    }

    /// Те же сдвиги там, где у масок этих кадров есть край. `order` — где в файле новый кадр относительно прошлого.
    pub(super) fn pair(&mut self, last: Seen<'_>, order: Order) -> Result<Option<Pair>> {
        let Some(way) = self.way()? else {
            return Ok(None);
        };
        let moves = |shifts: &[[f32; 2]]| {
            Moves::near_edge(way.nodes, shifts, way.size.width, [last.old, last.new])
        };
        let (from_old, from_new) = (moves(&way.there), moves(&way.back));
        Ok(Some(match order {
            Order::Later => Pair {
                forth: from_old,
                back: from_new,
            },
            Order::Earlier => Pair {
                forth: from_new,
                back: from_old,
            },
        }))
    }

    /// Ищет точки кадра с номером `now` в другом из двух последних.
    fn shifts(&self, now: usize) -> Result<Vec<[f32; 2]>> {
        let mut recorder = self.gpu.recorder()?;
        let (own, other) = (&self.seen[now % 2], &self.seen[(now + 1) % 2]);
        for number in (FINEST..=COARSEST).rev() {
            self.seek(&mut recorder, [own, other], number)?;
        }
        // Самая крупная картинка лежит первой.
        let found = Slice {
            buffer: &self.shifts,
            offset: 0,
        };
        let bytes = area(nodes(self.size, FINEST)) * 8;
        let download = recorder.download(found, bytes)?;
        let submission = recorder.submit()?;
        let bytes = download.read(&self.gpu, submission, PATIENCE)?;
        Ok(bytemuck::cast_slice(bytes).to_vec())
    }

    fn seek(&self, recorder: &mut Recorder, [own, other]: [&Buffer; 2], number: u32) -> Result<()> {
        // Параметры шейдера дополняются до шестнадцати байт.
        let parameters = [self.size.width, self.size.height, number, 0];
        recorder.dispatch(&Dispatch {
            pipeline: &self.seek,
            textures: &[],
            buffers: &[own, other, &self.shifts],
            parameters: bytemuck::cast_slice(&parameters),
            groups: groups(nodes(self.size, number), 4),
        })?;
        Ok(())
    }
}

/// Маски двух последних кадров.
pub(super) struct Seen<'a> {
    pub(super) old: &'a Cover,
    pub(super) new: &'a Cover,
}

/// Где в файле новый кадр относительно прошлого.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    Later,
    Earlier,
}

/// Размер кадра, уменьшенного вдвое `number` раз: те же правила в `pyramid.wgsl`.
fn level(size: Size, number: u32) -> Size {
    let side = |side: u32| (side >> number).max(1);
    Size::new(side(size.width), side(size.height))
}

/// Сетка узлов на картинке этого размера: те же правила в `drift.wgsl`.
fn nodes(size: Size, number: u32) -> Size {
    let level = level(size, number);
    let cell = CELL >> FINEST;
    Size::new(level.width.div_ceil(cell), level.height.div_ceil(cell))
}

fn area(size: Size) -> u64 {
    u64::from(size.width) * u64::from(size.height)
}

fn groups(size: Size, side: u32) -> [u32; 3] {
    [size.width.div_ceil(side), size.height.div_ceil(side), 1]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::test_support::gpu;
    use gpu::Format;

    const SIZE: Size = Size {
        width: 640,
        height: 360,
    };
    /// Середина предмета на раннем кадре и его половина стороны.
    const MIDDLE: [f32; 2] = [300.0, 180.0];
    const HALF: f32 = 60.0;

    /// Узор без повторов: по нему видно, откуда взята точка.
    fn pattern([x, y]: [f32; 2]) -> f32 {
        let waves = [
            (0.31, 0.17, 0.0),
            (-0.13, 0.29, 1.7),
            (0.07, -0.05, 0.4),
            (0.023, 0.041, 2.2),
        ];
        let sum: f32 = waves
            .iter()
            .map(|(a, b, c)| (a * x + b * y + c).sin())
            .sum();
        0.5 + sum / 10.0
    }

    /// Предмет едет по фону, а фон чуть-чуть сдвигает рука оператора.
    fn picture(moved: [f32; 2], hand: [f32; 2]) -> (Texture, Cover) {
        let place = |place: u32| [place % SIZE.width, place / SIZE.width].map(|it| it as f32);
        let is_own = |[x, y]: [f32; 2]| {
            let far = |at: f32, axis: usize| (at - MIDDLE[axis] - moved[axis]).abs() < HALF;
            far(x, 0) && far(y, 1)
        };
        let count = SIZE.width * SIZE.height;
        let pixels = (0..count).map(place).flat_map(|[x, y]| {
            let light = if is_own([x, y]) {
                pattern([(x - moved[0]) * 1.3 + 900.0, (y - moved[1]) * 1.3])
            } else {
                0.7 * pattern([x - hand[0], y - hand[1]])
            };
            let byte = (light * 255.0) as u8;
            [byte, byte, byte, 255]
        });
        let pixels: Vec<u8> = pixels.collect();
        let stride = SIZE.width as usize * 4;
        let texture = gpu()
            .upload_texture(Purpose::Source, SIZE, Format::Rgba8, &pixels, stride)
            .unwrap();
        let points = (0..count)
            .map(place)
            .map(|at| if is_own(at) { 255 } else { 0 });
        let cover = Cover {
            width: SIZE.width,
            height: SIZE.height,
            points: points.collect(),
        };
        (texture, cover)
    }

    /// Самый большой промах узлов внутри предмета возле его края, в точках кадра.
    fn miss(moves: &Moves, middle: [f32; 2], wanted: [f32; 2]) -> f32 {
        let mut worst = 0.0_f32;
        let mut count = 0;
        for (place, shift) in moves.shifts.iter().enumerate() {
            let place = place as u32;
            let at = [place % moves.nodes.width, place / moves.nodes.width];
            let at = at.map(|node| (node as f32 + 0.5) * CELL as f32);
            // Окно сравнения не должно заходить за край: там честного ответа нет.
            let is_inside = [0, 1]
                .iter()
                .all(|axis| (at[*axis] - middle[*axis]).abs() < HALF - 8.0);
            if let Some(shift) = shift.filter(|_| is_inside) {
                count += 1;
                for axis in [0, 1] {
                    let pixels = shift[axis] * SIZE.width as f32;
                    worst = worst.max((pixels - wanted[axis]).abs());
                }
            }
        }
        assert!(count > 20, "у края {count} узлов");
        worst
    }

    #[test]
    fn the_object_and_the_way_back_are_measured_to_a_part_of_a_point() {
        for moved in [[0.0, 0.0], [2.3, -1.6], [-17.4, 9.2]] {
            let (first, old) = picture([0.0; 2], [0.0; 2]);
            let (second, new) = picture(moved, [0.4, 0.0]);
            let after = [MIDDLE[0] + moved[0], MIDDLE[1] + moved[1]];
            let back = moved.map(|shift| -shift);
            let mut drift = Drift::new(gpu(), SIZE).unwrap();
            drift.see(&first).unwrap();
            let seen = || Seen {
                old: &old,
                new: &new,
            };
            assert!(drift.pair(seen(), Order::Later).unwrap().is_none());
            drift.see(&second).unwrap();
            let pair = drift.pair(seen(), Order::Later).unwrap().unwrap();
            let worst = [
                miss(&pair.forth, MIDDLE, moved),
                miss(&pair.back, after, back),
            ];
            assert!(
                worst.iter().all(|miss| *miss < 0.35),
                "{moved:?}: {worst:?}"
            );
            // Те же кадры, пройденные назад, — та же запись на плёнке, только наоборот.
            let turned = drift.pair(seen(), Order::Earlier).unwrap().unwrap();
            assert_eq!(turned.forth, pair.back);
            assert_eq!(turned.back, pair.forth);
        }
    }
}
