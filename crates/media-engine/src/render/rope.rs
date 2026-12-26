//! Верёвка и пружина: линия, ход которой знает только видеокарта. Она же режет его на куски и красит.
use super::{
    passes::{self, ListRequest, Passes, ROPE_LAY, Shader, TRANSPARENT},
    posture,
};
use crate::{
    error::Result,
    timeline::{BentLine, PixelSize, ShapeLine},
};
use figures::{Canvas, Cap, Tip};
use gpu::{Buffer, Compute, Graph, Image, Load, Purpose};

/// Отрезков гладкой кривой между соседними узелками. То же число — `FINE` в `rope_lay.wgsl`.
const FINE: usize = 6;
/// Точек на виток. То же число — `COIL_POINTS`.
const COIL_POINTS: usize = 8;
/// Столько штрихов пунктира помещается у одной пряди. Дальше линия кончается: список лежит в видеопамяти, и длина его
/// известна заранее.
const MOST_DASHES: usize = 1024;
/// Кусков на оба конца линии вместе с местами, где начинается и кончается сужение.
const SPARE: usize = 8;

/// Поля те же, что у `Rope` в `rope_lay.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RopeRecord {
    to_x: [f32; 4],
    to_y: [f32; 4],
    line: [f32; 4],
    taper: [f32; 2],
    drawn: [f32; 2],
    dashes: [f32; 4],
    tips: [f32; 4],
}

/// Поля те же, что у `Strand` в `rope_lay.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct StrandRecord {
    head: u32,
    knots: u32,
    first_point: u32,
    points: u32,
    first_piece: u32,
    pieces: u32,
    unused: [u32; 2],
}

/// Байтов на точку хода и на кусок линии.
const POINT: u64 = 16;
const PIECE: u64 = 48;

/// Уложенная линия.
pub(super) struct Laid {
    pieces: Buffer,
    /// Сколько кусков отведено всем прядям.
    count: usize,
}

fn numbers<const N: usize>(from: [f64; N]) -> [f32; N] {
    from.map(|number| number as f32)
}

fn record_of(bent: &BentLine, line: &ShapeLine) -> RopeRecord {
    let [across, down] = numbers(line.stretch);
    let [[a, b, c], [d, e, f]] = bent.to_clip;
    let dashes = line.dashes.filter(|dashes| dashes.gap > 0.0);
    let dashes = dashes.map_or([0.0; 3], |own| [own.dash, own.gap, own.shift]);
    let [dash, gap, shift] = numbers(dashes);
    let tip = |tip: Tip| match tip {
        Tip::None => 0.0,
        Tip::Arrow => 1.0,
        Tip::Triangle => 2.0,
        Tip::Dot => 3.0,
        Tip::Bar => 4.0,
    };
    RopeRecord {
        to_x: [a, b, c, across],
        to_y: [d, e, f, down],
        line: [
            line.width as f32,
            match line.cap {
                Cap::Round => 0.0,
                Cap::Flat => 1.0,
                Cap::Square => 2.0,
            },
            line.tip_size as f32,
            bent.coils.map_or(-1.0, |coils| coils.count as f32),
        ],
        taper: numbers(line.taper),
        drawn: numbers(line.drawn),
        dashes: [
            dash,
            gap,
            shift,
            bent.coils.map_or(0.0, |coils| coils.width),
        ],
        tips: [tip(line.tips[0]), tip(line.tips[1]), 0.0, 0.0],
    }
}

pub(super) fn lay(
    passes: &mut Passes,
    graph: &mut Graph,
    bent: &BentLine,
    line: &ShapeLine,
) -> Result<Laid> {
    let gpu = passes.gpu().clone();
    let is_dashed = line.dashes.is_some_and(|dashes| dashes.gap > 0.0);
    let (mut points, mut pieces) = (0, 0);
    let mut strands = Vec::new();
    for (head, knots) in knots_of(bent) {
        let own_points = points_for(bent, knots);
        let own_pieces = own_points + SPARE + if is_dashed { MOST_DASHES * 2 } else { 0 };
        strands.push(StrandRecord {
            head: head as u32,
            knots: knots as u32,
            first_point: points as u32,
            points: own_points as u32,
            first_piece: pieces as u32,
            pieces: own_pieces as u32,
            unused: [0; 2],
        });
        points += own_points;
        pieces += own_pieces;
    }
    let record = record_of(bent, line);
    let storage = |bytes: u64| gpu.create_storage(Purpose::Canvas, bytes.max(POINT));
    let laid = Laid {
        pieces: storage(pieces as u64 * PIECE)?,
        count: pieces,
    };
    let points = storage(points as u64 * POINT)?;
    // Отрезков хода здесь не просят, но вход шейдера обязан быть занят.
    let onto = [points, laid.pieces.clone(), storage(POINT)?];
    compute((passes, graph), bent, "lay", (&record, &strands), onto)?;
    Ok(laid)
}

/// Начала сеток прядей и сколько в каждой узелков.
fn knots_of(bent: &BentLine) -> impl Iterator<Item = (usize, usize)> {
    let skeleton = &bent.posture.skeleton;
    let heads = skeleton.heads.iter().flatten().zip(&skeleton.sides);
    heads.map(|(head, [columns, rows])| (*head, columns * rows))
}

/// Сколько точек хода отвести пряди из `knots` узелков.
fn points_for(bent: &BentLine, knots: usize) -> usize {
    let traced = bent
        .coils
        .map_or(knots, |coils| coils.count as usize * COIL_POINTS + SPARE);
    traced * FINE + 1
}

fn compute(
    (passes, graph): (&mut Passes, &mut Graph),
    bent: &BentLine,
    entry: &'static str,
    (record, strands): (&RopeRecord, &[StrandRecord]),
    [points, pieces, way]: [Buffer; 3],
) -> Result<()> {
    if strands.is_empty() {
        return Ok(());
    }
    let gpu = passes.gpu().clone();
    let standing = posture::stand(passes, graph, &[&bent.posture], [0.0; 2])?;
    graph.compute(Compute {
        label: "Rope".to_owned(),
        pipeline: passes.tool(ROPE_LAY, entry)?,
        inputs: Vec::new(),
        buffers: vec![
            standing.places,
            gpu.create_geometry(&[bytemuck::bytes_of(record)])?,
            gpu.create_geometry(&[bytemuck::cast_slice(strands)])?,
            points,
            pieces,
            way,
        ],
        parameters: Vec::new(),
        groups: [strands.len() as u32, 1, 1],
    });
    Ok(())
}

/// Сколько отрезков занимает ход средней пряди. Лишние стоят на его конце и длины не прибавляют.
pub(super) fn way_segments(bent: &BentLine) -> usize {
    middle_strand(bent).map_or(1, |(_, knots)| points_for(bent, knots) - 1)
}

/// У пучка прядей ход один — посередине.
fn middle_strand(bent: &BentLine) -> Option<(usize, usize)> {
    let count = knots_of(bent).count();
    knots_of(bent).nth(count / 2)
}

/// Пишет ход линии в числа `told` со строки `first`: отрезки, а за ними длины по четыре. Так же лежит любая чужая
/// фигура, поэтому копии и частицы встают на верёвку, не зная, что она живая.
pub(super) fn lay_way(
    passes: &mut Passes,
    graph: &mut Graph,
    bent: &BentLine,
    (told, first): (&Buffer, usize),
) -> Result<()> {
    let strand = middle_strand(bent).map(|(head, knots)| StrandRecord {
        head: head as u32,
        knots: knots as u32,
        first_point: 0,
        points: points_for(bent, knots) as u32,
        first_piece: first as u32,
        pieces: way_segments(bent) as u32,
        unused: [0; 2],
    });
    let Some(strand) = strand else {
        return Ok(());
    };
    let record = record_of(bent, &ShapeLine::default());
    let gpu = passes.gpu().clone();
    let points = gpu.create_storage(Purpose::Canvas, u64::from(strand.points) * POINT)?;
    // Куски не нужны, но вход шейдера обязан быть занят.
    let nothing = gpu.create_storage(Purpose::Canvas, PIECE)?;
    let onto = [points, nothing, told.clone()];
    compute((passes, graph), bent, "lay_way", (&record, &[strand]), onto)
}

impl Laid {
    /// Рисует доли точек, занятые линией, или пройденную долю пути: что именно, решает `shader`.
    pub(super) fn draw(
        &self,
        (passes, graph): (&mut Passes, &mut Graph),
        shader: Shader,
        line: &ShapeLine,
        (size, canvas): (PixelSize, Canvas),
    ) -> Result<Image> {
        let target = passes::canvas(graph, size);
        let [across, down] = numbers(line.stretch);
        let [x, y] = numbers(canvas.center);
        let header = [
            [size.width as f32, size.height as f32, x, y],
            [canvas.scale as f32, across, down, 0.0],
        ];
        let request = ListRequest {
            label: "Rope",
            shader,
            target,
            load: Load::Clear(TRANSPARENT),
            inputs: Vec::new(),
            parameters: bytemuck::bytes_of(&header).to_vec(),
            count: self.count,
            places: vec![self.pieces.clone()],
        };
        passes.add_list(graph, request)?;
        Ok(target)
    }
}
