//! Шум уходит, а предмет остаётся: и когда стоит, и когда едет.
#![allow(clippy::unwrap_used)]
use super::{
    cleaner::{Cleaner, Seen},
    curve::NoiseCurve,
    *,
};
use crate::{
    render::{FrameRenderer, PACKING, RenderPace},
    test_support::gpu,
    timeline::PixelSize,
};
use gpu::{Format, Gpu, Purpose, Texture};
use std::time::Instant;

const SIZE: PixelSize = PixelSize {
    width: 256,
    height: 144,
};

/// Узорная картинка, сдвинутая на `shift` точек. Числа от нуля до единицы.
fn scene(shift: f32) -> Vec<[f32; 3]> {
    let points =
        (0..SIZE.height).flat_map(|y| (0..SIZE.width).map(move |x| (x as f32 - shift, y as f32)));
    points
        .map(|(x, y)| {
            let light = 0.45
                + 0.18 * (x * 0.21).sin() * (y * 0.17).cos()
                + 0.1 * (x * 0.05 + y * 0.09).sin();
            [light + 0.05, light, light - 0.06]
        })
        .collect()
}

/// Шум, который от запуска к запуску один и тот же.
struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Сумма двенадцати случайных чисел — почти колокол со средним ноль и размахом один.
    fn bell(&mut self) -> f32 {
        (0..12).map(|_| self.unit()).sum::<f32>() - 6.0
    }
}

fn noisy(clean: &[[f32; 3]], strength: f32, dice: &mut Dice) -> Vec<[f32; 3]> {
    let each = |point: &[f32; 3]| point.map(|level| level + strength * dice.bell());
    clean.iter().map(each).collect()
}

fn uploaded(gpu: &Gpu, points: &[[f32; 3]]) -> Texture {
    uploaded_as(gpu, SIZE.into(), points)
}

fn uploaded_as(gpu: &Gpu, size: gpu::Size, points: &[[f32; 3]]) -> Texture {
    let (gain, shift) = PACKING;
    let packed = |level: f32| half::f16::from_f64(f64::from(level) * gain + shift);
    let bytes: Vec<u8> = points
        .iter()
        .flat_map(|[r, g, b]| [packed(*r), packed(*g), packed(*b), half::f16::ONE])
        .flat_map(half::f16::to_le_bytes)
        .collect();
    let row = size.width as usize * 8;
    gpu.upload_texture(Purpose::Source, size, Format::Rgba16Float, &bytes, row)
        .unwrap()
}

fn numbers(gpu: &Gpu, picture: &Texture) -> Vec<[f32; 3]> {
    let (gain, shift) = PACKING;
    let bytes = gpu.read_texture(picture).unwrap().bytes;
    let level =
        |half: &[u8]| (half::f16::from_le_bytes([half[0], half[1]]).to_f64() - shift) / gain;
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|point| [0, 2, 4].map(|at| level(&point[at..at + 2]) as f32))
        .collect()
}

/// Насколько картинка похожа на правду, в децибелах.
fn likeness(truth: &[[f32; 3]], given: &[[f32; 3]]) -> f64 {
    let missed = truth.iter().flatten().zip(given.iter().flatten());
    let sum: f64 = missed
        .map(|(a, b)| f64::from(a - b.clamp(0.0, 1.0)).powi(2))
        .sum();
    -10.0 * (sum / (truth.len() * 3) as f64).max(1e-12).log10()
}

fn curve_of(cleaner: &Cleaner, own: &Seen, next: &Seen) -> NoiseCurve {
    NoiseCurve::of(&cleaner.measure(own, next).unwrap()).unwrap()
}

/// Чистит средний кадр одиннадцати, в которых картинка едет на `pace` точек за кадр. Отдаёт, как было и как стало.
fn cleaned(pace: f32, strength: f32) -> (f64, f64) {
    let gpu = gpu();
    let mut dice = Dice(7);
    let cleaner = Cleaner::new(&gpu, SIZE, NoiseLook::default()).unwrap();
    let shots: Vec<_> = (0..11)
        .map(|at| noisy(&scene(pace * at as f32), strength, &mut dice))
        .collect();
    let ribbon: Vec<_> = shots
        .iter()
        .map(|shot| cleaner.see(&uploaded(&gpu, shot)).unwrap())
        .collect();
    let curve = curve_of(&cleaner, &ribbon[5], &ribbon[6]);
    let curve = curve.upload(&gpu).unwrap();
    let picture = cleaner.clean(&ribbon, 5, &curve).unwrap();
    let truth = scene(pace * 5.0);
    (
        likeness(&truth, &shots[5]),
        likeness(&truth, &numbers(&gpu, &picture)),
    )
}

#[test]
fn noise_goes_away_from_things_that_stand_and_things_that_move() {
    for pace in [0.0, 2.5, 9.0] {
        let (before, after) = cleaned(pace, 0.06);
        println!("ход {pace}: было {before:.1} дБ, стало {after:.1} дБ");
        assert!(after > before + 9.0, "ход {pace}: {before:.1} → {after:.1}");
    }
}

/// Повторённый кадр несёт тот же шум: складывать его с самим собой бесполезно, и чистка обязана это понять, а не
/// решить, что шума уже нет.
#[test]
fn repeated_frames_do_not_fool_the_cleaner() {
    let gpu = gpu();
    let mut dice = Dice(3);
    let cleaner = Cleaner::new(&gpu, SIZE, NoiseLook::default()).unwrap();
    let truth = scene(0.0);
    let [shot, other] = [0, 1].map(|_| noisy(&truth, 0.06, &mut dice));
    let [own, next] = [&shot, &other].map(|shot| cleaner.see(&uploaded(&gpu, shot)).unwrap());
    let curve = curve_of(&cleaner, &own, &next).upload(&gpu).unwrap();
    let still: Vec<_> = (0..11).map(|_| own.clone()).collect();
    let picture = cleaner.clean(&still, 5, &curve).unwrap();
    let (before, after) = (
        likeness(&truth, &shot),
        likeness(&truth, &numbers(&gpu, &picture)),
    );
    println!("одиннадцать повторов: было {before:.1} дБ, стало {after:.1} дБ");
    assert!(after > before + 6.0, "{before:.1} → {after:.1}");
}

/// Кривая называет ту силу шума, которую положили.
#[test]
fn the_strength_of_noise_is_measured_by_the_film_itself() {
    let gpu = gpu();
    let mut dice = Dice(11);
    let cleaner = Cleaner::new(&gpu, SIZE, NoiseLook::default()).unwrap();
    for strength in [0.01, 0.05] {
        let [own, next] = [0.0, 1.5].map(|shift| {
            let shot = noisy(&scene(shift), strength, &mut dice);
            cleaner.see(&uploaded(&gpu, &shot)).unwrap()
        });
        let curve = curve_of(&cleaner, &own, &next);
        // Яркость складывается из трёх цветов с долями 0,21, 0,72 и 0,07.
        let truth = strength * (0.2126f32.powi(2) + 0.7152f32.powi(2) + 0.0722f32.powi(2)).sqrt();
        let found = curve.steps()[5][0].sqrt();
        println!("положили {truth:.4}, нашли {found:.4}");
        assert!((found / truth - 1.0).abs() < 0.25, "{found} вместо {truth}");
    }
}

/// Настоящий ролик: `FASTICREATOR_NOISE` — «правда шумный кадр_от сколько». Печатает сходство и сколько заняла работа.
#[test]
#[ignore = "нужно видео"]
fn a_real_film_against_the_truth() {
    let order = std::env::var("FASTICREATOR_NOISE").unwrap();
    let parts: Vec<&str> = order.split(' ').collect();
    let [from, count] = [2, 3].map(|part| parts[part].parse::<usize>().unwrap());
    let gpu = Gpu::headless(gpu::Validation::Off).unwrap();
    gpu.set_profiling(true);
    let look = NoiseLook::default();
    let reach = look.neighbours as usize;
    let read = |file: &str| {
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        let mut frame = renderer
            .footage_frame(file.as_ref(), crate::time::MediaTime::ZERO)
            .unwrap();
        let size = frame.original.unwrap().size();
        let mut pictures = vec![renderer.packed_picture(&frame, size).unwrap()];
        while pictures.len() < from + count + reach {
            let Some(next) = frame.until else { break };
            frame = renderer.footage_frame(file.as_ref(), next).unwrap();
            pictures.push(renderer.packed_picture(&frame, size).unwrap());
        }
        (size, pictures)
    };
    let (size, truth) = read(parts[0]);
    let (_, shots) = read(parts[1]);
    let cleaner = Cleaner::new(&gpu, size, look).unwrap();
    let ribbon: Vec<_> = shots
        .iter()
        .map(|shot| cleaner.see(shot).unwrap())
        .collect();
    let curve = curve_of(&cleaner, &ribbon[from], &ribbon[from + 1]);
    let curve = curve.upload(&gpu).unwrap();
    let _ = gpu.take_timings();
    let start = Instant::now();
    let pictures: Vec<_> = (from..from + count)
        .map(|at| cleaner.clean(&ribbon, at, &curve).unwrap())
        .collect();
    // Чтение последнего кадра ждёт, пока видеокарта закончит все.
    let _ = gpu.read_texture(&pictures[count - 1]).unwrap();
    let spent = start.elapsed();
    let (mut before, mut after) = (0.0, 0.0);
    for (at, picture) in (from..).zip(&pictures) {
        let truth = numbers(&gpu, &truth[at]);
        before += likeness(&truth, &numbers(&gpu, &shots[at]));
        after += likeness(&truth, &numbers(&gpu, picture));
    }
    let mut sums = std::collections::BTreeMap::<String, f64>::new();
    for span in gpu.take_timings().iter().flat_map(|timing| &timing.spans) {
        *sums.entry(span.label.clone()).or_default() += span.milliseconds / count as f64;
    }
    let count = count as f64;
    println!(
        "{}: было {:.2} дБ, стало {:.2} дБ, {:?} на кадр",
        parts[1],
        before / count,
        after / count,
        spent / count as u32
    );
    for (label, spent) in sums {
        println!("  {label}: {spent:.1} мс");
    }
}

/// Кадры из папки через чистку: `FASTICREATOR_CALM` — «откуда куда соседей». Читает и пишет `ppm`.
#[test]
#[ignore = "нужны кадры"]
fn frames_of_a_folder_are_calmed() {
    let order = std::env::var("FASTICREATOR_CALM").unwrap();
    let mut words = order.split(' ');
    let (from, to) = (words.next().unwrap(), words.next().unwrap());
    let neighbours = words.next().unwrap().parse().unwrap();
    std::fs::create_dir_all(to).unwrap();
    let files = std::fs::read_dir(from).unwrap();
    let mut files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
    files.sort();
    let gpu = Gpu::headless(gpu::Validation::Off).unwrap();
    let look = NoiseLook { neighbours };
    let reach = look.neighbours as usize;
    let mut cleaner: Option<Cleaner> = None;
    let mut sides = gpu::Size {
        width: 0,
        height: 0,
    };
    let mut ribbon = Vec::new();
    for file in &files {
        let bytes = std::fs::read(file).unwrap();
        let mut lines = bytes.splitn(4, |byte| *byte == b'\n');
        let header = String::from_utf8(lines.nth(1).unwrap().to_vec()).unwrap();
        let (width, height) = header.split_once(' ').unwrap();
        sides = gpu::Size {
            width: width.parse().unwrap(),
            height: height.parse().unwrap(),
        };
        let points = lines.nth(1).unwrap().as_chunks::<3>().0.iter();
        let points: Vec<_> = points
            .map(|point| point.map(|level| f32::from(level) / 255.0))
            .collect();
        let cleaner = cleaner.get_or_insert_with(|| {
            let size = PixelSize {
                width: sides.width,
                height: sides.height,
            };
            Cleaner::new(&gpu, size, look).unwrap()
        });
        ribbon.push(cleaner.see(&uploaded_as(&gpu, sides, &points)).unwrap());
    }
    let cleaner = cleaner.unwrap();
    let middle = ribbon.len() / 2;
    let curve = curve_of(&cleaner, &ribbon[middle], &ribbon[middle + 1]);
    println!(
        "шум: {:?}",
        curve
            .steps()
            .iter()
            .map(|step| step[0].sqrt())
            .collect::<Vec<_>>()
    );
    let curve = curve.upload(&gpu).unwrap();
    for (at, file) in files.iter().enumerate() {
        let first = at.saturating_sub(reach);
        let near = &ribbon[first..(at + reach + 1).min(ribbon.len())];
        let picture = cleaner.clean(near, at - first, &curve).unwrap();
        let mut bytes = format!("P6\n{} {}\n255\n", sides.width, sides.height).into_bytes();
        let levels = numbers(&gpu, &picture);
        let levels = levels.as_flattened().iter();
        bytes.extend(levels.map(|level| (level.clamp(0.0, 1.0) * 255.0).round() as u8));
        std::fs::write(
            std::path::Path::new(to).join(file.file_name().unwrap()),
            bytes,
        )
        .unwrap();
    }
}
