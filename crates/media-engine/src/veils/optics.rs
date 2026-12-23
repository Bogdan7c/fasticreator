//! Как снята поверхность: насколько кадр размыт сам по себе и какую часть времени был открыт
//! затвор. По этим двум числам наклейка размывается так же, как всё вокруг неё.
//!
//! Мягкость кадра одинакова во все стороны, а смаз от движения тянется только вдоль него. Поэтому
//! размытие меряют отдельно по краям каждого направления: разница между ними и есть смаз. Куда и
//! как быстро ехала поверхность, уже известно из слежения.
use super::whole_view;
use crate::{error::Result, tracking::numbers};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Recorder, Texture};
use projection::{Projection, Quad};

/// Направлений краёв на половину круга.
const DIRECTIONS: usize = 8;
/// Ступеней размытия и сколько их в пикселе.
const GRADES: usize = 64;
const GRADES_IN_PIXEL: f64 = 8.0;
/// Больше точек кадра не смотрим: краёв хватает и так.
const MOST_POINTS: f64 = 160_000.0;
/// Меньше краёв одного направления ни о чём не говорят.
const LEAST_EDGES: u32 = 30;
/// Самые резкие края — это шум и тонкие линии, самые мягкие — сам рисунок. Кадр описывает середина.
const SHARPER: f64 = 0.5;
/// Сильнее размытый край способ уже не различает, поэтому быстрые кадры выдержку не подскажут.
const LONGEST_SMEAR: f64 = 7.0;
/// Обычная выдержка съёмки: половина времени кадра. Чем меньше в ролике движения, тем ближе к ней
/// ответ.
const USUAL_SHUTTER: f64 = 0.5;
/// На сколько настоящая выдержка (в квадрате) обычно отличается от обычной.
const SHUTTER_SPREAD: f64 = 0.25;
/// Меньше разброса у измерений не бывает, как бы складно они ни сошлись. В пикселях, в квадрате.
const LEAST_NOISE: f64 = 0.02;
/// Столько чисел подряд считаем одним измерением.
const TOGETHER: f64 = 20.0;
/// Столько раз убираем общее у кадров и у направлений по очереди: дальше числа не меняются.
const SETTLINGS: usize = 12;
/// На столько кадров в обе стороны сглаживают мягкость: фокус меняется плавно.
const CALM: usize = 4;

pub(super) const VOTES: usize = DIRECTIONS * GRADES;

/// Счёт краёв на видеокарте.
pub(super) struct EdgeCount {
    pipeline: ComputePipeline,
    pub(super) votes: Buffer,
}

impl EdgeCount {
    pub(super) fn new(gpu: &Gpu) -> Result<Self> {
        let sizes = format!(
            "const DIRECTIONS = {DIRECTIONS}u;\nconst GRADES = {GRADES}u;\n\
             const GRADES_IN_PIXEL = {GRADES_IN_PIXEL:.1};\n"
        );
        Ok(Self {
            pipeline: gpu.create_compute_pipeline(&ComputeSpec {
                label: "veils/optics",
                wgsl: &format!("{sizes}{}", include_str!("shaders/optics.wgsl")),
                entry: "main",
            })?,
            votes: gpu.create_storage(Purpose::Table, VOTES as u64 * 4)?,
        })
    }

    /// Считает края вокруг поверхности. Углы — в долях ширины картинки.
    pub(super) fn record(
        &self,
        recorder: &mut Recorder,
        picture: &Texture,
        surface: &Quad,
    ) -> Result<()> {
        recorder.clear_buffer(&self.votes);
        let size = picture.size();
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let square = Quad([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        let view = whole_view(surface)
            .map(|view| view.map(|[x, y]| [x * width + width / 2.0, y * width + height / 2.0]));
        let to_view = view.and_then(|view| Some((view, Projection::between(&view, &square)?)));
        let Some((view, to_view)) = to_view else {
            return Ok(());
        };
        let edge = |axis: usize, side: f64, choose: fn(f64, f64) -> f64| {
            let places = view.0.iter().map(|corner| corner[axis]);
            let place = places.reduce(choose).unwrap_or(0.0);
            place.clamp(0.0, side)
        };
        let from = [edge(0, width, f64::min), edge(1, height, f64::min)];
        let to = [edge(0, width, f64::max), edge(1, height, f64::max)];
        let sides = [to[0] - from[0], to[1] - from[1]];
        let step = (sides[0] * sides[1] / MOST_POINTS).sqrt().ceil().max(1.0);
        let [columns, rows] = sides.map(|side| (side / step).ceil() as u32);
        if columns == 0 || rows == 0 {
            return Ok(());
        }
        let lines = to_view.rows().into_iter();
        let mut parameters: Vec<u8> = lines
            .flat_map(|[x, y, whole]| numbers([x, y]).chain(numbers([whole, 0.0])))
            .collect();
        for number in [from[0] as u32, from[1] as u32, step as u32, columns] {
            parameters.extend(number.to_le_bytes());
        }
        recorder.dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[picture],
            buffers: &[&self.votes],
            parameters: &parameters,
            groups: [columns.div_ceil(8), rows.div_ceil(8), 1],
        })?;
        Ok(())
    }
}

/// Размытие краёв одного направления.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edge {
    direction: usize,
    /// Поперёк края.
    across: [f64; 2],
    /// Размытие в пикселях, в квадрате: так складываются мягкость и смаз.
    blur: f64,
    /// Сколько таких краёв.
    weight: f64,
}

impl Edge {
    /// Какая доля смаза пришлась бы на этот край, будь затвор открыт весь кадр. Ровный смаз длиной
    /// `L` размывает край как мягкость `L / √12`.
    fn smear(&self, shift: [f64; 2]) -> f64 {
        let along = shift[0] * self.across[0] + shift[1] * self.across[1];
        along * along / 12.0
    }
}

/// Что видно по краям одного кадра.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct FrameEdges(Vec<Edge>);

impl FrameEdges {
    pub(super) fn read(votes: &[u32]) -> Self {
        let directions = votes.as_chunks::<GRADES>().0.iter().enumerate();
        let edges = directions.filter_map(|(number, grades)| {
            let whole: u32 = grades.iter().sum();
            if whole < LEAST_EDGES {
                return None;
            }
            let mut left = f64::from(whole) * SHARPER;
            let mut grade = 0.0;
            for (step, count) in grades.iter().enumerate() {
                let count = f64::from(*count);
                if left <= count {
                    grade = step as f64 + left / count;
                    break;
                }
                left -= count;
            }
            let turn = number as f64 / DIRECTIONS as f64 * std::f64::consts::PI;
            Some(Edge {
                direction: number,
                across: [turn.cos(), turn.sin()],
                blur: (grade / GRADES_IN_PIXEL).powi(2),
                weight: f64::from(whole).sqrt(),
            })
        });
        Self(edges.collect())
    }
}

/// Как снят весь ролик.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Filming {
    /// Какую часть кадра был открыт затвор.
    pub(super) shutter: f64,
    /// Мягкость каждого кадра в пикселях.
    pub(super) softness: Vec<f64>,
}

/// Разделяет размытие на мягкость и смаз. `shifts` — на сколько пикселей поверхность сдвинулась за
/// каждый кадр.
pub(super) fn filming(frames: &[FrameEdges], shifts: &[[f64; 2]]) -> Filming {
    let shutter = shutter_of(frames, shifts);
    let own: Vec<Option<f64>> = frames
        .iter()
        .zip(shifts)
        .map(|(FrameEdges(edges), shift)| {
            let whole: f64 = edges.iter().map(|edge| edge.weight).sum();
            let sum: f64 = edges
                .iter()
                .map(|it| (it.blur - shutter * shutter * it.smear(*shift)).max(0.0) * it.weight)
                .sum();
            (whole > 0.0).then(|| (sum / whole).sqrt())
        })
        .collect();
    Filming {
        shutter,
        softness: calmed(&own),
    }
}

/// Размытие края и смаз, который пришёлся бы на него при открытом весь кадр затворе.
struct Sample {
    frame: usize,
    direction: usize,
    weight: f64,
    blur: f64,
    smear: f64,
}

/// Выдержка по тому, насколько размытие растёт вместе с движением.
///
/// У каждого кадра своя мягкость, а у краёв каждого направления — своя: полосы на обоях и буквы на
/// них нарисованы по-разному. И то и другое вычитаем, и остаётся только то, что меняется вместе с
/// движением.
fn shutter_of(frames: &[FrameEdges], shifts: &[[f64; 2]]) -> f64 {
    let mut samples = Vec::new();
    for (frame, (FrameEdges(edges), shift)) in frames.iter().zip(shifts).enumerate() {
        if shift[0].hypot(shift[1]) > LONGEST_SMEAR {
            continue;
        }
        samples.extend(edges.iter().map(|edge| Sample {
            frame,
            direction: edge.direction,
            weight: edge.weight,
            blur: edge.blur,
            smear: edge.smear(*shift),
        }));
    }
    for _ in 0..SETTLINGS {
        take_common(&mut samples, frames.len(), |it| it.frame);
        take_common(&mut samples, DIRECTIONS, |it| it.direction);
    }
    let sum = |value: fn(&Sample) -> f64| -> f64 { samples.iter().map(value).sum() };
    let whole = sum(|it| it.weight).max(f64::EPSILON);
    let together = sum(|it| it.weight * it.smear * it.blur);
    let spread = sum(|it| it.weight * it.smear * it.smear);
    let found = together / spread.max(f64::EPSILON);
    let missed = samples
        .iter()
        .map(|it| it.weight * (it.blur - found * it.smear).powi(2));
    let noise = (missed.sum::<f64>() / whole).max(LEAST_NOISE);
    // Соседние кадры ошибаются вместе, поэтому настоящих измерений намного меньше, чем чисел.
    let trust = spread / whole * samples.len() as f64 / TOGETHER / noise;
    let doubt = 1.0 / (SHUTTER_SPREAD * SHUTTER_SPREAD);
    let square = (found * trust + USUAL_SHUTTER.powi(2) * doubt) / (trust + doubt);
    square.clamp(0.0, 1.0).sqrt()
}

/// Вычитает среднее у каждой группы измерений.
fn take_common(samples: &mut [Sample], groups: usize, group: fn(&Sample) -> usize) {
    let mut sums = vec![[0.0; 3]; groups];
    for it in samples.iter() {
        let sum = &mut sums[group(it)];
        sum[0] += it.weight;
        sum[1] += it.weight * it.blur;
        sum[2] += it.weight * it.smear;
    }
    for it in samples {
        let [weight, blur, smear] = sums[group(it)];
        it.blur -= blur / weight;
        it.smear -= smear / weight;
    }
}

/// Середина по соседним кадрам. Кадр без единого края берёт мягкость у них же, а если краёв нет
/// нигде, наклейка остаётся резкой.
fn calmed(numbers: &[Option<f64>]) -> Vec<f64> {
    let known: Vec<f64> = numbers.iter().flatten().copied().collect();
    let usual = middle(known).unwrap_or(0.0);
    (0..numbers.len())
        .map(|place| {
            let near = place.saturating_sub(CALM)..(place + CALM + 1).min(numbers.len());
            middle(numbers[near].iter().flatten().copied().collect()).unwrap_or(usual)
        })
        .collect()
}

fn middle(mut numbers: Vec<f64>) -> Option<f64> {
    let half = numbers.len() / 2;
    if numbers.is_empty() {
        return None;
    }
    Some(*numbers.select_nth_unstable_by(half, f64::total_cmp).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Края всех направлений у кадра с такой мягкостью, сдвинутого на `shift` при таком затворе.
    fn frame(softness: f64, shutter: f64, shift: [f64; 2]) -> FrameEdges {
        let edges = (0..DIRECTIONS).map(|number| {
            let turn = number as f64 / DIRECTIONS as f64 * std::f64::consts::PI;
            let mut edge = Edge {
                direction: number,
                across: [turn.cos(), turn.sin()],
                blur: 0.0,
                weight: 10.0 + number as f64,
            };
            edge.blur = softness * softness + shutter * shutter * edge.smear(shift);
            edge
        });
        FrameEdges(edges.collect())
    }

    #[test]
    fn softness_and_smear_are_told_apart() {
        let shifts: Vec<[f64; 2]> = (0..40).map(|n| [f64::from(n % 7), 2.0]).collect();
        let frames: Vec<FrameEdges> = shifts.iter().map(|it| frame(1.2, 0.8, *it)).collect();
        let found = filming(&frames, &shifts);
        assert!((found.shutter - 0.8).abs() < 0.04, "{}", found.shutter);
        assert!(found.softness.iter().all(|it| (it - 1.2).abs() < 0.05));
    }

    #[test]
    fn a_pattern_soft_in_one_direction_is_not_taken_for_a_smear() {
        // Полосы нарисованы мягко, и поперёк них же едет камера.
        let shifts: Vec<[f64; 2]> = (0..60).map(|n| [f64::from(n % 9) * 0.6, 0.0]).collect();
        let frames: Vec<FrameEdges> = shifts
            .iter()
            .map(|shift| {
                let FrameEdges(mut edges) = frame(1.0, 0.5, *shift);
                edges[0].blur += 3.0;
                FrameEdges(edges)
            })
            .collect();
        let found = filming(&frames, &shifts);
        assert!((found.shutter - 0.5).abs() < 0.03, "{}", found.shutter);
    }

    #[test]
    fn a_still_camera_gets_the_usual_shutter_and_an_empty_wall_stays_sharp() {
        let shifts = [[0.1, 0.0]; 10];
        let still: Vec<FrameEdges> = shifts.iter().map(|it| frame(0.7, 1.0, *it)).collect();
        let found = filming(&still, &shifts);
        assert!((found.shutter - USUAL_SHUTTER).abs() < 0.01);
        assert!((found.softness[3] - 0.7).abs() < 0.01);
        let empty = filming(&vec![FrameEdges::default(); 10], &shifts);
        assert_eq!(empty.softness, [0.0; 10]);
    }

    #[test]
    fn one_wrong_frame_does_not_blink() {
        let shifts = [[0.0; 2]; 20];
        let mut frames: Vec<FrameEdges> = shifts.iter().map(|it| frame(1.0, 0.5, *it)).collect();
        frames[10] = frame(4.0, 0.5, [0.0; 2]);
        frames[11] = FrameEdges::default();
        let found = filming(&frames, &shifts);
        assert!(found.softness.iter().all(|it| (it - 1.0).abs() < 0.01));
    }

    #[test]
    fn votes_become_edges_only_when_there_are_enough_of_them() {
        let mut votes = vec![0_u32; VOTES];
        // Второе направление: больше половины краёв резкие, остальные мягче.
        votes[GRADES + 8] = 60;
        votes[GRADES + 24] = 40;
        votes[2 * GRADES + 3] = LEAST_EDGES - 1;
        let FrameEdges(edges) = FrameEdges::read(&votes);
        assert_eq!(edges.len(), 1);
        assert!((1.0..1.3).contains(&edges[0].blur.sqrt()), "{edges:?}");
    }
}
