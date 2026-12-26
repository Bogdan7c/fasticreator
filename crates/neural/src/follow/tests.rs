//! Сеть на видеокарте против исходной программы.
use super::{
    Clue, Cutout, FILES, FollowModel, Follower, GivenShape, Hint, Lookout, Prompt, Side,
    Silhouette, StudiedPicture, Verdict,
};
use super::{hint::Reading, question::Question};
use crate::{
    engine::{Neural, Urgency},
    session::{Input, Session},
    shelf::Model,
    weights::Weights,
};
use gpu::{Download, Format, Gpu, Purpose, Size, Slice, Validation};
use safetensors::{Dtype, SafeTensors, tensor::TensorView};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(60);
static REFERENCE: &[u8] = include_bytes!("../../models/follow/reference.safetensors");
/// Кадр крошечной модели.
const TINY: u32 = 128;
const FRAMES: u32 = 9;
/// Рамка первого кадра, та же, что в `reference.py`.
const BOX: [f32; 4] = [0.25, 0.30, 0.60, 0.70];
/// Точка на круге, оттуда же.
const POINT: [f32; 2] = [0.42, 0.50];
/// Поправка к ней, тоже оттуда.
const EXTRA: [f32; 2] = [0.33, 0.44];

/// Тот же кадр, что в `reference.py`: круг едет по волнистому фону.
fn picture(side: u32, frame: u32) -> Vec<f32> {
    let place = |index: u32| (f64::from(index) + 0.5) / f64::from(side);
    let mut points = Vec::with_capacity((side * side * 4) as usize);
    for (y, x) in (0..side).flat_map(|row| (0..side).map(move |column| (place(row), place(column))))
    {
        let away = (x - 0.42 - 0.03 * f64::from(frame)).hypot(y - 0.5);
        let color = if away < 0.17 {
            [1.5, -1.0 + 0.8 * (40.0 * x).sin(), 0.3]
        } else {
            [
                (9.0 * x + 5.0 * y).sin(),
                (7.0 * y - 3.0 * x).cos(),
                (11.0 * x * y + 1.0).sin(),
            ]
        };
        points.extend(color.map(|number| number as f32));
        points.push(0.0);
    }
    points
}

fn known(file: &[u8], name: &str) -> Vec<f32> {
    let weights = Weights::read(file).unwrap();
    match weights.shape(name).unwrap().len() {
        1 => weights.floats::<1>(name).unwrap().1,
        2 => weights.floats::<2>(name).unwrap().1,
        axes => panic!("{name}: осей {axes}"),
    }
}

/// Насколько ошибка тише ответа, в децибелах.
fn accuracy(expected: &[f32], given: &[f32]) -> f32 {
    assert_eq!(expected.len(), given.len());
    let power = |numbers: &mut dyn Iterator<Item = f32>| numbers.map(|x| x * x).sum::<f32>();
    let missed = power(&mut expected.iter().zip(given).map(|(a, b)| a - b));
    10.0 * (power(&mut expected.iter().copied()) / missed).log10()
}

/// Какая часть обоих очертаний у них общая, от нуля до единицы.
fn overlap(expected: &[f32], given: &[f32]) -> f32 {
    let pairs = || {
        expected
            .iter()
            .zip(given)
            .map(|(a, b)| (*a > 0.0, *b > 0.0))
    };
    let common = pairs().filter(|(a, b)| *a && *b).count();
    let any = pairs().filter(|(a, b)| *a || *b).count();
    common as f32 / any.max(1) as f32
}

struct Watched {
    shape: Vec<f32>,
    pointer: Vec<f32>,
    memory: Vec<f32>,
    verdict: Verdict,
    silhouette: Silhouette,
}

/// Прогоняет кадр порция за порцией, как это делает очередь.
fn watch(gpu: &Gpu, follower: &mut Follower, picture: &[f32], prompt: &Prompt) -> Watched {
    for portion in 0..follower.portions(prompt) {
        let mut computation = gpu.computation().unwrap();
        follower
            .watch(&mut computation, portion, Input::Numbers(picture), prompt)
            .unwrap();
        let _ = computation.submit().unwrap();
    }
    let model = follower.model.clone();
    let mut computation = gpu.computation().unwrap();
    let mut download = |(from, bytes): (Slice<'_>, u64)| computation.download(from, bytes).unwrap();
    let rows = |session: &crate::session::Session, tensor| session.row_bytes(tensor);
    let shape = download((follower.shape(), rows(&follower.decide, model.decide.shape)));
    let pointer = download((
        follower.decide.rows(model.decide.pointer),
        rows(&follower.decide, model.decide.pointer),
    ));
    let memory = download((
        follower.remember.rows(model.remember.memory),
        rows(&follower.remember, model.remember.memory),
    ));
    let verdict = download(follower.verdict());
    let silhouette = download(follower.silhouette());
    let submission = computation.submit().unwrap();
    let numbers = |download: Download| -> Vec<f32> {
        bytemuck::cast_slice(download.read(gpu, submission, WAIT).unwrap()).to_vec()
    };
    Watched {
        shape: numbers(shape),
        pointer: numbers(pointer),
        memory: numbers(memory),
        verdict: Verdict::read(&numbers(verdict)).unwrap(),
        silhouette: Silhouette::read(follower.shape_side(), &numbers(silhouette)).unwrap(),
    }
}

/// Сверяет все кадры с эталоном. Отдаёт худшую точность каждого вида ответов.
fn compare(gpu: &Gpu, follower: &mut Follower, reference: &[u8], side: u32) -> [f32; 3] {
    let mut worst = [f32::MAX; 3];
    for frame in 0..FRAMES {
        let prompt = if frame == 0 {
            Prompt::Box(BOX)
        } else {
            Prompt::Same
        };
        let watched = watch(gpu, follower, &picture(side, frame), &prompt);
        let inside = watched.shape.iter().filter(|share| **share > 0.0).count();
        let area = inside as f64 / watched.shape.len() as f64;
        assert_eq!(watched.silhouette.extent().unwrap().area, area);
        let known = |kind: &str| known(reference, &format!("test.{kind}.{frame}"));
        let accuracies = [
            accuracy(&known("shape"), &watched.shape),
            accuracy(&known("pointer"), &watched.pointer),
            accuracy(&known("memory"), &watched.memory),
        ];
        let presence = known("presence")[0];
        let overlap = overlap(&known("shape"), &watched.shape);
        assert!(
            overlap > 0.98,
            "кадр {frame}: очертания совпали на {overlap}"
        );
        println!(
            "кадр {frame}: очертания {overlap:.4}, предмет {:.1} дБ, приметы {:.1} дБ, память {:.1} дБ, присутствие {:.4} \
             вместо {presence:.4}",
            accuracies[0], accuracies[1], accuracies[2], watched.verdict.presence
        );
        assert_eq!(watched.verdict.is_seen, presence > 0.0);
        for (worst, accuracy) in worst.iter_mut().zip(accuracies) {
            *worst = worst.min(accuracy);
        }
    }
    worst
}

#[test]
fn a_tiny_model_answers_like_the_original_program() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let mut follower = Follower::new(&gpu, model.clone()).unwrap();
    let first = compare(&gpu, &mut follower, REFERENCE, TINY);
    assert!(first.iter().all(|accuracy| *accuracy > 40.0), "{first:?}");
    // Новая рамка начинает с чистого листа: ответы те же до последнего числа.
    assert_eq!(compare(&gpu, &mut follower, REFERENCE, TINY), first);
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Та же модель, но уверенная, что предмета в кадре нет.
fn blind_model() -> Vec<u8> {
    const DOUBT: &str = "mask_decoder.pred_obj_score_head.proj_out.bias";
    let file = SafeTensors::deserialize(REFERENCE).unwrap();
    let doubt = half::f16::from_f32(-5.0).to_le_bytes();
    let tensors = file.tensors().into_iter().map(|(name, view)| {
        if name == DOUBT {
            let view = TensorView::new(Dtype::F16, vec![1], &doubt).unwrap();
            (name, view)
        } else {
            (name, view)
        }
    });
    safetensors::serialize(tensors, None).unwrap()
}

#[test]
fn an_object_out_of_sight_has_no_shape() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let weights = blind_model();
    let model = Arc::new(FollowModel::build(&gpu, &weights).unwrap());
    let mut follower = Follower::new(&gpu, model).unwrap();
    for prompt in [Prompt::Box(BOX), Prompt::Same] {
        let watched = watch(&gpu, &mut follower, &picture(TINY, 0), &prompt);
        assert!(!watched.verdict.is_seen && watched.verdict.presence < 0.0);
        assert!(watched.shape.iter().all(|share| *share < 0.0));
        // Запоминаются не чужие приметы, а то, что предмета не было.
        assert_eq!(watched.pointer, known(&weights, "no_object_pointer"));
    }
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn one_spoiled_number_in_memory_is_noticed_and_a_new_box_heals_it() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let mut follower = Follower::new(&gpu, model).unwrap();
    let look = |follower: &mut Follower, frame, prompt| {
        let watched = watch(&gpu, follower, &picture(TINY, frame), prompt);
        (watched.verdict, watched.silhouette)
    };
    let first = look(&mut follower, 0, &Prompt::Box(BOX));
    assert!(first.1.is_sound());
    let mut computation = gpu.computation().unwrap();
    let place = Slice {
        buffer: &follower.memories,
        offset: 64,
    };
    let not_a_number = bytemuck::bytes_of(&f32::NAN);
    computation.write(place, not_a_number).unwrap();
    let _ = computation.submit().unwrap();
    // Первый кадр сеть помнит всегда, поэтому сама она не поправится.
    for frame in 1..FRAMES {
        let (_, silhouette) = look(&mut follower, frame, &Prompt::Same);
        assert!(!silhouette.is_sound(), "кадр {frame}");
    }
    assert_eq!(look(&mut follower, 0, &Prompt::Box(BOX)), first);
    assert!(look(&mut follower, 1, &Prompt::Same).1.is_sound());
}

#[test]
fn nothing_is_followed_before_it_is_shown() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let mut follower = Follower::new(&gpu, model).unwrap();
    let picture = picture(TINY, 0);
    let mut computation = gpu.computation().unwrap();
    let mut ask = |portion, prompt| {
        follower.watch(&mut computation, portion, Input::Numbers(&picture), prompt)
    };
    assert!(ask(0, &Prompt::Same).is_err());
    assert!(ask(1000, &Prompt::Box(BOX)).is_err());
    assert!(ask(0, &Prompt::Box(BOX)).is_ok());
}

/// Трекер ведёт ровно то прочтение, которое подсветилось под мышью.
#[test]
fn the_tracker_takes_the_reading_a_person_has_seen() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let side = TINY / 4;
    let known_shapes = known(REFERENCE, "test.cutouts");
    let answers = known_shapes.chunks_exact((side * side) as usize);
    let mut areas = Vec::new();
    for (answer, known) in (1..).zip(answers) {
        let mut follower = Follower::new(&gpu, model.clone()).unwrap();
        let hint = Hint::point(POINT).read_as(Reading(answer));
        let watched = watch(&gpu, &mut follower, &picture(TINY, 0), &Prompt::Hint(hint));
        assert!(watched.verdict.is_seen);
        let overlap = overlap(known, &watched.shape);
        assert!(
            overlap > 0.98,
            "ответ {answer}: очертания совпали на {overlap}"
        );
        areas.push(watched.shape.iter().filter(|share| **share > 0.0).count());
        // И узнаёт его дальше.
        let next = watch(&gpu, &mut follower, &picture(TINY, 1), &Prompt::Same);
        assert!(next.silhouette.is_sound());
    }
    assert!(
        areas.iter().any(|area| *area != areas[0]),
        "ответы разные: {areas:?}"
    );
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Вторая точка поправляет прошлый ответ, а не спрашивает заново.
fn corrected(gpu: &Gpu, model: &Arc<FollowModel>, side: u32) -> Vec<f32> {
    let clue = |at, side| Clue { at, side };
    let clues = [clue(POINT, Side::Object), clue(EXTRA, Side::Extra)];
    let hint = Hint::new(None, &clues).unwrap().read_as(Reading(1));
    let mut follower = Follower::new(gpu, model.clone()).unwrap();
    let watched = watch(gpu, &mut follower, &picture(side, 0), &Prompt::Hint(hint));
    assert!(watched.verdict.is_seen);
    watched.shape
}

#[test]
fn a_second_point_corrects_the_answer_like_the_original_program() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let given = corrected(&gpu, &model, TINY);
    let accuracy = accuracy(&known(REFERENCE, "test.corrected"), &given);
    assert!(accuracy > 40.0, "{accuracy} дБ");
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Форму дали целиком: запоминается она, и дальше сеть ведёт её так же, как исходная программа.
#[test]
fn a_given_shape_is_followed_like_in_the_original_program() {
    const GIVEN: [f32; 4] = [0.25, 0.3125, 0.59375, 0.6875];
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let mut follower = Follower::new(&gpu, model).unwrap();
    let side = follower.shape_side();
    let [left, top, right, bottom] = GIVEN;
    let share = |cell: u32| {
        let [x, y] = [cell % side, cell / side].map(|place| place as f32 / side as f32);
        let is_own = (left..right).contains(&x) && (top..bottom).contains(&y);
        f32::from(u8::from(is_own))
    };
    let given = GivenShape::new((0..side * side).map(share).collect());
    for frame in 0..3 {
        let prompt = match frame {
            0 => Prompt::Shape(given.clone()),
            _ => Prompt::Same,
        };
        let watched = watch(&gpu, &mut follower, &picture(TINY, frame), &prompt);
        let known = |kind: &str| known(REFERENCE, &format!("test.given.{kind}.{frame}"));
        let mut accuracies = vec![
            accuracy(&known("pointer"), &watched.pointer),
            // Углы формы при увеличении у нас скруглены, поэтому память сходится не до последнего знака.
            accuracy(&known("memory"), &watched.memory),
        ];
        if frame > 0 {
            accuracies.push(accuracy(&known("shape"), &watched.shape));
        }
        println!("кадр {frame}: {accuracies:?}");
        assert!(
            accuracies.iter().all(|accuracy| *accuracy > 30.0),
            "{accuracies:?}"
        );
    }
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Кадр проходит весь путь: из текстуры через очередь до ответа.
#[test]
fn a_picture_from_video_memory_is_looked_at_through_the_queue() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let folder = std::env::temp_dir().join(format!("fasticreator-lookout-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(FILES[0]), REFERENCE).unwrap();
    let size = Size {
        width: 64,
        height: 36,
    };
    let pixels: Vec<u8> = (0..64 * 36 * 4)
        .map(|byte| (byte * 7 % 251) as u8)
        .collect();
    let picture = gpu
        .upload_texture(Purpose::Source, size, Format::Rgba8, &pixels, 64 * 4)
        .unwrap();
    let lookout = Lookout::open(gpu.clone(), neural, folder.clone()).unwrap();
    let look = |prompt| {
        let ticket = lookout.look(Urgency::Interactive, &picture, prompt);
        ticket.unwrap().wait(WAIT).unwrap()
    };
    assert!(look(Prompt::Same).is_err(), "предмет ещё не показали");
    let first = look(Prompt::Box(BOX)).unwrap();
    assert!(first.verdict.is_seen && first.silhouette.extent().is_some());
    let (side, shape) = (lookout.shape_side(), lookout.shape().unwrap());
    let inside = shape.iter().filter(|share| **share > 127).count() as f64;
    let area = first.silhouette.extent().unwrap().area;
    assert!((inside / f64::from(side * side) - area).abs() < 1e-9);
    assert!(look(Prompt::Same).is_ok());
    // Та же рамка на том же кадре: прежняя память ответ не меняет.
    assert_eq!(look(Prompt::Box(BOX)).unwrap(), first);
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Точки, о которых спрашивают уже разглядев кадр, получают те же ответы, что у программы.
#[test]
fn every_reading_of_a_point_matches_the_original_program() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let model = Arc::new(FollowModel::build(&gpu, REFERENCE).unwrap());
    let part = |network: &Arc<_>| Session::new(&gpu, Arc::clone(network)).unwrap();
    let (mut image, mut decide) = (part(&model.image.network), part(&model.decide.network));
    let picture = picture(TINY, 0);
    let mut computation = gpu.computation().unwrap();
    for portion in 0..model.image.network.portions() {
        let input = [(model.image.picture, Input::Numbers(&picture))];
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        image
            .run_portion(&mut computation, portion, inputs)
            .unwrap();
    }
    for portion in 0..model.decide.network.portions() {
        Question::hinted(Hint::point(POINT), TINY)
            .ask(
                &mut computation,
                portion,
                (&model.decide, &mut decide),
                (&model.image, &image),
                image.rows(model.image.fresh),
            )
            .unwrap();
    }
    let mut download = |tensor| {
        let bytes = decide.row_bytes(tensor);
        computation.download(decide.rows(tensor), bytes).unwrap()
    };
    let shapes = download(model.decide.silhouettes);
    let qualities = download(model.decide.qualities);
    let submission = computation.submit().unwrap();
    let numbers = |download: Download| -> Vec<f32> {
        bytemuck::cast_slice(download.read(&gpu, submission, WAIT).unwrap()).to_vec()
    };
    let (shapes, qualities) = (numbers(shapes), numbers(qualities));
    let known_qualities = known(REFERENCE, "test.qualities");
    assert!(accuracy(&known_qualities, &qualities[1..]) > 40.0);
    let side = TINY / 4;
    let known_shapes = known(REFERENCE, "test.cutouts");
    let given = shapes.chunks_exact(shapes.len() / 4).skip(1);
    for (known, given) in known_shapes.chunks_exact((side * side) as usize).zip(given) {
        let given = Silhouette::read(side, given).unwrap();
        let bits: Vec<f32> = (0..side * side)
            .map(|place| [place % side, place / side])
            .map(|at| at.map(|place| (f64::from(place) + 0.5) / f64::from(side)))
            .map(|at| if given.contains(at) { 1.0 } else { -1.0 })
            .collect();
        assert!(overlap(known, &bits) > 0.98);
    }
}

/// Кадр из текстуры разглядывают один раз и спрашивают о нём много: ответ зависит только от точки.
#[test]
fn a_studied_picture_answers_about_any_point_through_the_queue() {
    let gpu = Gpu::headless(Validation::Strict).unwrap();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let name = format!("fasticreator-pick-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(FILES[0]), REFERENCE).unwrap();
    let size = Size {
        width: 64,
        height: 36,
    };
    let pixels: Vec<u8> = (0..64 * 36 * 4)
        .map(|byte| (byte * 7 % 251) as u8)
        .collect();
    let study = |folder: &PathBuf| {
        let picture = gpu
            .upload_texture(Purpose::Source, size, Format::Rgba8, &pixels, 64 * 4)
            .unwrap();
        let folder = folder.clone();
        StudiedPicture::study(&gpu, &neural, folder, Urgency::Interactive, picture)
            .wait(WAIT)
            .unwrap()
    };
    let studied = study(&folder).unwrap();
    let ask = |at| -> Vec<Cutout> {
        let ticket = studied.ask(Urgency::Interactive, Hint::point(at));
        ticket.wait(WAIT).unwrap().unwrap()
    };
    let first = ask([0.2, 0.3]);
    assert_eq!(first.len(), 3);
    assert_ne!(ask([0.8, 0.7]), first);
    assert_eq!(ask([0.2, 0.3]), first);

    // Рамка и лишняя точка: лишняя точка ответ меняет.
    let framed = |clues: &[Clue]| -> Vec<Cutout> {
        let hint = Hint::new(Some(BOX), clues).unwrap();
        let ticket = studied.ask(Urgency::Interactive, hint);
        ticket.wait(WAIT).unwrap().unwrap()
    };
    let ([whole], [without]) = (
        &framed(&[])[..],
        &framed(&[Clue {
            at: [0.3, 0.4],
            side: Side::Extra,
        }])[..],
    ) else {
        panic!("на ясный вопрос ответ один");
    };
    assert_ne!(whole.silhouette, without.silhouette);
    assert!(study(&folder.join("нет")).is_err());
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Настоящая модель против официальной программы и её скорость. Папка модели — в
/// `FASTICREATOR_FOLLOW_MODEL`, эталон от `reference.py … real` — в `FASTICREATOR_FOLLOW_REFERENCE`.
#[test]
#[ignore = "нужна скачанная модель: cargo test -p neural --release follow -- --ignored --nocapture"]
fn a_real_model_answers_like_the_original_program() {
    let folder = std::env::var_os("FASTICREATOR_FOLLOW_MODEL").expect("папка модели");
    let reference = std::env::var_os("FASTICREATOR_FOLLOW_REFERENCE").expect("файл эталона");
    let reference = std::fs::read(reference).unwrap();
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let clock = Instant::now();
    let model = Arc::new(FollowModel::load(&gpu, &PathBuf::from(folder)).unwrap());
    println!(
        "загрузка {:.2} с, веса {} МБ",
        clock.elapsed().as_secs_f32(),
        model.bytes() >> 20
    );
    let mut follower = Follower::new(&gpu, model).unwrap();
    let side = follower.picture_side();
    let worst = compare(&gpu, &mut follower, &reference, side);
    speed(&gpu, &mut follower);
    // Столько стоят веса половинной точности: сама программа Meta с ними отходит от эталона ещё
    // дальше, до 31, 19 и 30 дБ.
    assert!(
        worst[0] > 35.0 && worst[1] > 25.0 && worst[2] > 35.0,
        "{worst:?}"
    );
}

/// Сколько времени уходит на кадр и на что.
fn speed(gpu: &Gpu, follower: &mut Follower) {
    const ROUNDS: u32 = 5;
    let picture = picture(follower.picture_side(), 0);
    gpu.set_profiling(true);
    gpu.take_timings();
    let (mut whole, mut longest) = (Duration::ZERO, (Duration::ZERO, 0));
    for _ in 0..ROUNDS {
        for portion in 0..follower.portions(&Prompt::Same) {
            let mut computation = gpu.computation().unwrap();
            let input = Input::Numbers(&picture);
            follower
                .watch(&mut computation, portion, input, &Prompt::Same)
                .unwrap();
            let clock = Instant::now();
            let submission = computation.submit().unwrap();
            gpu.wait(submission, WAIT).unwrap();
            whole += clock.elapsed();
            longest = longest.max((clock.elapsed(), portion));
        }
    }
    println!(
        "кадр {:.1} мс, порций {}, дольше всех {}: {:.1} мс",
        whole.as_secs_f32() * 1000.0 / ROUNDS as f32,
        follower.portions(&Prompt::Same),
        longest.1,
        longest.0.as_secs_f32() * 1000.0
    );
    let mut costs = std::collections::BTreeMap::<String, f64>::new();
    for span in gpu.take_timings().iter().flat_map(|timing| &timing.spans) {
        let name = span
            .label
            .replace(|letter: char| letter.is_ascii_digit(), "");
        *costs.entry(name).or_default() += f64::from(span.milliseconds as f32);
    }
    let mut costs: Vec<_> = costs.into_iter().collect();
    costs.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (name, cost) in costs.iter().take(24) {
        println!("    {:.2} мс {name}", cost / f64::from(ROUNDS));
    }
}
