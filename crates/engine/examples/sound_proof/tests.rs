//! Проверки самого инструмента: нарочная беда обязана стать красной строкой. Сроки на занятой машине ничего не значат, поэтому о спокойном
//! прогоне здесь утверждают только то, что от скорости не зависит.
use crate::{
    drift::Beat,
    keys::{ExportBeside, Keys, SceneName, Speakers},
    listener::{Heard, Piece, recorder},
    neighbours::{Done, Neighbour, Order},
    play::{Losses, Observed, QUIET, Stage},
    response,
    rows::{Known, Row, Verdict},
    scenes::{Pressure, Scene, choices, scene},
    toil::Toil,
};
use engine::{
    export::{HelperProcess, fake::FakeRunner},
    test_support::TempDir,
};
use gpu::{Lane, Purpose, Slice};
use media_engine::{
    Gpu,
    audio::{CardReport, GraphReport, Hauled, PlayedRun},
    playback::{
        SOUND_PIECE,
        stand::{StandCard, player_of},
    },
    test_support::own_gpu,
    timeline::{Material, PixelSize, Timeline, VisualContent},
};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use trace::{Moment, Recorder};

const LENGTH: Duration = Duration::from_millis(2_500);

/// Журнал у программы один, поэтому и играет в ней одна проверка за раз.
fn journal() -> (MutexGuard<'static, ()>, &'static Recorder) {
    static TURN: Mutex<()> = Mutex::new(());
    static RECORDER: OnceLock<Recorder> = OnceLock::new();
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let recorder = RECORDER.get_or_init(|| {
        let recorder = recorder().unwrap();
        trace::install(recorder.clone()).unwrap();
        recorder
    });
    (turn, recorder)
}

fn small() -> Keys {
    Keys {
        size: PixelSize {
            width: 320,
            height: 180,
        },
        tracks: 1,
        length: LENGTH,
        ..Keys::default()
    }
}

struct Bench {
    gpu: Gpu,
    stand: StandCard,
    folder: TempDir,
}

impl Bench {
    fn new() -> Self {
        Self {
            gpu: own_gpu(),
            stand: StandCard::default(),
            folder: TempDir::new("sound-proof-tests"),
        }
    }

    fn scene(&self, name: SceneName) -> Scene {
        scene(name, &small(), &self.gpu, &self.folder).unwrap()
    }

    fn stage<'a>(&'a self, recorder: &'a Recorder) -> Stage<'a> {
        Stage {
            gpu: &self.gpu,
            recorder,
            speakers: Speakers::Stand,
            stand: self.stand.clone(),
            output: small().size,
        }
    }

    fn play(&self, scene: Scene) -> Vec<Row> {
        let (_turn, recorder) = journal();
        let pressure = scene.pressure;
        let observed = self.stage(recorder).play(scene, LENGTH).unwrap();
        observed.rows(pressure)
    }
}

#[track_caller]
fn row<'a>(rows: &'a [Row], key: &str) -> &'a Row {
    let found = rows.iter().find(|row| row.key == key);
    found.unwrap_or_else(|| panic!("нет строки {key}: {rows:#?}"))
}

/// Видеокарту держит чужая отправка в той же полосе звука, дольше любого срока. Опоздание видно, и строка красная.
#[test]
fn a_block_made_late_on_purpose_is_seen() {
    let bench = Bench::new();
    let mut scene = bench.scene(SceneName::Heavy);
    scene.neighbours.push(Neighbour::Toil(Toil {
        lane: Lane::Sound,
        work: Duration::from_millis(350),
        every: Some(Duration::from_millis(700)),
    }));
    let rows = bench.play(scene);
    for key in ["late_blocks", "covered"] {
        let row = row(&rows, key);
        assert!(row.value.unwrap() > 0.0, "{row:?}");
        assert_eq!((row.known, row.verdict), (Known::Measured, Verdict::Red));
    }
    let beside = row(&rows, "beside");
    assert!(beside.value.unwrap() >= 1.0, "{beside:?}");
}

/// Часы карты спешат на пять сотых: столько у настоящих не бывает. Видно, на сколько, и строка красная. Ровные часы красными не бывают.
#[test]
fn a_drift_made_on_purpose_is_seen() {
    const HASTE: i64 = 50_000;
    let bench = Bench::new();
    bench.stand.run_fast_by(HASTE);
    let rows = bench.play(bench.scene(SceneName::Silence));
    let hasty = row(&rows, "card_drift");
    assert_eq!(hasty.verdict, Verdict::Red, "{hasty:?}");
    let found = hasty.value.unwrap() / HASTE as f64;
    assert!((0.6..1.4).contains(&found), "{hasty:?}");
}

/// Кто-то перекладывает звук внутри видеокарты: учёт это показывает. Без него копий между проходами нет ни одной.
#[test]
fn a_copy_added_to_the_path_is_seen() {
    let bench = Bench::new();
    let calm = bench.play(bench.scene(SceneName::Heavy));
    let within = row(&calm, "copies_within_card");
    assert_eq!((within.value, within.verdict), (Some(0.0), Verdict::Fine));
    for key in ["haul_stock", "haul_card", "hauls"] {
        assert_eq!(
            row(&calm, key).verdict,
            Verdict::Fine,
            "{:?}",
            row(&calm, key)
        );
    }
    for key in ["copies_system", "copies_driver"] {
        assert_eq!(row(&calm, key).known, Known::Unknown);
    }

    const BYTES: u64 = 2_048;
    let enough = AtomicBool::new(false);
    let spoiled = thread::scope(|scope| {
        scope.spawn(|| {
            let place = || bench.gpu.create_storage(Purpose::Sound, BYTES).unwrap();
            let (from, to) = (place(), place());
            let start = |buffer| Slice { buffer, offset: 0 };
            while !enough.load(Ordering::Relaxed) {
                let mut work = bench.gpu.computation().unwrap();
                work.copy(start(&from), start(&to), BYTES).unwrap();
                work.submit().unwrap();
                thread::sleep(Duration::from_millis(50));
            }
        });
        let rows = bench.play(bench.scene(SceneName::Heavy));
        enough.store(true, Ordering::Relaxed);
        rows
    });
    let within = row(&spoiled, "copies_within_card");
    assert!(within.value.unwrap() > 0.0);
    assert_eq!(within.verdict, Verdict::Red, "{within:?}");
}

/// Секунда спокойной игры, какой её увидел бы замер.
fn calm() -> Observed {
    let pieces = 100;
    let frames = (pieces * SOUND_PIECE) as u64;
    let piece = |number: i64| Piece {
        began: Moment::from_nanoseconds(number * 10_000_000),
        took: Duration::from_micros(400),
        stock: 13_000,
    };
    let beats = |slope: f64| {
        let beats = (0..2_000).map(move |step| f64::from(step) / 2_000.0 * 600.0);
        beats
            .map(move |at| Beat {
                at,
                shows: at * slope,
            })
            .collect()
    };
    Observed {
        seconds: 1.0,
        sample_rate: 48_000,
        opening: Duration::from_millis(90),
        heard: Heard {
            pieces: (0..pieces as i64).map(piece).collect(),
            ..Heard::default()
        },
        settled: Moment::from_nanoseconds(0),
        card: beats(1.0),
        picture: beats(0.0),
        report: CardReport {
            hauled: Hauled {
                into_stock: frames,
                into_card: frames - 9_000,
            },
            run: Some(PlayedRun {
                start: 1,
                first_frame: 0,
                sample_rate: 48_000,
                rate: 1.0,
                frames: frames - 9_000,
            }),
            ..CardReport::default()
        },
        graphs: vec![GraphReport {
            card_blocks: 200,
            ..GraphReport::default()
        }],
        transfers: own_gpu().transfers(),
        losses: Losses::default(),
        errands: Vec::new(),
        neighbours: Vec::new(),
    }
}

/// Спокойный прогон красных строк не даёт, а каждая беда по отдельности красит свою.
#[test]
fn every_trouble_paints_its_own_row() {
    let calm = calm();
    let red = |observed: &Observed| -> Vec<&'static str> {
        let rows = observed.rows(Pressure::Usual);
        rows.iter()
            .filter(|row| row.is_red())
            .map(|row| row.key)
            .collect()
    };
    assert_eq!(red(&calm), Vec::<&str>::new());
    let with = |spoil: &dyn Fn(&mut Observed)| {
        let mut spoiled = calm.clone();
        spoil(&mut spoiled);
        red(&spoiled)
    };
    let cases: [(&str, &dyn Fn(&mut Observed)); 10] = [
        ("starved", &|own| own.report.missing_frames = 1),
        ("xrun", &|own| own.report.xruns = 1),
        ("late_blocks", &|own| own.graphs[0].late_blocks = 1),
        ("covered", &|own| own.graphs[0].reference_blocks = 1),
        ("missed", &|own| own.graphs[0].missed_blocks = 1),
        ("stock", &|own| own.heard.pieces[50].stock = 100),
        ("card_drift", &|own| {
            own.card.iter_mut().for_each(|beat| beat.shows *= 1.001)
        }),
        ("picture_drift", &|own| {
            own.picture
                .iter_mut()
                .for_each(|beat| beat.shows = beat.at * 2e-5)
        }),
        ("journal_lost", &|own| own.heard.lost = 1),
        ("beside", &|own| {
            own.neighbours = vec![Ok(Done {
                who: "никто",
                amount: 0.0,
            })]
        }),
    ];
    for (key, spoil) in cases {
        assert_eq!(with(spoil), [key]);
    }
    let stuck = with(&|own| own.picture[700].shows = 0.3);
    assert_eq!(
        stuck,
        ["picture_worst"],
        "кадр застрял, а середина этого не видит"
    );
    let slow = with(&|own| {
        own.heard
            .pieces
            .iter_mut()
            .for_each(|piece| piece.took *= 100)
    });
    assert_eq!(slow, ["piece"]);
    let doubled = with(&|own| own.report.hauled.into_stock *= 2);
    assert_eq!(doubled, ["haul_stock", "hauls"]);
}

/// Чего не измерили, то не названо нулём: без записей журнала перекладки не посчитать, а короткий прогон о дрейфе молчит.
#[test]
fn what_was_not_measured_is_not_called_fine() {
    let mut poor = calm();
    poor.heard.lost = 5;
    poor.picture = (0..60)
        .map(|step| Beat {
            at: f64::from(step) / 60.0,
            // Кадр держится, и звук уходит вперёд на его длину.
            shows: f64::from(step % 3) * 0.005,
        })
        .collect();
    let rows = poor.rows(Pressure::Usual);
    for key in ["hauls", "picture_drift"] {
        let row = row(&rows, key);
        assert_eq!((row.known, row.value), (Known::Unknown, None), "{row:?}");
        assert!(!row.note.is_empty());
    }
}

/// На настоящую карту уходит не громче −40 дБ, как бы громко ни было в проекте. Проверяется на подставной.
#[test]
fn a_real_card_would_get_only_a_whisper() {
    let bench = Bench::new();
    let mut loud = bench.scene(SceneName::Heavy).film.timeline.clone();
    loud.master.gain = 50.0;
    let (_turn, recorder) = journal();
    let loudest = |speakers| {
        let stage = Stage {
            speakers,
            ..bench.stage(recorder)
        };
        // Та же дорога, какой монтаж уходит на настоящую карту, а играет подставная.
        let timeline = stage.for_card(loud.clone());
        let card = StandCard::default();
        let player = player_of(
            &card,
            bench.gpu.clone(),
            Timeline::clone(&timeline),
            Arc::new(|| {}),
        );
        player.play(1.0);
        crate::play::wait_for_sound(&player, std::time::Instant::now()).unwrap();
        thread::sleep(Duration::from_millis(700));
        card.played()
            .iter()
            .fold(0.0f32, |most, own| most.max(own.abs()))
    };
    assert!(loudest(Speakers::Stand) > 0.5, "без приглушения громко");
    let whisper = loudest(Speakers::System);
    assert!(
        (0.0..=QUIET * 1.001).contains(&whisper) && whisper > 0.0,
        "{whisper}"
    );
}

/// Каждая сцена собирается, играет и приносит строки. Нарочно голодной положено опаздывать, но о соседях и о ней самой сказано всё.
#[test]
fn every_scene_plays_and_is_told() {
    let bench = Bench::new();
    for name in [SceneName::Usual, SceneName::Together, SceneName::Starving] {
        let scene = bench.scene(name);
        let neighbours = scene.neighbours.len();
        let rows = bench.play(scene);
        let told = |key| row(&rows, key);
        assert!(told("opening").value.unwrap() > 0.0);
        assert_eq!(told("piece").known, Known::Measured, "{name:?}");
        assert_eq!(told("hauls").verdict, Verdict::Fine, "{:?}", told("hauls"));
        let beside: Vec<&Row> = rows.iter().filter(|row| row.key == "beside").collect();
        assert_eq!(beside.len(), neighbours, "{name:?}");
        assert!(
            beside.iter().all(|row| row.known == Known::Measured),
            "{beside:?}"
        );
        if name == SceneName::Starving {
            assert_eq!(told("late_blocks").verdict, Verdict::NotJudged);
        }
    }
}

/// О дрейфе судят по долгому прогону. Тяжёлая сцена собирается и на десять минут вперёд: нот в ней тысячи.
#[test]
fn a_scene_of_ten_minutes_is_built() {
    let bench = Bench::new();
    let keys = Keys {
        tracks: 3,
        length: Duration::from_secs(600),
        ..small()
    };
    for name in [SceneName::Usual, SceneName::Heavy] {
        let scene = scene(name, &keys, &bench.gpu, &bench.folder).unwrap();
        assert!(
            scene.film.timeline.duration.as_secs_f64() > 600.0,
            "{name:?}"
        );
    }
}

/// Файлы сцены пропали. Без своего видео и звука сцена легче, и выдать её числа за настоящие нельзя: обе строки красные.
#[test]
fn a_scene_without_its_files_is_not_called_fine() {
    let bench = Bench::new();
    let mut scene = bench.scene(SceneName::Usual);
    let lost = || Material::File("/nowhere/sound-proof.mp4".into());
    let film = &mut scene.film.timeline;
    let pictures = film
        .visual_tracks
        .iter_mut()
        .flat_map(|track| &mut track.clips);
    let mut films = 0;
    for clip in pictures {
        if let VisualContent::Media(segment) = &mut clip.content {
            segment.material = lost();
            films += 1;
        }
    }
    assert!(films > 0, "видео в сцене есть");
    let sounds = film.audio_clips.iter_mut();
    sounds.for_each(|clip| clip.segment.material = lost());
    let rows = bench.play(scene);
    for key in ["picture_losses", "sound_losses"] {
        let row = row(&rows, key);
        assert_eq!(row.verdict, Verdict::Red, "{row:?}");
        assert!(!row.note.is_empty(), "причина названа: {row:?}");
    }
}

/// Правку слышно не раньше, чем карта доиграет запас, и не позже, чем через секунду.
#[test]
fn an_edit_is_heard_after_the_stock_runs_out() {
    let bench = Bench::new();
    let (_turn, recorder) = journal();
    let rows = response::rows(&bench.stage(recorder), choices(&small()));
    for key in ["edit_volume", "edit_knob"] {
        let row = row(&rows, key);
        assert_eq!(row.known, Known::Measured, "{row:?}");
        assert!((150.0..1_000.0).contains(&row.value.unwrap()), "{row:?}");
    }
    assert_eq!(row(&rows, "server_latency").known, Known::Unknown);
}

/// Видео рядом пишет помощник из очереди экспорта, а не сам замер, и до конца замера его останавливают.
#[test]
fn the_film_beside_is_written_by_somebody_else() {
    let bench = Bench::new();
    let keys = Keys {
        export: ExportBeside::Yes,
        ..small()
    };
    let mut scene = scene(SceneName::Together, &keys, &bench.gpu, &bench.folder).unwrap();
    let Some(Neighbour::Export(order)) = scene.neighbours.pop() else {
        panic!("помощника не позвали");
    };
    let runner = FakeRunner::default();
    let order = Order {
        runner: Box::new(runner.clone()),
        ..*order
    };
    let enough = AtomicBool::new(false);
    let done = thread::scope(|scope| {
        let work = scope.spawn(|| Neighbour::Export(Box::new(order)).work(&bench.gpu, &enough));
        thread::sleep(Duration::from_millis(400));
        enough.store(true, Ordering::Relaxed);
        work.join().unwrap()
    });
    assert!(done.is_ok(), "{done:?}");
    let script = runner.script();
    assert_eq!((script.started.len(), script.cancelled), (1, 1));
    assert_eq!(
        script.started[0].request().output,
        bench.folder.path().join("beside.mp4")
    );
    // Без ключа помощника нет вовсе.
    let quiet = bench.scene(SceneName::Together);
    let is_export = |own: &Neighbour| matches!(own, Neighbour::Export(_));
    assert!(!quiet.neighbours.iter().any(is_export));
    // Настоящий исполнитель заводится без окна.
    drop(HelperProcess::new(Arc::new(|| {})));
}
