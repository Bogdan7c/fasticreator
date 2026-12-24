//! Чистит один кадр по соседним. Всё считает видеокарта: кадры в память компьютера не попадают.
//!
//! Шаги: размытая копия и пирамида яркости каждого кадра → движение до каждого соседа → доверие соседям по клеткам →
//! сложение. Второй раз доверие меряют по уже сложенному кадру: шума в нём мало, и сходство видно точнее. Последним
//! убирается остаток — по похожим точкам самого кадра.
use super::{
    NoiseLook,
    curve::{NoiseCurve, STEPS},
};
use crate::{
    error::{EngineError, Result},
    render::PACKING,
    timeline::PixelSize,
};
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Format, Gpu, Purpose, Recorder, Slice, Texture,
};
use std::{fmt::Write as _, time::Duration};

/// Точек в стороне группы шейдеров.
const GROUP: u32 = 8;
/// Размеров картинки, на которых ищут движение: половинный и ещё три раза вдвое мельче.
const LEVELS: usize = 4;
/// Блок, у которого один сдвиг, в точках того размера, где ищут.
const BLOCK: u32 = 8;
/// Клетка, у которой одно доверие, в точках кадра.
const CELL: u32 = 4;
/// Дольше исправная видеокарта не считает.
const PATIENCE: Duration = Duration::from_secs(20);

// Насколько строго отвергать непохожее. Числа не вкус, а минимум ошибки на роликах, у которых известна правда.
/// Первый заход: оба кадра шумные.
const FIRST_CAUTION: f32 = 1.5;
const SECOND_CAUTION: f32 = 1.0;
/// Насколько похожей должна быть точка того же кадра: у яркости строже, иначе пропали бы мелочи.
const LIGHT_SOFTNESS: f32 = 1.1;
const TINT_SOFTNESS: f32 = 2.0;

/// Кадр, подготовленный к сравнению. Копия дешёвая: внутри счётчики ссылок.
#[derive(Clone)]
pub(super) struct Seen {
    picture: Texture,
    calm: Texture,
    levels: Buffer,
}

/// Один размер картинки в общем буфере.
#[derive(Clone, Copy)]
struct Level {
    size: [u32; 2],
    grid: [u32; 2],
    start: u32,
    grid_start: u32,
}

struct Pipelines {
    calm: ComputePipeline,
    shrink: ComputePipeline,
    motion: ComputePipeline,
    settle: ComputePipeline,
    measure: ComputePipeline,
    compare: ComputePipeline,
    compare_again: ComputePipeline,
    weigh: ComputePipeline,
    merge: ComputePipeline,
    soften: ComputePipeline,
    halve: ComputePipeline,
    light: ComputePipeline,
    tint: ComputePipeline,
    finish: ComputePipeline,
}

/// Буферы, общие для всех кадров.
struct Desk {
    /// Готовые точки по пути в текстуру.
    points: Buffer,
    /// Сдвиги всех размеров, пока ищется один сосед.
    found: Buffer,
    /// Сдвиги до каждого соседа в точках кадра.
    shifts: Buffer,
    apart: Buffer,
    trust: Buffer,
    merged: Buffer,
    soft: Buffer,
    spread: Buffer,
    half_points: Buffer,
    half_spread: Buffer,
    light: Buffer,
    tint: Buffer,
    measured: Buffer,
}

pub(super) struct Cleaner {
    gpu: Gpu,
    size: PixelSize,
    look: NoiseLook,
    levels: [Level; LEVELS],
    pipelines: Pipelines,
    desk: Desk,
}

impl Cleaner {
    /// `size` — размер кадров, стороны чётные.
    pub(super) fn new(gpu: &Gpu, size: PixelSize, look: NoiseLook) -> Result<Self> {
        let look = look.limited();
        let near = look.neighbours * 2;
        let levels = levels_of(size);
        let [half, cells] =
            [2, CELL].map(|side| [size.width, size.height].map(|points| points.div_ceil(side)));
        let head = header(size, levels[0].grid, half, cells, near);
        let build = |label: &str, text: String| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: &format!("denoise/{label}"),
                wgsl: &format!("{head}{text}"),
                entry: "main",
            })
        };
        let alike = |channels: &str, skipped: &str, area: &str, softness: f32| {
            let text = include_str!("shaders/alike.wgsl")
                .replace("CHANNELS", channels)
                .replace("SKIPPED", skipped);
            format!("const AREA = {area};\nconst SOFTNESS = {softness:?};\n{text}")
        };
        let pipelines = Pipelines {
            calm: build("calm", include_str!("shaders/calm.wgsl").into())?,
            shrink: build("shrink", include_str!("shaders/shrink.wgsl").into())?,
            motion: build("motion", include_str!("shaders/motion.wgsl").into())?,
            settle: build("settle", include_str!("shaders/settle.wgsl").into())?,
            measure: build("measure", measuring())?,
            compare: build("compare", comparing(near, Round::First))?,
            compare_again: build("compare_again", comparing(near, Round::Second))?,
            weigh: build("weigh", include_str!("shaders/weigh.wgsl").into())?,
            merge: build("merge", merging(near))?,
            soften: build("soften", include_str!("shaders/soften.wgsl").into())?,
            halve: build(
                "halve",
                format!("{NOISE_OF}{}", include_str!("shaders/halve.wgsl")),
            )?,
            // У яркости берётся каждая вторая точка в шахматном порядке: вдвое быстрее, а ошибка та же.
            light: build(
                "light",
                alike("x", "(((x + y) & 1) != 0)", "SIZE", LIGHT_SOFTNESS),
            )?,
            tint: build("tint", alike("yz", "false", "HALF", TINT_SOFTNESS))?,
            finish: build("finish", include_str!("shaders/finish.wgsl").into())?,
        };
        let area = |[width, height]: [u32; 2]| u64::from(width) * u64::from(height);
        let whole = area([size.width, size.height]);
        let near = u64::from(near);
        let last = levels[LEVELS - 1];
        let grids = u64::from(last.grid_start) + area(last.grid);
        let sizes = [
            whole * 8,
            grids * 8,
            area(levels[0].grid) * near * 8,
            area(cells) * near * 4,
            area(cells) * near * 4,
            whole * 8,
            whole * 8,
            whole * 8,
            area(half) * 8,
            area(half) * 8,
            whole * 4,
            area(half) * 4,
            area([size.width / 8, size.height / 8]).max(1) * 16,
        ];
        gpu.make_room(sizes.iter().sum())?;
        let [
            points,
            found,
            shifts,
            apart,
            trust,
            merged,
            soft,
            spread,
            half_points,
            half_spread,
            light,
            tint,
            measured,
        ] = sizes.map(|bytes| gpu.create_storage(Purpose::Tensor, bytes));
        let desk = Desk {
            points: points?,
            found: found?,
            shifts: shifts?,
            apart: apart?,
            trust: trust?,
            merged: merged?,
            soft: soft?,
            spread: spread?,
            half_points: half_points?,
            half_spread: half_spread?,
            light: light?,
            tint: tint?,
            measured: measured?,
        };
        Ok(Self {
            gpu: gpu.clone(),
            size,
            look,
            levels,
            pipelines,
            desk,
        })
    }

    /// Готовит кадр к сравнению. Числа картинки уложены, как в лёгкой копии.
    pub(super) fn see(&self, picture: &Texture) -> Result<Seen> {
        let calm =
            self.gpu
                .create_texture(Purpose::Picture, self.size.into(), Format::Rgba16Float)?;
        let last = self.levels[LEVELS - 1];
        let points = last.start + last.size[0] * last.size[1];
        let levels = self
            .gpu
            .create_storage(Purpose::Tensor, u64::from(points) * 4)?;
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Шум: подготовка кадра");
        let whole = [self.size.width, self.size.height];
        dispatch(
            &mut recorder,
            &self.pipelines.calm,
            &[picture],
            &[&self.desk.points],
            &[],
            whole,
        )?;
        recorder.fill_from(&calm, all(&self.desk.points))?;
        let mut from = (whole, 0);
        for (number, level) in self.levels.iter().enumerate() {
            let [size, start] = [from.0, [from.1, level.start]];
            let step = [
                size[0],
                size[1],
                level.size[0],
                level.size[1],
                start[0],
                start[1],
                u32::from(number == 0),
                0,
            ];
            dispatch(
                &mut recorder,
                &self.pipelines.shrink,
                &[&calm],
                &[&levels],
                &step,
                level.size,
            )?;
            from = (level.size, level.start);
        }
        recorder.end_span(span);
        recorder.submit()?;
        Ok(Seen {
            picture: picture.clone(),
            calm,
            levels,
        })
    }

    /// Разница двух соседних кадров по клеткам: из неё выходит кривая шума.
    pub(super) fn measure(&self, own: &Seen, next: &Seen) -> Result<Vec<[f32; 4]>> {
        let mut recorder = self.gpu.recorder()?;
        self.follow(&mut recorder, own, next, 0, None)?;
        let cells = [self.size.width / 8, self.size.height / 8];
        dispatch(
            &mut recorder,
            &self.pipelines.measure,
            &[&own.picture, &own.calm, &next.picture],
            &[&self.desk.shifts, &self.desk.measured],
            &[],
            cells,
        )?;
        let order = recorder.download(all(&self.desk.measured), self.desk.measured.size())?;
        let submission = recorder.submit()?;
        let bytes = order.read(&self.gpu, submission, PATIENCE)?;
        let count = (cells[0] * cells[1]) as usize;
        Ok(bytemuck::cast_slice(bytes)
            .iter()
            .take(count)
            .copied()
            .collect())
    }

    /// Чистит кадр `own` ленты `ribbon`. Картинка в том же виде, в каком пришла.
    pub(super) fn clean(&self, ribbon: &[Seen], own: usize, curve: &Buffer) -> Result<Texture> {
        let Some(frame) = ribbon.get(own) else {
            return Err(EngineError::InvalidRequest(
                "такого кадра в ленте нет".into(),
            ));
        };
        let near = self.near(ribbon, own);
        // Чего нет, то заменяет сам кадр, а доверия ему ноль: шейдер один и тот же у начала файла и в середине.
        let present = near.iter().enumerate().fold(0u32, |bits, (place, seen)| {
            bits | (u32::from(seen.is_some()) << place)
        });
        // Кадр 4K считается долго: частями видеокарта успевает и рисовать окно.
        for (place, seen) in near.iter().enumerate() {
            let Some(seen) = seen else { continue };
            let mut recorder = self.gpu.recorder()?;
            let span = recorder.begin_span("Шум: движение");
            let distance = place / 2 + 1;
            let hint = (distance > 1 && near[place - 2].is_some())
                .then(|| (place - 2, distance as f32 / (distance - 1) as f32));
            self.follow(&mut recorder, frame, seen, place, hint)?;
            recorder.end_span(span);
            recorder.submit()?;
        }
        let pictures: Vec<&Texture> = near
            .iter()
            .map(|seen| &seen.unwrap_or(frame).picture)
            .collect();
        let calms: Vec<&Texture> = near
            .iter()
            .map(|seen| &seen.unwrap_or(frame).calm)
            .collect();
        self.trust(frame, &pictures, curve, Round::First, present)?;
        self.merge(frame, &pictures)?;
        self.trust(frame, &calms, curve, Round::Second, present)?;
        self.merge(frame, &pictures)?;
        self.settle_rest(frame, curve)
    }

    /// Соседи кадра: ближние первыми, прошлый и следующий по очереди.
    fn near<'a>(&self, ribbon: &'a [Seen], own: usize) -> Vec<Option<&'a Seen>> {
        let distances = 1..=self.look.neighbours as usize;
        distances
            .flat_map(|away| [own.checked_sub(away), Some(own + away)])
            .map(|place| place.and_then(|place| ribbon.get(place)))
            .collect()
    }

    /// Ищет, куда сдвинулся каждый блок. `hint` — место более близкого соседа и во сколько раз этот дальше.
    fn follow(
        &self,
        recorder: &mut Recorder,
        own: &Seen,
        other: &Seen,
        place: usize,
        hint: Option<(usize, f32)>,
    ) -> Result<()> {
        let grid = self.levels[0].grid;
        let start_of = |place: usize| place as u32 * grid[0] * grid[1];
        for number in (0..LEVELS).rev() {
            let level = self.levels[number];
            let is_top = number == LEVELS - 1;
            let coarse = if is_top {
                level
            } else {
                self.levels[number + 1]
            };
            let (hint_start, farther) = hint.map_or((0, 0.0), |(place, farther)| {
                // Подсказка дана в точках кадра, а этот размер мельче в столько раз.
                (start_of(place), farther / (1u32 << (number + 1)) as f32)
            });
            let step = [
                level.size[0],
                level.size[1],
                level.grid[0],
                level.grid[1],
                coarse.grid[0],
                coarse.grid[1],
                grid[0],
                grid[1],
                level.start,
                level.grid_start,
                coarse.grid_start,
                hint_start,
                farther.to_bits(),
                u32::from(is_top),
                u32::from(number == 0),
                0,
            ];
            dispatch(
                recorder,
                &self.pipelines.motion,
                &[],
                &[
                    &own.levels,
                    &other.levels,
                    &self.desk.shifts,
                    &self.desk.found,
                ],
                &step,
                level.grid,
            )?;
        }
        let step = [grid[0], grid[1], self.levels[0].grid_start, start_of(place)];
        dispatch(
            recorder,
            &self.pipelines.settle,
            &[],
            &[&self.desk.found, &self.desk.shifts],
            &step,
            grid,
        )
    }

    fn trust(
        &self,
        frame: &Seen,
        near: &[&Texture],
        curve: &Buffer,
        round: Round,
        present: u32,
    ) -> Result<()> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Шум: доверие");
        let whole = [self.size.width, self.size.height];
        let cells = whole.map(|points| points.div_ceil(CELL));
        let desk = &self.desk;
        let (pipeline, caution) = match round {
            Round::First => (&self.pipelines.compare, FIRST_CAUTION),
            Round::Second => {
                dispatch(
                    &mut recorder,
                    &self.pipelines.soften,
                    &[],
                    &[&desk.merged, &desk.soft],
                    &[],
                    whole,
                )?;
                (&self.pipelines.compare_again, SECOND_CAUTION)
            }
        };
        let textures: Vec<&Texture> = [&frame.picture, &frame.calm]
            .into_iter()
            .chain(near.iter().copied())
            .collect();
        dispatch(
            &mut recorder,
            pipeline,
            &textures,
            &[&desk.shifts, curve, &desk.soft, &desk.apart],
            &[],
            whole,
        )?;
        let numbers = [caution.to_bits(), present];
        dispatch(
            &mut recorder,
            &self.pipelines.weigh,
            &[],
            &[&desk.apart, &desk.trust],
            &numbers,
            cells,
        )?;
        recorder.end_span(span);
        recorder.submit()?;
        Ok(())
    }

    fn merge(&self, frame: &Seen, near: &[&Texture]) -> Result<()> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Шум: сложение");
        let textures: Vec<&Texture> = [&frame.picture]
            .into_iter()
            .chain(near.iter().copied())
            .collect();
        let desk = &self.desk;
        let whole = [self.size.width, self.size.height];
        dispatch(
            &mut recorder,
            &self.pipelines.merge,
            &textures,
            &[&desk.shifts, &desk.trust, &desk.merged],
            &[],
            whole,
        )?;
        recorder.end_span(span);
        recorder.submit()?;
        Ok(())
    }

    /// Убирает то, что осталось после сложения.
    fn settle_rest(&self, frame: &Seen, curve: &Buffer) -> Result<Texture> {
        let desk = &self.desk;
        let whole = [self.size.width, self.size.height];
        let half = whole.map(|points| points.div_ceil(2));
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Шум: похожие точки");
        let prepared = [
            &desk.merged,
            curve,
            &desk.spread,
            &desk.half_points,
            &desk.half_spread,
        ];
        dispatch(
            &mut recorder,
            &self.pipelines.halve,
            &[&frame.calm],
            &prepared,
            &[],
            half,
        )?;
        dispatch(
            &mut recorder,
            &self.pipelines.light,
            &[],
            &[&desk.merged, &desk.spread, &desk.light],
            &[],
            whole,
        )?;
        dispatch(
            &mut recorder,
            &self.pipelines.tint,
            &[],
            &[&desk.half_points, &desk.half_spread, &desk.tint],
            &[],
            half,
        )?;
        dispatch(
            &mut recorder,
            &self.pipelines.finish,
            &[],
            &[&desk.light, &desk.tint, &desk.points],
            &[],
            whole,
        )?;
        let cleaned =
            self.gpu
                .create_texture(Purpose::Picture, self.size.into(), Format::Rgba16Float)?;
        recorder.fill_from(&cleaned, all(&desk.points))?;
        recorder.end_span(span);
        recorder.submit()?;
        Ok(cleaned)
    }

    /// Кривая шума по нескольким парам соседних кадров. `None` — кадров слишком мало или они слишком мелкие.
    pub(super) fn curve(&self, pairs: &[[&Seen; 2]]) -> Result<Option<NoiseCurve>> {
        let mut cells = Vec::new();
        for [own, next] in pairs {
            cells.extend(self.measure(own, next)?);
        }
        Ok(NoiseCurve::of(&cells))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Round {
    First,
    Second,
}

fn levels_of(size: PixelSize) -> [Level; LEVELS] {
    let (mut points, mut cells) = (0, 0);
    let mut side = [size.width, size.height];
    std::array::from_fn(|_| {
        side = side.map(|length| (length / 2).max(1));
        let grid = side.map(|length| length.div_ceil(BLOCK));
        let level = Level {
            size: side,
            grid,
            start: points,
            grid_start: cells,
        };
        points += side[0] * side[1];
        cells += grid[0] * grid[1];
        level
    })
}

fn dispatch(
    recorder: &mut Recorder,
    pipeline: &ComputePipeline,
    textures: &[&Texture],
    buffers: &[&Buffer],
    numbers: &[u32],
    [width, height]: [u32; 2],
) -> Result<()> {
    recorder.dispatch(&Dispatch {
        pipeline,
        textures,
        buffers,
        parameters: bytemuck::cast_slice(numbers),
        groups: [width.div_ceil(GROUP), height.div_ceil(GROUP), 1],
    })?;
    Ok(())
}

const fn all(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

/// Сколько шума при такой яркости.
const NOISE_OF: &str = "
fn noise_of(light: f32) -> vec3f {
    let place = clamp(light * f32(STEPS) - 0.5, 0.0, f32(STEPS) - 1.001);
    let low = u32(place);
    return mix(curve[low].xyz, curve[low + 1u].xyz, place - f32(low));
}
";

fn header(size: PixelSize, grid: [u32; 2], half: [u32; 2], cells: [u32; 2], near: u32) -> String {
    let (gain, shift) = PACKING;
    format!(
        "const GAIN = {gain:?};\nconst SHIFT = {shift:?};\nconst STEPS = {STEPS}u;\nconst NEAR = {near}u;
const SIZE = vec2u({}u, {}u);\nconst GRID = vec2u({}u, {}u);\nconst HALF = vec2u({}u, {}u);
const CELLS = vec2u({}u, {}u);\n{}",
        size.width, size.height, grid[0], grid[1], half[0], half[1], cells[0], cells[1],
        include_str!("shaders/common.wgsl")
    )
}

/// Резкая выборка со сдвигом на часть точки.
const TAKEN: &str = "
fn taken(picture: texture_2d<f32>, at: vec2u, shift: vec2f) -> vec3f {
    let place = clamp(vec2f(at) + shift, vec2f(0.0), vec2f(SIZE - 1u));
    let low = floor(place);
    let across = sharp(place.x - low.x);
    let down = sharp(place.y - low.y);
    let corner = vec2i(low) - 1;
    let last = vec2i(SIZE) - 1;
    var sum = vec3f();
    for (var y = 0; y < 4; y++) {
        var row = vec3f();
        for (var x = 0; x < 4; x++) {
            row += textureLoad(picture, clamp(corner + vec2i(x, y), vec2i(0), last), 0).rgb * across[x];
        }
        sum += row * down[y];
    }
    return sum;
}
";

/// То же для размытого кадра: ему хватает четырёх точек.
const TAKEN_CALM: &str = "
fn taken_calm(picture: texture_2d<f32>, at: vec2u, shift: vec2f) -> vec3f {
    let place = clamp(vec2f(at) + shift, vec2f(0.0), vec2f(SIZE - 1u));
    let low = vec2u(place);
    let high = min(low + 1u, SIZE - 1u);
    let past = place - vec2f(low);
    return mix(
        mix(textureLoad(picture, low, 0).rgb, textureLoad(picture, vec2u(high.x, low.y), 0).rgb, past.x),
        mix(textureLoad(picture, vec2u(low.x, high.y), 0).rgb, textureLoad(picture, high, 0).rgb, past.x), past.y);
}
";

fn measuring() -> String {
    let [shifted, measure] = [
        include_str!("shaders/shifted.wgsl"),
        include_str!("shaders/measure.wgsl"),
    ];
    format!("{shifted}{TAKEN}{measure}")
}

/// Объявляет соседей текстурами с номера `first` и отдаёт код, который повторяется для каждого.
fn neighbours(text: &mut String, first: u32, near: u32, each: impl Fn(u32) -> String) -> String {
    let mut code = String::new();
    for number in 0..near {
        // Запись в строку не бывает неудачной.
        let _ = writeln!(
            text,
            "@group(0) @binding({}) var near{number}: texture_2d<f32>;",
            first + number
        );
        let _ = writeln!(code, "{}", each(number));
    }
    code
}

fn comparing(near: u32, round: Round) -> String {
    let mut text = String::from(
        "@group(0) @binding(0) var picture: texture_2d<f32>;\n@group(0) @binding(1) var calm: texture_2d<f32>;\n",
    );
    let taken = match round {
        Round::First => "to_ycc(unpacked(taken(NEAR_PICTURE, at, shift_at(at, NUMBER))))",
        Round::Second => "taken_calm(NEAR_PICTURE, at, shift_at(at, NUMBER))",
    };
    let code = neighbours(&mut text, 2, near, |number| {
        let taken = taken
            .replace("NEAR_PICTURE", &format!("near{number}"))
            .replace("NUMBER", &format!("{number}u"));
        format!(
            "    {{ let away = own - {taken}; differ[index * NEAR + {number}u] = dot(away * away, noise); }}"
        )
    });
    let first = near + 2;
    let _ = write!(
        text,
        "@group(0) @binding({first}) var<storage, read> shifts: array<vec2f>;
@group(0) @binding({}) var<storage, read> curve: array<vec4f>;
@group(0) @binding({}) var<storage, read> soft: array<vec2u>;
@group(0) @binding({}) var<storage, read_write> apart: array<f32>;
{NOISE_OF}{}{TAKEN}{TAKEN_CALM}",
        first + 1,
        first + 2,
        first + 3,
        include_str!("shaders/shifted.wgsl"),
    );
    // Во втором заходе шума в сложенном кадре уже мало, а у размытых соседей осталась четверть.
    text.push_str(match round {
        Round::First => {
            "
fn seen(at: vec2u) -> vec3f { return to_ycc(unpacked(textureLoad(picture, at, 0).rgb)); }
fn noise_at(at: vec2u) -> vec3f { return noise_of(textureLoad(calm, at, 0).x); }
"
        }
        Round::Second => {
            "
fn seen(at: vec2u) -> vec3f {
    let point = soft[at.y * SIZE.x + at.x];
    return vec3f(unpack2x16float(point.x), unpack2x16float(point.y).x);
}
fn noise_at(at: vec2u) -> vec3f {
    let left = unpack2x16float(soft[at.y * SIZE.x + at.x].y).y;
    return noise_of(textureLoad(calm, at, 0).x) * (0.25 + 0.5 * left);
}
"
        }
    });
    text.push_str(&include_str!("shaders/compare.wgsl").replace("    // Соседи\n", &code));
    text
}

fn merging(near: u32) -> String {
    let mut text = String::from("@group(0) @binding(0) var picture: texture_2d<f32>;\n");
    let code = neighbours(&mut text, 1, near, |number| {
        format!(
            "    {{ let share = trust_at(corner, shares, {number}u); if share > 0.01 {{
        sum += taken(near{number}, at, shift_at(at, {number}u)) * share; whole += share; squares += share * share; }} }}"
        )
    });
    let first = near + 1;
    let _ = write!(
        text,
        "@group(0) @binding({first}) var<storage, read> shifts: array<vec2f>;
@group(0) @binding({}) var<storage, read> trust: array<f32>;
@group(0) @binding({}) var<storage, read_write> merged: array<vec2u>;
{}{TAKEN}",
        first + 1,
        first + 2,
        include_str!("shaders/shifted.wgsl"),
    );
    text.push_str(&include_str!("shaders/merge.wgsl").replace("    // Соседи\n", &code));
    text
}
