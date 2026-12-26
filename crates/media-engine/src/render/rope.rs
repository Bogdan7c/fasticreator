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
    /// Точки хода всех прядей: место в клипе, пройденный путь и есть ли за ней разрыв.
    #[allow(
        dead_code,
        reason = "ход верёвки читают копии и частицы, которые стоят на ней"
    )]
    pub(super) points: Buffer,
    pieces: Buffer,
    /// Сколько кусков отведено всем прядям.
    count: usize,
}

fn numbers<const N: usize>(from: [f64; N]) -> [f32; N] {
    from.map(|number| number as f32)
}

pub(super) fn lay(
    passes: &mut Passes,
    graph: &mut Graph,
    bent: &BentLine,
    line: &ShapeLine,
) -> Result<Laid> {
    let gpu = passes.gpu().clone();
    let skeleton = &bent.posture.skeleton;
    let is_dashed = line.dashes.is_some_and(|dashes| dashes.gap > 0.0);
    let (mut points, mut pieces) = (0, 0);
    let mut strands = Vec::new();
    for (head, [columns, rows]) in skeleton.heads.iter().flatten().zip(&skeleton.sides) {
        let knots = columns * rows;
        let traced = bent
            .coils
            .map_or(knots, |coils| coils.count as usize * COIL_POINTS + SPARE);
        let own_points = traced * FINE + 1;
        let own_pieces = own_points + SPARE + if is_dashed { MOST_DASHES * 2 } else { 0 };
        strands.push(StrandRecord {
            head: *head as u32,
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
    let [across, down] = numbers(line.stretch);
    let [[a, b, c], [d, e, f]] = bent.to_clip;
    let dashes = line.dashes.filter(|_| is_dashed);
    let dashes = dashes.map_or([0.0; 3], |own| [own.dash, own.gap, own.shift]);
    let [dash, gap, shift] = numbers(dashes);
    let tip = |tip: Tip| match tip {
        Tip::None => 0.0,
        Tip::Arrow => 1.0,
        Tip::Triangle => 2.0,
        Tip::Dot => 3.0,
        Tip::Bar => 4.0,
    };
    let record = RopeRecord {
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
    };
    let storage = |bytes: u64| gpu.create_storage(Purpose::Canvas, bytes.max(POINT));
    let laid = Laid {
        points: storage(points as u64 * POINT)?,
        pieces: storage(pieces as u64 * PIECE)?,
        count: pieces,
    };
    if !strands.is_empty() {
        let standing = posture::stand(passes, graph, &[&bent.posture], [0.0; 2])?;
        graph.compute(Compute {
            label: "Rope".to_owned(),
            pipeline: passes.tool(ROPE_LAY, "lay")?,
            inputs: Vec::new(),
            buffers: vec![
                standing.places,
                gpu.create_geometry(&[bytemuck::bytes_of(&record)])?,
                gpu.create_geometry(&[bytemuck::cast_slice(&strands)])?,
                laid.points.clone(),
                laid.pieces.clone(),
            ],
            parameters: Vec::new(),
            groups: [strands.len() as u32, 1, 1],
        });
    }
    Ok(laid)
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
