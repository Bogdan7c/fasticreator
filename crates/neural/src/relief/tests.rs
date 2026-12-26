//! Сеть на видеокарте против исходной программы.
use super::{
    Relief, Spot, Surveyor,
    model::{Design, ReliefModel, Tiles},
};
use crate::{
    engine::{Neural, Urgency},
    network::TensorId,
    session::{Input, Session},
    weights::Weights,
};
use gpu::{Format, Gpu, Purpose, Validation};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);
/// Крошечная модель и её кадр.
static TINY: &[u8] = include_bytes!("../../models/relief/model.pt");
static ANSWER: &[u8] = include_bytes!("../../models/relief/answer.safetensors");
const TILES: Tiles = Tiles { across: 4, down: 3 };

pub(super) fn device() -> Gpu {
    Gpu::headless(Validation::Strict).unwrap()
}

/// Тот же кадр, что в `reference.py`, уже приведённый к яркости сети.
pub(super) fn picture(tiles: Tiles) -> Vec<f32> {
    let grid = tiles.picture();
    let mut points = Vec::with_capacity(grid.places() as usize * 4);
    for row in 0..grid.height {
        for column in 0..grid.width {
            let x = (f64::from(column) + 0.5) / f64::from(grid.width);
            let y = (f64::from(row) + 0.5) / f64::from(grid.height);
            let waves = [
                (9.0 * x + 5.0 * y).sin(),
                (7.0 * y - 3.0 * x).cos(),
                (11.0 * x * y + 1.0).sin(),
            ];
            let even = [(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)];
            points.extend(
                waves
                    .iter()
                    .zip(even)
                    .map(|(wave, (mean, spread))| ((wave * 0.4 + 0.5 - mean) / spread) as f32),
            );
            points.push(0.0);
        }
    }
    points
}

pub(super) fn known(file: &[u8], name: &str) -> Vec<f32> {
    let weights = Weights::read(file).unwrap();
    weights.floats::<1>(name).unwrap().1
}

/// Насколько ошибка тише ответа, в децибелах.
pub(super) fn accuracy(expected: &[f32], given: &[f32]) -> f32 {
    assert_eq!(expected.len(), given.len());
    let power = |numbers: &mut dyn Iterator<Item = f32>| numbers.map(|x| x * x).sum::<f32>();
    let missed = power(&mut expected.iter().zip(given).map(|(a, b)| a - b));
    10.0 * (power(&mut expected.iter().copied()) / missed).log10()
}

/// Считает кадр порция за порцией, как это делает очередь.
pub(super) fn count(gpu: &Gpu, model: &ReliefModel, picture: &[f32]) -> Vec<f32> {
    let mut session = Session::new(gpu, model.network.clone()).unwrap();
    let input: [(TensorId, _); 1] = [(model.picture, Input::Numbers(picture))];
    for portion in 0..model.network.portions() {
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        let mut computation = gpu.computation().unwrap();
        session
            .run_portion(&mut computation, portion, inputs)
            .unwrap();
        let _ = computation.submit().unwrap();
    }
    let mut computation = gpu.computation().unwrap();
    let bytes = session.row_bytes(model.answer);
    let answer = computation
        .download(session.rows(model.answer), bytes)
        .unwrap();
    let submission = computation.submit().unwrap();
    bytemuck::cast_slice(answer.read(gpu, submission, WAIT).unwrap()).to_vec()
}

/// Точность наклона, места и видимости.
fn compare(answer: &[u8], given: &[f32]) -> [f32; 3] {
    let spots = given.as_chunks::<8>().0;
    let part = |from: usize, size: usize| -> Vec<f32> {
        let numbers = spots.iter().flat_map(|spot| &spot[from..from + size]);
        numbers.copied().collect()
    };
    [
        accuracy(&known(answer, "normal"), &part(0, 3)),
        accuracy(&known(answer, "points"), &part(4, 3)),
        accuracy(&known(answer, "mask"), &part(3, 1)),
    ]
}

#[test]
fn a_tiny_model_answers_like_the_original_program() {
    let gpu = device();
    let model = ReliefModel::build(&gpu, Design::Relief, TINY, TILES).unwrap();
    let accuracies = compare(ANSWER, &count(&gpu, &model, &picture(TILES)));
    println!("наклон, место, видимость: {accuracies:.1?} дБ");
    assert!(
        accuracies.iter().all(|share| *share > 55.0),
        "{accuracies:?}"
    );
}

/// Папка с крошечной моделью. Удаляется вместе с тестом.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new(name: &str, design: Design, weights: &[u8]) -> Self {
        let folder =
            std::env::temp_dir().join(format!("fasticreator-relief-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(design.file()), weights).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn shown(gpu: &Gpu, size: gpu::Size) -> gpu::Texture {
    let places = 0..size.width * size.height;
    let pixels: Vec<u8> = places
        .flat_map(|place| [place as u8, 90, 200, 255])
        .collect();
    let row = size.width as usize * 4;
    gpu.upload_texture(Purpose::Source, size, Format::Rgba8, &pixels, row)
        .unwrap()
}

#[test]
fn a_picture_from_video_memory_gets_its_relief_through_the_queue() {
    let gpu = device();
    let folder = Folder::new("queue", Design::Relief, TINY);
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let surveyor = Surveyor::new(gpu.clone(), neural, folder.0.clone());
    let size = gpu::Size {
        width: 64,
        height: 36,
    };
    let ticket = surveyor
        .survey(Urgency::Interactive, &shown(&gpu, size))
        .unwrap();
    let relief = ticket.wait(WAIT).unwrap().unwrap();
    let grid = Tiles::for_picture(Design::Relief, size);
    assert_eq!(
        (relief.width(), relief.height()),
        (grid.across * 8, grid.down * 8)
    );
    // Эту сеть считают через точку: остаётся та, что левее и выше середины клетки.
    let first = relief.share(0, 0);
    let quarter = [relief.width(), relief.height()].map(|side| 0.25 / f64::from(side));
    assert_eq!(first, quarter);
    let is_unit = |spot: &Spot| {
        let length = spot.normal.iter().map(|side| side * side).sum::<f32>();
        (length - 1.0).abs() < 1e-3
    };
    assert!(
        relief
            .spots()
            .iter()
            .filter(|spot| spot.is_solid)
            .all(is_unit)
    );
}

#[test]
fn a_model_that_is_not_there_is_an_error() {
    let gpu = device();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let surveyor = Surveyor::new(gpu.clone(), neural, "/нет/такой/папки".into());
    let size = gpu::Size {
        width: 32,
        height: 32,
    };
    let ticket = surveyor
        .survey(Urgency::Interactive, &shown(&gpu, size))
        .unwrap();
    assert!(ticket.wait(WAIT).unwrap().is_err());
}

#[test]
fn a_relief_knows_where_its_points_are() {
    let relief = Relief::new(4, 2, vec![Spot::default(); 8]).unwrap();
    assert_eq!(relief.share(0, 0), [0.125, 0.25]);
    assert_eq!(relief.share(3, 1), [0.875, 0.75]);
    assert_eq!(Relief::new(4, 2, vec![Spot::default(); 7]), None);
}

/// Настоящая модель: `FASTICREATOR_RELIEF` — `model.pt`, `FASTICREATOR_RELIEF_ANSWER` — ответ программы.
#[test]
#[ignore = "нужна скачанная модель: cargo test -p neural --release relief -- --ignored --nocapture"]
fn a_real_model_answers_like_the_original_program() {
    let file = |name: &str| std::fs::read(Path::new(&std::env::var_os(name).unwrap())).unwrap();
    let gpu = device();
    let start = Instant::now();
    let tiles = Tiles {
        across: 80,
        down: 45,
    };
    let model =
        ReliefModel::build(&gpu, Design::Relief, &file("FASTICREATOR_RELIEF"), tiles).unwrap();
    println!(
        "сборка {:?}, порций {}",
        start.elapsed(),
        model.network.portions()
    );
    let picture = picture(tiles);
    count(&gpu, &model, &picture);
    let start = Instant::now();
    let given = count(&gpu, &model, &picture);
    println!("кадр {:?}", start.elapsed());
    let accuracies = compare(&file("FASTICREATOR_RELIEF_ANSWER"), &given);
    println!("наклон, место, видимость: {accuracies:.1?} дБ");
    assert!(
        accuracies.iter().all(|share| *share > 30.0),
        "{accuracies:?}"
    );
}
