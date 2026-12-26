//! Как физика ставит картинку: тела лежат в видеопамяти, и процессор только называет, какие два шага взять и из чего
//! сложена сетка. Сами места он не видит.
use super::TapePiece;
use crate::error::Result;
use gpu::{Buffer, Gpu};
use std::{fmt, hash::Hasher, ops::Range, sync::Arc};

/// Записи всех тел после одного шага: место, поворот или глубина, порванные связи.
#[derive(Clone)]
pub struct BodyRecords {
    pub records: TapePiece,
    /// Номер записи первого тела.
    pub first: usize,
    /// Клетки осколков. `None` — в мире нечему биться.
    pub shards: Option<TapePiece>,
}

/// Тело, за которое держится место, и где оно стояло, когда его отпустили: до того шага расчёт за него не отвечает.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bearer {
    pub body: usize,
    /// Место и поворот; у узелка вместо поворота — глубина.
    pub rest: [f32; 3],
    /// Шаг от начала мира.
    pub released: i32,
}

/// Чем держится место сетки.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MeshPlace {
    /// Узелок. `spot` — где он в нетронутом предмете.
    Knot { bearer: Bearer, spot: [f32; 2] },
    /// Узелка нет: место продолжает соседей, см. [`Beyond`].
    Empty { spot: [f32; 2] },
    /// Точка из [`Posture::leads`]: её ведёт анимация.
    Led { lead: usize },
    /// Точка тела, а пока тело не отпустили — та же точка анимации.
    Held {
        bearer: Bearer,
        arm: [f32; 2],
        lead: usize,
    },
}

/// Пустое место и те, кого оно продолжает: сосед и следующий за ним по той же прямой.
#[derive(Clone, Debug, PartialEq)]
pub struct Beyond {
    pub place: usize,
    pub supports: Vec<(usize, Option<usize>)>,
}

/// Порванная связь `tie` тела `body` открывает разрыв у места `gap`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tear {
    pub body: usize,
    pub tie: usize,
    pub gap: usize,
}

/// Одна сетка узелков.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// Узелков в ряду.
    pub columns: usize,
    /// Прямоугольник картинки под сеткой: углы от середины клипа.
    pub window: [[f32; 2]; 2],
    pub places: Vec<MeshPlace>,
    /// По порядку: каждое место стоит на тех, что уже известны.
    pub beyond: Vec<Beyond>,
    pub tears: Vec<Tear>,
}

/// Предмет, который бьётся: тело целого и его осколки.
#[derive(Clone, Debug, PartialEq)]
pub struct Breakable {
    pub whole: Bearer,
    /// Тела осколков.
    pub shards: Range<usize>,
    /// Где начинается запись первого из них среди клеток мира: по [`SHARD_RECORDS`] на каждый.
    pub cells: usize,
    /// Середина целого в точках картинки, от её середины.
    pub middle: [f32; 2],
    /// Сколько точек картинки в единице расчёта, вширь и ввысь.
    pub pixels: [f32; 2],
    /// Во сколько раз предмет больше своей картинки.
    pub size: f32,
    /// Верхний левый и нижний правый угол целого от его середины, в единицах расчёта.
    pub bounds: [[f32; 2]; 2],
}

/// Записей на осколок среди клеток: заголовок и стороны. То же число — `CELL` в шейдерах физики.
pub const SHARD_RECORDS: usize = 13;

/// Из чего сложена картинка.
#[derive(Clone, Debug, PartialEq)]
pub enum SkeletonPlan {
    /// Части гнутся: ткань, мягкое, пряди верёвки. `None` — у части сетки нет.
    Bent(Vec<Option<Mesh>>),
    /// Части едут вместе со своими телами и формы не меняют.
    Rigid(Vec<Option<Bearer>>),
    /// Части едут целыми, а от сильного удара рассыпаются.
    Breakable(Vec<Option<Breakable>>),
}

/// Поля те же, что у `Bone` в `posture.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BoneRecord {
    kind: u32,
    body: u32,
    released: i32,
    lead: u32,
    spot: [f32; 2],
    first_tear: u32,
    tears: u32,
    rest: [f32; 4],
}

/// Виды костей: первые числа `posture.wgsl`.
mod kind {
    pub(super) const STILL: u32 = 0;
    pub(super) const KNOT: u32 = 1;
    pub(super) const EMPTY: u32 = 2;
    pub(super) const LED: u32 = 3;
    pub(super) const HELD: u32 = 4;
    pub(super) const TURN: u32 = 5;
    pub(super) const PLACE: u32 = 6;
    pub(super) const WINDOW: u32 = 7;
    pub(super) const WHOLE: u32 = 8;
    pub(super) const SHARD: u32 = 9;
}

/// Поля те же, что у `Patch` в `posture.wgsl`: одна сетка, у которой есть пустые места.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PatchRecord {
    /// Первое место сетки и сколько их.
    first: u32,
    places: u32,
    /// Её пустые места среди всех.
    first_beyond: u32,
    beyond: u32,
}

/// Пустое место: какое, где начинаются его опоры и сколько их; за ними в том же списке сами опоры — сосед и
/// следующий за ним.
type BeyondRecord = [u32; 4];

const NOBODY: u32 = u32::MAX;

/// Скелет в видеопамяти. Собирается один раз на мир.
pub struct Skeleton {
    pub(crate) bones: Buffer,
    pub(crate) tears: Buffer,
    pub(crate) patches: Buffer,
    pub(crate) beyond: Buffer,
    /// Клетки всех сеток: начало сетки, столбец, ряд. У бьющегося — всё, что придётся нарисовать: начало части, место осколка
    /// в позе и его запись среди клеток мира; у целого оба числа — нули.
    pub(crate) cells: Buffer,
    pub(crate) cell_count: usize,
    pub(crate) patch_count: usize,
    /// Записей в готовой позе.
    pub(crate) slots: usize,
    /// Где в позе начинается каждая часть.
    pub(crate) heads: Vec<Option<usize>>,
    pub(crate) is_rigid: bool,
    pub(crate) is_breakable: bool,
    /// Столбцов и рядов в каждой сетке, которая гнётся.
    pub(crate) sides: Vec<[usize; 2]>,
    /// За каким телом едет каждая часть, если она не гнётся.
    pub(crate) bearers: Vec<Option<Bearer>>,
    print: u64,
}

#[derive(Default)]
struct Records {
    bones: Vec<BoneRecord>,
    tears: Vec<[u32; 2]>,
    patches: Vec<PatchRecord>,
    beyond: Vec<BeyondRecord>,
    supports: Vec<BeyondRecord>,
    cells: Vec<[f32; 4]>,
}

impl BoneRecord {
    const EMPTY: Self = Self {
        kind: kind::STILL,
        body: 0,
        released: 0,
        lead: 0,
        spot: [0.0; 2],
        first_tear: 0,
        tears: 0,
        rest: [0.0; 4],
    };

    fn borne(kind: u32, bearer: &Bearer) -> Self {
        let [x, y, turn] = bearer.rest;
        Self {
            kind,
            body: bearer.body as u32,
            released: bearer.released,
            rest: [x, y, turn, 0.0],
            ..Self::EMPTY
        }
    }

    const fn still(rest: [f32; 4]) -> Self {
        Self {
            rest,
            ..Self::EMPTY
        }
    }
}

impl Mesh {
    fn rows(&self) -> usize {
        self.places.len() / self.columns.max(1)
    }

    fn add_to(&self, records: &mut Records) -> usize {
        let head = records.bones.len();
        let [[left, top], [right, bottom]] = self.window;
        let size = [self.columns as f32, self.rows() as f32, 0.0, 0.0];
        records.bones.push(BoneRecord::still(size));
        let window = [left, top, right, bottom];
        records.bones.push(BoneRecord {
            kind: kind::WINDOW,
            ..BoneRecord::still(window)
        });
        let first = records.bones.len() as u32;
        for (number, place) in self.places.iter().enumerate() {
            let bone = match place {
                MeshPlace::Knot { bearer, spot } => BoneRecord {
                    spot: *spot,
                    ..BoneRecord::borne(kind::KNOT, bearer)
                },
                MeshPlace::Empty { spot } => BoneRecord {
                    kind: kind::EMPTY,
                    spot: *spot,
                    ..BoneRecord::EMPTY
                },
                MeshPlace::Led { lead } => BoneRecord {
                    kind: kind::LED,
                    lead: *lead as u32,
                    ..BoneRecord::EMPTY
                },
                MeshPlace::Held { bearer, arm, lead } => BoneRecord {
                    spot: *arm,
                    lead: *lead as u32,
                    ..BoneRecord::borne(kind::HELD, bearer)
                },
            };
            let first_tear = records.tears.len() as u32;
            let own = self.tears.iter().filter(|tear| tear.gap == number);
            let own = own.map(|tear| [tear.body as u32, tear.tie as u32]);
            records.tears.extend(own);
            records.bones.push(BoneRecord {
                first_tear,
                tears: records.tears.len() as u32 - first_tear,
                ..bone
            });
        }
        if !self.beyond.is_empty() {
            records.patches.push(PatchRecord {
                first,
                places: self.places.len() as u32,
                first_beyond: records.beyond.len() as u32,
                beyond: self.beyond.len() as u32,
            });
        }
        for Beyond { place, supports } in &self.beyond {
            let start = records.supports.len() as u32;
            let count = supports.len() as u32;
            records.beyond.push([*place as u32, start, count, 0]);
            let supports = supports.iter().map(|(beside, behind)| {
                let behind = behind.map_or(NOBODY, |behind| behind as u32);
                [*beside as u32, behind, 0, 0]
            });
            records.supports.extend(supports);
        }
        for row in 0..self.rows().saturating_sub(1) {
            for column in 0..self.columns - 1 {
                let cell = [head as f32, column as f32, row as f32, 0.0];
                records.cells.push(cell);
            }
        }
        head
    }
}

impl Breakable {
    /// Поворот и место целого — как у твёрдой части: на них едет всё, что ему принадлежит. За ними середина и масштаб
    /// картинки, размер предмета, его углы, само целое, осколки подряд.
    fn add_to(&self, records: &mut Records) -> usize {
        let head = records.bones.len();
        for kind in [kind::TURN, kind::PLACE] {
            records.bones.push(BoneRecord::borne(kind, &self.whole));
        }
        let ([x, y], [across, down]) = (self.middle, self.pixels);
        let onto = BoneRecord::still([x, y, across, down]);
        let whole = BoneRecord {
            spot: [self.size, 0.0],
            ..BoneRecord::borne(kind::WHOLE, &self.whole)
        };
        let size = BoneRecord::still([self.size, 0.0, 0.0, 0.0]);
        let [[left, top], [right, bottom]] = self.bounds;
        let bounds = BoneRecord::still([left, top, right, bottom]);
        records.bones.extend([onto, size, bounds, whole]);
        records.cells.push([head as f32, 0.0, 0.0, 0.0]);
        for (number, body) in self.shards.clone().enumerate() {
            let cell = self.cells + number * SHARD_RECORDS;
            let place = records.bones.len() as f32;
            records.cells.push([head as f32, place, cell as f32, 1.0]);
            records.bones.push(BoneRecord {
                body: body as u32,
                // Пока целое цело, осколок стоит на его теле.
                first_tear: self.whole.body as u32,
                lead: cell as u32,
                kind: kind::SHARD,
                ..whole
            });
        }
        head
    }
}

impl Skeleton {
    pub fn new(gpu: &Gpu, plan: &SkeletonPlan) -> Result<Self> {
        let mut records = Records::default();
        let heads: Vec<Option<usize>> = match plan {
            SkeletonPlan::Bent(meshes) => meshes
                .iter()
                .map(|mesh| Some(mesh.as_ref()?.add_to(&mut records)))
                .collect(),
            SkeletonPlan::Rigid(bearers) => bearers
                .iter()
                .map(|bearer| {
                    let bearer = bearer.as_ref()?;
                    let head = records.bones.len();
                    for kind in [kind::TURN, kind::PLACE] {
                        records.bones.push(BoneRecord::borne(kind, bearer));
                    }
                    Some(head)
                })
                .collect(),
            SkeletonPlan::Breakable(parts) => parts
                .iter()
                .map(|part| Some(part.as_ref()?.add_to(&mut records)))
                .collect(),
        };
        let sides = match plan {
            SkeletonPlan::Bent(meshes) => {
                let meshes = meshes.iter().flatten();
                meshes.map(|mesh| [mesh.columns, mesh.rows()]).collect()
            }
            SkeletonPlan::Rigid(_) | SkeletonPlan::Breakable(_) => Vec::new(),
        };
        let bearers = match plan {
            SkeletonPlan::Bent(_) => Vec::new(),
            SkeletonPlan::Rigid(bearers) => bearers.clone(),
            // Кто едет за разбитым, едет за тем, что было целым.
            SkeletonPlan::Breakable(parts) => {
                let parts = parts.iter();
                parts.map(|part| Some(part.as_ref()?.whole)).collect()
            }
        };
        let slots = records.bones.len();
        // Опоры лежат сразу за пустыми местами: так шейдеру хватает одного списка.
        let shift = records.beyond.len() as u32;
        for beyond in &mut records.beyond {
            beyond[1] += shift;
        }
        records.beyond.append(&mut records.supports);
        let mut print = std::hash::DefaultHasher::new();
        print.write(bytemuck::cast_slice(&records.bones));
        print.write(bytemuck::cast_slice(&records.tears));
        print.write(bytemuck::cast_slice(&records.beyond));
        print.write(bytemuck::cast_slice(&records.cells));
        // Пустых буферов не бывает.
        let whole = |bytes: &[u8]| {
            let nothing = [0_u8; 48];
            gpu.create_geometry(&[if bytes.is_empty() { &nothing } else { bytes }])
        };
        Ok(Self {
            bones: whole(bytemuck::cast_slice(&records.bones))?,
            tears: whole(bytemuck::cast_slice(&records.tears))?,
            patches: whole(bytemuck::cast_slice(&records.patches))?,
            beyond: whole(bytemuck::cast_slice(&records.beyond))?,
            cells: whole(bytemuck::cast_slice(&records.cells))?,
            cell_count: records.cells.len(),
            patch_count: records.patches.len(),
            slots,
            heads,
            is_rigid: matches!(plan, SkeletonPlan::Rigid(_)),
            is_breakable: matches!(plan, SkeletonPlan::Breakable(_)),
            sides,
            bearers,
            print: print.finish(),
        })
    }

    /// Частей у клипа: букв, слов, прядей.
    pub const fn parts(&self) -> usize {
        self.heads.len()
    }
}

/// Перевод единиц расчёта в пиксели проекта от середины кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyUnits {
    pub pixels: f32,
    pub shift: [f32; 2],
}

/// Клип в один момент: скелет и два шага, между которыми он стоит.
#[derive(Clone)]
pub struct Posture {
    pub skeleton: Arc<Skeleton>,
    pub before: BodyRecords,
    pub after: BodyRecords,
    /// Шаг от начала мира, внутри которого лежит момент, и какая его доля прошла.
    pub step: i32,
    pub part: f32,
    pub units: BodyUnits,
    /// Точки кадра, которые ведёт анимация, в пикселях проекта от середины.
    pub leads: Vec<[f32; 2]>,
    /// Отпечаток всего, что считали до этого момента. Одинаковые входы на одной машине дают одинаковые места, поэтому
    /// кэшу самих мест знать не надо.
    pub print: u64,
}

impl fmt::Debug for Posture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Posture")
            .field("skeleton", &self.skeleton.print)
            .field("print", &self.print)
            .field("leads", &self.leads)
            .field("units", &self.units)
            .finish_non_exhaustive()
    }
}

/// Ради этого сравнения отпечаток и считают: места в видеопамяти процессору не видны.
impl PartialEq for Posture {
    fn eq(&self, other: &Self) -> bool {
        self.skeleton.print == other.skeleton.print
            && self.print == other.print
            && self.leads == other.leads
            && self.units == other.units
    }
}

impl BodyRecords {
    /// Клетки осколков, а пока их нет — то, чем занять вход шейдера.
    pub(crate) fn shards_or(&self, nothing: &Buffer) -> Result<Buffer> {
        self.shards
            .as_ref()
            .map_or_else(|| Ok(nothing.clone()), TapePiece::buffer)
    }

    /// Записи прямо из чисел: для проверок, где расчёта нет.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(gpu: &Gpu, records: &[[f32; 4]]) -> Result<Self> {
        let records = gpu.create_geometry(&[bytemuck::cast_slice(records)])?;
        Ok(Self {
            records: records.into(),
            first: 0,
            shards: None,
        })
    }

    /// То же для мира с осколками.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_shards(self, gpu: &Gpu, cells: &[[f32; 4]]) -> Result<Self> {
        let shards = gpu.create_geometry(&[bytemuck::cast_slice(cells)])?;
        let shards = Some(shards.into());
        Ok(Self { shards, ..self })
    }
}
