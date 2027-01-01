//! Службы глазами чужой программы за настоящим каналом: заказ, доля, итог, отказ и конец.
use super::*;
use crate::{
    effect_trial::{Outcome, Refusal as Trouble},
    engine::{cache_care::CacheKind, mask_making::fake::MakingProgress},
    model::{
        ids::MediaId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        settings::FrameSize,
    },
    session::services::media::fake::{SUN, film_with_captions},
    session::works::fake::{cut_film, short_voice, spoken_film, titled_film, voice},
    test_support::sample_effect,
};
use client::{
    News, Ordered,
    protocol::{EventBody, Job, JobState, Topic},
};
use model_store::StoreError;

const HOLDER: &str = "edgetam";

fn why(job: &Job) -> &str {
    match &job.state {
        JobState::Failed { refusal } => refusal.reason.as_deref().unwrap(),
        other => panic!("ждали неудачи: {other:?}"),
    }
}

fn fetch(client: &Client) -> Result<Ordered, Error> {
    client.order("models.fetch", json!({ "models": [HOLDER] }))
}

/// Правка выходит от имени заказчика и с номером его просьбы, а доля по дороге только растёт.
#[test]
fn a_program_balances_the_sound() {
    let bench = Bench::with(spoken_film().0);
    let client = bench.connect();
    client.subscribe(&[Topic::Document]).unwrap();
    let ordered = client.order("sound.balance", json!({ "loudness": -16.0 }));
    let mut shares = Vec::new();
    let job = client.wait_for_job(ordered.unwrap().job, |job| {
        if let JobState::Running { progress } = job.state {
            shares.extend(progress);
        }
    });
    let job = job.unwrap();
    let JobState::Done { result } = &job.state else {
        panic!("баланс не вышел: {job:?}");
    };
    let told = result.as_ref().unwrap();
    let loudness = told["loudness"].as_f64().unwrap();
    assert!((loudness + 16.0).abs() < 0.3, "{loudness}");
    assert!(shares.is_sorted(), "{shares:?}");
    let edited = loop {
        match client.next_news(PATIENCE).unwrap().expect("правка вышла") {
            News::Event(event) => {
                if let EventBody::Edited { revision, .. } = event.body {
                    break (event.client, event.operation.clone(), revision);
                }
            }
            other => panic!("ждали события: {other:?}"),
        }
    };
    assert_eq!(edited.0, Some(client.id()));
    assert_eq!(edited.1, job.operation);
    assert_eq!(told["revision"], edited.2.0);
}

/// Без права выходить в сеть модель не скачать, а с ним ответ сразу говорит, чья она и сколько весит.
#[test]
fn a_model_is_fetched_only_with_the_right_and_the_license_is_told_first() {
    let bench = Bench::new();
    let client = bench.connect();
    let refused = fetch(&client).unwrap_err();
    let refusal = refused.refusal().unwrap();
    assert_eq!(refusal.missing_right, Some(Right::Network));
    assert!(bench.models.started().is_empty());

    bench.allow([Right::Network]);
    let ordered = fetch(&client).unwrap();
    let told = &ordered.told["models"][0];
    let license = told["license"].as_str().unwrap();
    assert!(license.starts_with("Apache-2.0"), "{license}");
    assert_eq!(told["terms"], "any_use");
    let bytes = told["bytes"].as_u64().unwrap();
    assert_eq!(ordered.told["bytes"], bytes);
    let models = bench.models.clone();
    let mut is_half_seen = false;
    let job = client.wait_for_job(ordered.job, |job| {
        let JobState::Running {
            progress: Some(share),
        } = job.state
        else {
            return;
        };
        if (share - 0.5).abs() < 0.01 {
            is_half_seen = true;
            models.finish(HOLDER, Ok(()));
        } else {
            // Сразу за прежним словом: о такой доле ядро сперва промолчит, а больше скачивание ничего не скажет.
            models.bring(HOLDER, bytes / 2);
        }
    });
    assert!(is_half_seen);
    assert!(matches!(job.unwrap().state, JobState::Done { .. }));
    let list = client.pages("models.list", json!({}), Place::root(VariantId::MAIN));
    let list = list.map(Result::unwrap).next().unwrap().items;
    let known = list.as_array().unwrap().iter();
    let states: Vec<_> = known.map(|model| (&model["id"], &model["state"])).collect();
    assert!(states.contains(&(&json!(HOLDER), &json!("ready"))));
    assert!(states.iter().any(|(_, state)| **state == json!("absent")));
}

#[test]
fn a_failed_download_tells_the_program_why() {
    let bench = Bench::new();
    bench.allow([Right::Network]);
    let client = bench.connect();
    let ordered = fetch(&client).unwrap();
    let error = StoreError::Network {
        file: "model".into(),
        reason: "timeout".into(),
    };
    bench.models.finish(HOLDER, Err(error));
    let job = client.wait_for_job(ordered.job, |_| ()).unwrap();
    assert_eq!(why(&job), "model.network");
}

/// Право отобрали посреди скачивания — оно кончается, а не доводится до конца тайком.
#[test]
fn a_right_taken_away_stops_the_download() {
    let bench = Bench::new();
    bench.allow([Right::Network]);
    let client = bench.connect();
    let ordered = fetch(&client).unwrap();
    bench.models.wait_for(HOLDER);
    bench.allow([]);
    bench.models.wait_for_quiet();
    let job = client.wait_for_job(ordered.job, |_| ()).unwrap();
    assert!(!matches!(job.state, JobState::Done { .. }), "{job:?}");
}

/// Файл берут только из разрешённой папки и только подходящий.
#[test]
fn a_found_file_must_be_allowed_and_must_fit() {
    let (film, media, _) = spoken_film();
    let bench = Bench::with(film);
    let client = bench.connect();
    let relink = |path: &Path| {
        let input = json!({ "media": format!("media:{}", media.value()), "path": path });
        client.order("media.source.relink", input)
    };
    let path_of = |media: MediaId| {
        let host = &bench.service.host;
        let frozen = host.frozen(host.project_turn(), VariantId::MAIN).unwrap();
        let source = frozen.document.media_source(media).unwrap();
        source.asset_path().unwrap().to_owned()
    };
    let before = path_of(media);
    // Куда ведёт путь, узнаёт сама работа, поэтому и отказ приходит от неё.
    let job = relink(&voice()).unwrap().job;
    let job = client.wait_for_job(job, |_| ()).unwrap();
    assert_eq!(why(&job), "right.outside_folders");
    assert_eq!(path_of(media), before);

    let short = bench.folder.file("short.wav");
    std::fs::copy(short_voice(), &short).unwrap();
    let job = relink(&short).unwrap().job;
    let job = client.wait_for_job(job, |_| ()).unwrap();
    assert_eq!(why(&job), "media.too_short");
    assert_eq!(path_of(media), before);

    let found = bench.folder.file("found.wav");
    std::fs::copy(voice(), &found).unwrap();
    let job = relink(&found).unwrap().job;
    let job = client.wait_for_job(job, |_| ()).unwrap();
    assert!(matches!(job.state, JobState::Done { .. }), "{job:?}");
    let real = std::fs::canonicalize(&found).unwrap();
    assert_eq!(Path::new(&path_of(media)), real);
}

/// Окна нет, а субтитры лежат в файле. Чужой файл под этим именем цел, пока программа не согласилась заменить именно его; вне своей папки она не пишет.
#[test]
fn a_program_saves_captions() {
    let bench = Bench::with(film_with_captions());
    let client = bench.connect();
    let target = bench.folder.file("film.srt");
    let export = |input: serde_json::Value| {
        let job = client.order("captions.export", input).unwrap().job;
        client.wait_for_job(job, |_| ()).unwrap()
    };
    let read = || std::fs::read_to_string(&target).unwrap();
    let job = export(json!({ "path": target }));
    assert!(matches!(job.state, JobState::Done { .. }), "{job:?}");
    let written = read();
    assert!(written.contains("00:00:01,000 --> 00:00:02,000\nраз два"));

    std::fs::write(&target, "чужие").unwrap();
    let job = export(json!({ "path": target }));
    assert_eq!(why(&job), "works.place_taken");
    assert_eq!(read(), "чужие");
    let JobState::Failed { refusal } = job.state else {
        unreachable!()
    };
    let agreed = &refusal.details["lies"];
    let job = export(json!({ "path": target, "agreed": agreed }));
    assert!(matches!(job.state, JobState::Done { .. }), "{job:?}");
    assert_eq!(read(), written);

    let outside = TempDir::new("captions-outside").file("film.srt");
    let job = export(json!({ "path": outside }));
    assert_eq!(why(&job), "right.outside_folders");
}

/// Окна нет, а таблица ввезена и идёт за своим файлом. Файл пропал — причина читается, а таблица цела.
#[test]
fn a_program_imports_a_table_that_follows_its_file() {
    let bench = Bench::new();
    let client = bench.connect();
    let file = bench.folder.file("cities.csv");
    let write = |content: &str| std::fs::write(&file, content).unwrap();
    write("City;People\nKyiv;2 950 000\nLviv;717 000\n");
    let drawing = bench.folder.file("sun.svg");
    std::fs::write(&drawing, SUN).unwrap();
    let lost = bench.folder.file("lost.csv");
    let ended = |action: &str, paths: &[&std::path::PathBuf]| -> Vec<Job> {
        let ordered = client.order_all(action, json!({ "paths": paths })).unwrap();
        let jobs = ordered.jobs.into_iter();
        jobs.map(|job| client.wait_for_job(job, |_| ()).unwrap())
            .collect()
    };
    let jobs = ended("table.import", &[&file, &lost]);
    assert_eq!(why(&jobs[1]), "media.file_missing");
    let JobState::Done { result } = &jobs[0].state else {
        panic!("таблица не ввезена: {:?}", jobs[0]);
    };
    let told = result.as_ref().unwrap();
    assert_eq!(told["rows"], 2);
    let jobs = ended("drawing.import", &[&drawing]);
    assert!(matches!(jobs[0].state, JobState::Done { .. }), "{jobs:?}");

    let read = |query: &str, input: serde_json::Value| -> Vec<serde_json::Value> {
        let pages = client.pages(query, input, Place::root(VariantId::MAIN));
        let pages: Result<Vec<_>, _> = pages.collect();
        let items = pages.unwrap().into_iter();
        items
            .flat_map(|page| page.items.as_array().unwrap().clone())
            .collect()
    };
    let rows = || read("table.rows", json!({ "table": told["table"] })).len();
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(rows(), 2);
    write("City;People\nOdesa;1 010 000\n");
    until("новой таблицы", &|| rows() == 1);
    std::fs::remove_file(&file).unwrap();
    until("беды с файлом", &|| {
        let problems = read("table.problems", json!({}));
        problems.first().is_some_and(|own| {
            own["table"] == told["table"] && own["refusal"]["reason"] == "media.file_missing"
        })
    });
    assert_eq!(rows(), 1);
}

/// Программа ввозит разное одной просьбой: каждый файл стал тем, чем и должен, а о потерянном читают причину.
#[test]
fn a_program_imports_files_of_every_kind() {
    let bench = Bench::new();
    let client = bench.connect();
    let sound = bench.folder.file("voice.wav");
    std::fs::copy(voice(), &sound).unwrap();
    let drawing = bench.folder.file("sun.svg");
    std::fs::write(&drawing, SUN).unwrap();
    let lost = bench.folder.file("lost.svg");
    let input = json!({ "paths": [&lost, &sound, &drawing] });
    let ordered = client.order_all("media.import", input).unwrap();
    let jobs = ordered.jobs.into_iter();
    let ends: Vec<Job> = jobs
        .map(|job| client.wait_for_job(job, |_| ()).unwrap())
        .collect();
    assert_eq!(why(&ends[0]), "media.file_missing");
    for (end, name) in ends[1..].iter().zip(["media", "graphic"]) {
        let JobState::Done { result } = &end.state else {
            panic!("файл не лёг: {end:?}");
        };
        assert!(result.as_ref().unwrap()[name].is_string(), "{result:?}");
    }
    let listed = || {
        let pages = client.pages("media.imports", json!({}), Place::root(VariantId::MAIN));
        let pages: Result<Vec<_>, _> = pages.collect();
        pages.unwrap()[0].items.clone()
    };
    // Запись о легшем файле служба снимает чуть позже, чем кончается его работа.
    let deadline = Instant::now() + PATIENCE;
    let mut failed = listed();
    while failed.as_array().unwrap().len() > 1 {
        assert!(
            Instant::now() < deadline,
            "готовые так и в списке: {failed}"
        );
        std::thread::sleep(Duration::from_millis(1));
        failed = listed();
    }
    assert_eq!(failed[0]["path"], json!(lost));
    assert_eq!(failed[0]["refusal"]["reason"], "media.file_missing");
    assert_eq!(failed.as_array().unwrap().len(), 1);
}

/// Окна нет, а предмет найден: программа назвала рамку на кадре файла, и в проекте лежит его путь. Снимает это одна её отмена.
#[test]
fn a_program_finds_an_object_without_a_window() {
    let (mut film, ..) = spoken_film();
    let length = crate::model::time::Time::try_from_secs_f64(4.0).unwrap();
    let spec = MediaSourceSpec::new("street.mp4", MediaStreams::only(MediaKind::Video), length);
    let spec = spec.with_video_frame_size(FrameSize::new(1920, 1080).unwrap());
    let video = film
        .add_source(spec.with_path("/media/street.mp4"))
        .unwrap();
    let bench = Bench::with(film);
    let client = bench.connect();
    let ordered = client.order(
        "tracking.object.search",
        json!({
            "source": format!("media:{}", video.value()),
            "drawn_at": "1s",
            "outline": { "center": { "x": 0.1, "y": 0.0 }, "size": { "x": 0.2, "y": 0.1 }, "rotation": 0.0 },
            "subject": "face",
        }),
    );
    let job = client.wait_for_job(ordered.unwrap().job, |_| ()).unwrap();
    let JobState::Done { result } = &job.state else {
        panic!("предмета нет: {job:?}");
    };
    let object = result.as_ref().unwrap()["object"].clone();
    let everywhere = Place::root(VariantId::MAIN);
    let list = || {
        let mut pages = client.pages("tracked_object.list", json!({}), everywhere.clone());
        pages.next().unwrap().unwrap().items
    };
    let found = list();
    assert_eq!(
        (&found[0]["object"], &found[0]["name"]),
        (&object, &json!("Face 1"))
    );
    assert_eq!(found[0]["path"]["points"], 120, "по точке на кадр");
    let path = client.pages(
        "tracked_object.path",
        json!({ "object": object }),
        everywhere.clone(),
    );
    let points: usize = path
        .map(|page| page.unwrap().items.as_array().unwrap().len())
        .sum();
    assert_eq!(points, 120);
    let main = client.variants().unwrap().remove(0);
    client.undo(VariantId::MAIN, main.revision).unwrap();
    assert_eq!(list(), json!([]));
}

/// Программа ушла — её скачивание ни к чему.
#[test]
fn a_program_that_leaves_takes_its_work_with_it() {
    let bench = Bench::new();
    bench.allow([Right::Network]);
    let client = bench.connect();
    fetch(&client).unwrap();
    bench.models.wait_for(HOLDER);
    client.close();
    bench.models.wait_for_quiet();
}

/// Службу просят закончить посреди скачивания: проект записан, а ждать сети она не станет.
#[test]
fn the_end_does_not_wait_for_a_download() {
    let bench = Bench::new();
    bench.disk.change(|disk| disk.is_free = true);
    bench.allow([Right::Network]);
    let client = bench.connect();
    fetch(&client).unwrap();
    mark(&client, "1s").unwrap();
    bench.models.wait_for(HOLDER);
    let before = markers_in(&bench.film);
    let Bench {
        service,
        film,
        models,
        folder: _folder,
        ..
    } = bench;
    let began = Instant::now();
    service.serve_until(&asked(1)).unwrap();
    assert!(began.elapsed() < PATIENCE / 4);
    models.wait_for_quiet();
    assert_eq!(markers_in(&film), before + 1);
}

/// Эффект приехал вместе с проектом, и окна рядом нет. Проверяют его и здесь, программа видит, чем это кончилось, а попросить снова может только с правом на свой код.
#[test]
fn a_program_learns_why_an_effect_is_not_drawn() {
    let (mut film, clip) = titled_film();
    film.add_clip_effect(clip, sample_effect()).unwrap();
    let bench = Bench::judging(
        film,
        FakeJudge::answering(Outcome::Refused(Trouble::Interrupted)),
    );
    let client = bench.connect();
    let known = || {
        let root = Place::root(VariantId::MAIN);
        let page = client.pages("effect.trials", json!({}), root).next();
        page.unwrap().unwrap().items[0].clone()
    };
    let until = Instant::now() + PATIENCE;
    while known()["state"] != "refused" {
        assert!(Instant::now() < until, "итога нет: {}", known());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(known()["why"], "interrupted");
    assert_eq!(known()["can_check_again"], true);

    let name = known()["effect"].clone();
    let again = || client.order("effect.check", json!({ "effect": name }));
    let refused = again().unwrap_err();
    let refusal = refused.refusal().unwrap();
    assert_eq!(refusal.missing_right, Some(Right::CompileShaders));
    bench.allow([Right::CompileShaders]);
    bench.judge.state().outcome = FakeJudge::passing().state().outcome.clone();
    let job = client.wait_for_job(again().unwrap().job, |_| ()).unwrap();
    assert!(matches!(job.state, JobState::Done { .. }), "{job:?}");
    assert_eq!(known()["state"], "passed");
}

/// Программа очищает кеш, пока служба вырезает предмет. Полки у уборки и у вырезания одни, поэтому вырезают сначала: иначе «готово» сказали бы о файле, которого уже нет.
#[test]
fn clearing_the_cache_while_a_mask_is_cut_begins_it_anew() {
    let making = FakeMaskMaking::default();
    let (film, clip) = cut_film();
    let bench = Bench::cutting(film, &making);
    bench.allow([Right::Engineering]);
    let films = bench.folder.file("cache").join(CacheKind::Cutouts.folder());
    std::fs::create_dir_all(&films).unwrap();
    std::fs::write(films.join("00000000000000aa"), vec![0; 1_000]).unwrap();
    let until = |what: &str, is_so: &dyn Fn() -> bool| {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    until("вырезания", &|| !making.state().cutting.is_empty());
    let begun = making.state().begun.len();

    let client = bench.connect();
    let clearing = client.order("cache.clear", json!({ "kinds": ["cutouts"] }));
    let job = client.wait_for_job(clearing.unwrap().job, |_| ()).unwrap();
    let JobState::Done { result } = &job.state else {
        panic!("кеш не очищен: {job:?}");
    };
    assert_eq!(result.as_ref().unwrap()["freed"], json!(1_000));
    until("нового начала", &|| {
        making.state().begun.len() > begun
    });
    making.state().progress = Some(MakingProgress::Ready);
    let state = || {
        let asked = json!({ "clip": format!("clip:{}", clip.value()) });
        let page = client.pages("masks.progress", asked, Place::root(VariantId::MAIN));
        page.map(Result::unwrap).next().unwrap().items[0]["state"].clone()
    };
    until("готовой маски", &|| state() == "ready");
}
