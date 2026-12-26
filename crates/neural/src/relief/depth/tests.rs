//! Сеть на видеокарте против исходной программы.
use super::super::{
    Surveyor,
    model::{Design, ReliefModel, Tiles},
    tests::{Folder, accuracy, count, device, known, picture, shown},
};
use crate::engine::{Neural, Urgency};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// Крошечная модель и её ответ.
static TINY: &[u8] = include_bytes!("../../../models/depth/model.safetensors");
static ANSWER: &[u8] = include_bytes!("../../../models/depth/answer.safetensors");
const TILES: Tiles = Tiles { across: 4, down: 3 };

/// Точность наклона и места в децибелах и доля точек, о видимости которых программы согласны.
fn compare(answer: &[u8], given: &[f32]) -> [f32; 3] {
    let spots = given.as_chunks::<8>().0;
    let part = |from: usize, size: usize| -> Vec<f32> {
        let numbers = spots.iter().flat_map(|spot| &spot[from..from + size]);
        numbers.copied().collect()
    };
    let (sure, own) = (known(answer, "mask"), part(3, 1));
    let agreed = sure.iter().zip(&own).filter(|(a, b)| a == b).count();
    [
        accuracy(&known(answer, "normal"), &part(0, 3)),
        accuracy(&known(answer, "points"), &part(4, 3)),
        agreed as f32 / own.len() as f32,
    ]
}

#[test]
fn a_tiny_model_answers_like_the_original_program() {
    let gpu = device();
    let model = ReliefModel::build(&gpu, Design::Depth, TINY, TILES).unwrap();
    let accuracies = compare(ANSWER, &count(&gpu, &model, &picture(TILES)));
    println!("наклон, место, видимость: {accuracies:?}");
    let [normal, place, sure] = accuracies;
    assert!(normal > 45.0 && place > 55.0, "{accuracies:?}");
    assert!(sure > 0.99, "{accuracies:?}");
}

/// Какая сеть лежит в папке, видно по файлу, и кадр проходит весь путь через общую очередь.
#[test]
fn the_folder_tells_which_network_it_is() {
    let gpu = device();
    let folder = Folder::new("depth", Design::Depth, TINY);
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let surveyor = Surveyor::new(gpu.clone(), neural, folder.0.clone());
    let size = gpu::Size {
        width: 64,
        height: 36,
    };
    let ticket = surveyor
        .survey(Urgency::Interactive, &shown(&gpu, size))
        .unwrap();
    let relief = ticket.wait(Duration::from_secs(60)).unwrap().unwrap();
    let grid = Tiles::for_picture(Design::Depth, size).picture();
    assert_eq!((relief.width(), relief.height()), (grid.width, grid.height));
    // Точки стоят посередине клеток.
    let first = relief.share(0, 0);
    assert_eq!(
        first,
        [0.5 / f64::from(grid.width), 0.5 / f64::from(grid.height)]
    );
    let is_seen = |spot: &&super::super::Spot| spot.is_solid && spot.place[2] > 0.0;
    assert!(relief.spots().iter().filter(is_seen).count() > 0);
}

/// Настоящая модель: `FASTICREATOR_DEPTH` — `model.safetensors`, `FASTICREATOR_DEPTH_ANSWER` — ответ программы.
#[test]
#[ignore = "нужна скачанная модель: cargo test -p neural --release relief::depth -- --ignored --nocapture"]
fn a_real_model_answers_like_the_original_program() {
    let file = |name: &str| std::fs::read(Path::new(&std::env::var_os(name).unwrap())).unwrap();
    let gpu = device();
    let start = Instant::now();
    let tiles = Tiles {
        across: 35,
        down: 20,
    };
    let model =
        ReliefModel::build(&gpu, Design::Depth, &file("FASTICREATOR_DEPTH"), tiles).unwrap();
    println!(
        "сборка {:?}, порций {}, веса {} МБ",
        start.elapsed(),
        model.network.portions(),
        model.network.bytes() / 1_000_000
    );
    let picture = picture(tiles);
    count(&gpu, &model, &picture);
    let start = Instant::now();
    let given = count(&gpu, &model, &picture);
    println!("кадр {:?}", start.elapsed());
    let accuracies = compare(&file("FASTICREATOR_DEPTH_ANSWER"), &given);
    println!("наклон, место, видимость: {accuracies:?}");
    let [normal, place, sure] = accuracies;
    assert!(
        normal > 30.0 && place > 30.0 && sure > 0.98,
        "{accuracies:?}"
    );
}
