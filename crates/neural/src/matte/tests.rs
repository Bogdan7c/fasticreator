//! Сеть на видеокарте против исходной программы.
use super::{Band, FILES, MatteModel, Retoucher, Rough};
use crate::{
    engine::{Neural, Urgency},
    session::{Input, Session},
    weights::Weights,
};
use gpu::{Format, Gpu, Purpose, Size, Slice, Validation};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);
/// Крошечная модель и её ответ.
static TINY: &[u8] = include_bytes!("../../models/matte/model.safetensors");
static ANSWER: &[u8] = include_bytes!("../../models/matte/answer.safetensors");

fn device() -> Gpu {
    let strict = std::env::var_os(Validation::VARIABLE).is_none();
    let validation = if strict {
        Validation::Strict
    } else {
        Validation::from_environment()
    };
    Gpu::headless(validation).unwrap()
}

/// Тот же кусок кадра с подсказкой, что в `reference.py`.
fn picture(side: u32) -> Vec<f32> {
    let mut points = Vec::with_capacity((side * side * 4) as usize);
    let share = |place: u32| (f64::from(place) + 0.5) / f64::from(side);
    for (y, x) in (0..side).flat_map(|row| (0..side).map(move |column| (share(row), share(column))))
    {
        let waves = [
            (9.0 * x + 5.0 * y).sin(),
            (7.0 * y - 3.0 * x).cos(),
            (11.0 * x * y + 1.0).sin(),
        ];
        points.extend(waves.map(|wave| (wave * 0.8) as f32));
        let far = (x - 0.45).hypot(y - 0.55);
        points.push(match far {
            _ if far < 0.2 => 1.0,
            _ if far < 0.4 => 0.5,
            _ => 0.0,
        });
    }
    points
}

/// Считает кусок порция за порцией, как это делает очередь. Ответ — доля предмета в каждой точке.
fn count(gpu: &Gpu, model: &MatteModel, session: &mut Session, picture: &[f32]) -> Vec<f32> {
    let input = [(model.picture(), Input::Numbers(picture))];
    for portion in 0..model.network().portions() {
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        let mut computation = gpu.computation().unwrap();
        session
            .run_portion(&mut computation, portion, inputs)
            .unwrap();
        let _ = computation.submit().unwrap();
    }
    let mut computation = gpu.computation().unwrap();
    let bytes = session.row_bytes(model.answer());
    let answer = computation
        .download(session.rows(model.answer()), bytes)
        .unwrap();
    let submission = computation.submit().unwrap();
    let numbers: &[f32] = bytemuck::cast_slice(answer.read(gpu, submission, WAIT).unwrap());
    numbers.iter().copied().step_by(4).collect()
}

/// Сколько миллисекунд занимает каждая порция, если ждать её отдельно.
fn portions(gpu: &Gpu, model: &MatteModel, session: &mut Session, picture: &[f32]) -> Vec<f64> {
    let input = [(model.picture(), Input::Numbers(picture))];
    let count = 0..model.network().portions();
    let times = count.map(|portion| {
        let start = Instant::now();
        let mut computation = gpu.computation().unwrap();
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        session
            .run_portion(&mut computation, portion, inputs)
            .unwrap();
        // Ответ в четыре байта: только чтобы дождаться порции.
        let mark = computation
            .download(session.rows(model.answer()), 4)
            .unwrap();
        let submission = computation.submit().unwrap();
        mark.read(gpu, submission, WAIT).unwrap();
        start.elapsed().as_secs_f64() * 1000.0
    });
    times.collect()
}

/// Самый большой промах и средний.
fn misses(file: &[u8], given: &[f32]) -> [f32; 2] {
    let weights = Weights::read(file).unwrap();
    let known = weights.floats::<1>("share").unwrap().1;
    assert_eq!(known.len(), given.len());
    let misses = known.iter().zip(given).map(|(a, b)| (a - b).abs());
    let mean = misses.clone().sum::<f32>() / known.len() as f32;
    [misses.fold(0.0, f32::max), mean]
}

#[test]
fn a_tiny_model_draws_the_same_edge_as_the_original_program() {
    let gpu = device();
    let model = MatteModel::build(&gpu, TINY).unwrap();
    assert_eq!(model.side(), 80);
    let mut session = Session::new(&gpu, model.network().clone()).unwrap();
    let given = count(&gpu, &model, &mut session, &picture(model.side()));
    let [most, mean] = misses(ANSWER, &given);
    println!("промах: самый большой {most:.5}, средний {mean:.6}");
    assert!(most < 0.004, "{most}");
}

/// Папка с крошечной моделью. Удаляется вместе с тестом.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let own = format!("fasticut-matte-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(FILES[0]), TINY).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FRAME: Size = Size {
    width: 160,
    height: 96,
};
/// Клеток по стороне грубой формы.
const CELLS: u32 = 64;

fn whole(buffer: &gpu::Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

/// Маска кадра, на котором предмет занимает `is_object`, по точкам.
fn retouched(
    gpu: &Gpu,
    retoucher: &Retoucher,
    band: Band,
    is_object: impl Fn(u32, u32) -> bool,
) -> Vec<f32> {
    let places = 0..FRAME.width * FRAME.height;
    let pixels: Vec<u8> = places
        .flat_map(|place| [place as u8, (place / 160 * 2) as u8, 90, 255])
        .collect();
    let row = FRAME.width as usize * 4;
    let picture = gpu
        .upload_texture(Purpose::Source, FRAME, Format::Rgba8, &pixels, row)
        .unwrap();
    let cells = (0..CELLS * CELLS).map(|place| {
        if is_object(place % CELLS, place / CELLS) {
            3.0_f32
        } else {
            -3.0
        }
    });
    let numbers: Vec<f32> = cells.collect();
    let shape = gpu.create_storage(Purpose::Tensor, numbers.len() as u64 * 4);
    let shape = Arc::new(shape.unwrap());
    let mut computation = gpu.computation().unwrap();
    computation
        .write(whole(&shape), bytemuck::cast_slice(&numbers))
        .unwrap();
    let rough = Rough {
        ready: Some(computation.submit().unwrap()),
        shape,
    };
    let ticket = retoucher
        .retouch(Urgency::Interactive, &picture, rough, band)
        .unwrap();
    let matte = ticket.wait(WAIT).unwrap().unwrap();
    assert_eq!(matte.size, FRAME);
    let mut computation = gpu.computation().unwrap();
    computation.after(matte.ready);
    let bytes = matte.shares.size();
    let answer = computation.download(whole(&matte.shares), bytes).unwrap();
    let submission = computation.submit().unwrap();
    bytemuck::cast_slice(answer.read(gpu, submission, WAIT).unwrap()).to_vec()
}

#[test]
fn a_whole_frame_gets_a_soft_edge_only_where_the_rough_shape_ends() {
    let gpu = device();
    let folder = Folder::new("frame");
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let retoucher = Retoucher::open(gpu.clone(), neural, folder.0.clone(), FRAME, CELLS).unwrap();
    // Предмет — левая половина кадра.
    let band = Band(0.1);
    let shares = retouched(&gpu, &retoucher, band, |column, _| column < CELLS / 2);
    let at = |x: u32, y: u32| shares[(y * FRAME.width + x) as usize];
    let edge = FRAME.width / 2;
    // Полоса — десятая доля высоты в каждую сторону, и клетка запаса.
    let reach = 10 + 3;
    for y in 0..FRAME.height {
        assert!((0..edge - reach).all(|x| at(x, y) == 1.0), "строка {y}");
        assert!(
            (edge + reach..FRAME.width).all(|x| at(x, y) == 0.0),
            "строка {y}"
        );
    }
    let soft = |x: &u32| (0..FRAME.height).any(|y| (0.001..0.999).contains(&at(*x, y)));
    assert!((edge - 6..edge + 6).all(|x| soft(&x)), "у края решает сеть");

    // Следующий кадр не помнит прошлого: предмета нет, и маска пуста, хотя куски уже считались.
    let empty = retouched(&gpu, &retoucher, band, |_, _| false);
    assert!(empty.iter().all(|share| *share == 0.0));
    let full = retouched(&gpu, &retoucher, band, |_, _| true);
    assert!(full.iter().all(|share| *share == 1.0));
}

#[test]
fn a_retoucher_without_a_model_is_an_error() {
    let gpu = device();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let nowhere = PathBuf::from("/нет/такой/папки");
    assert!(Retoucher::open(gpu, neural, nowhere, FRAME, CELLS).is_err());
}

/// Настоящая модель: `FASTICUT_MATTE` — `model.safetensors`, `FASTICUT_MATTE_ANSWER` — ответ программы.
#[test]
#[ignore = "нужна скачанная модель: cargo test -p neural --release matte -- --ignored --nocapture"]
fn a_real_model_draws_the_same_edge_as_the_original_program() {
    let file = |name: &str| std::fs::read(Path::new(&std::env::var_os(name).unwrap())).unwrap();
    let gpu = device();
    let start = Instant::now();
    let model = MatteModel::build(&gpu, &file("FASTICUT_MATTE")).unwrap();
    println!(
        "сборка {:?}, порций {}, веса {} МБ",
        start.elapsed(),
        model.network().portions(),
        model.network().bytes() >> 20
    );
    let mut session = Session::new(&gpu, model.network().clone()).unwrap();
    let picture = picture(model.side());
    count(&gpu, &model, &mut session, &picture);
    let start = Instant::now();
    const TIMES: u32 = 5;
    let mut given = Vec::new();
    for _ in 0..TIMES {
        given = count(&gpu, &model, &mut session, &picture);
    }
    println!("кусок {:?}", start.elapsed() / TIMES);
    println!(
        "по порциям, мс: {:.1?}",
        portions(&gpu, &model, &mut session, &picture)
    );
    let [most, mean] = misses(&file("FASTICUT_MATTE_ANSWER"), &given);
    println!("промах: самый большой {most:.5}, средний {mean:.6}");
    assert!(most < 0.02 && mean < 0.001, "{most} {mean}");
}
