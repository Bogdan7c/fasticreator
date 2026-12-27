//! Почему кадр опоздал: монтаж играет с одной заранее замедленной стадией, а чёрный ящик по одним записям обязан
//! назвать именно её. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use gpu::{ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, TimingFeed};
use media_engine::{
    effect_cost::EffectCost,
    playback::{Player, Programme, stand::take_a_frame_and_hold},
    render::{FrameRenderer, RenderPace},
    test_support::*,
    time::MediaTime,
    timeline::*,
};
use recorder::{Entry, FlightRecorder, Story};
use std::{
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    process::Command,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use trace::{FrameId, Id, Level, OperationId, PlanTrace, RevisionId};

/// Место монтажа, где стадия замедлена: проигрыватель к нему уже разогнался.
const FAULT_AT: f64 = 1.0;
/// Дальше стадия давно закончилась, и о ней успели рассказать.
const UNTIL: f64 = 2.8;

/// Кадр, который опоздал сильнее всех, и на сколько. Кадры разгона не в счёт: на медленной видеокарте первые из них
/// опаздывают сами по себе.
fn latest_frame(story: &Story) -> Option<(Id, Duration)> {
    let running = seconds(FAULT_AT / 2.0).ticks();
    let is_running = |frame: FrameId| {
        let mut orders = named(story, "playback.frame.ordered");
        let order = orders.find(|entry| entry.is_about(frame));
        whole(order.expect("кадр заказывали"), "at") >= running
    };
    named(story, "playback.frame.late")
        .map(|entry| (frame_of(entry), whole(entry, "late_by")))
        .filter(|(frame, _)| is_running(*frame))
        .max_by_key(|(_, late_by)| *late_by)
        .map(|(frame, late_by)| (frame.into(), Duration::from_nanos(late_by as u64)))
}

/// Самая длинная пропажа кадров, пока поток картинки стоял. Программная видеокарта, отдавая отметки времени, ждёт
/// всю очередь, и заминка в ней иногда держит сам поток: опаздывать тогда нечему, кадров просто нет.
fn longest_loss(story: &Story) -> Option<(Id, Duration)> {
    named(story, "playback.frame.skipped")
        .filter(|entry| whole(entry, "why") == 4)
        .map(|entry| (entry.id, whole(entry, "frames")))
        .max_by_key(|(_, frames)| *frames)
        .map(|(loss, frames)| (loss.into(), Duration::from_secs(frames as u64) / 30))
}

/// Рассказ о сцене и тот, кому заминка навредила. Слабая машина дорисовывает опоздавший кадр уже после [`UNTIL`],
/// поэтому ждут самого вреда, а не срока.
#[track_caller]
fn story_of_harm(scene: Scene, player: Player) -> (Story, Id) {
    let harmed = |story: &Story| {
        let mut harms = [latest_frame(story), longest_loss(story)]
            .into_iter()
            .flatten();
        harms.find(|(_, by)| *by * 2 > SLOW).map(|(who, _)| who)
    };
    let deadline = Instant::now() + PATIENCE;
    while harmed(&scene.so_far()).is_none() && Instant::now() < deadline {
        player.poll();
        thread::sleep(Duration::from_millis(20));
    }
    let story = scene.story(player);
    let who = harmed(&story).expect("заминка обязана навредить");
    (story, who)
}

/// Проверки идут подряд: журнал у них общий, а видеокарту чужая сцена заняла бы.
#[test]
fn the_records_name_the_stage_that_was_slow() {
    let flight = black_box(Level::Telemetry);
    let gpu = gpu();
    a_slow_file(&flight, &gpu);
    a_slow_opening(&flight, &gpu);
    a_slow_shader(&flight, &gpu);
    a_busy_queue(&flight, &gpu);
    a_slow_processor(&flight, &gpu);
    a_frozen_window(&flight, &gpu);
    a_slow_sound(&flight, &gpu);
    stuck_threads(&flight, &gpu);
    the_command_is_reachable_from_the_frame(&flight, &gpu);
}

/// Труба на месте файла: читатель получает ровно то, что в неё уже положили.
fn pipe(name: &str) -> PathBuf {
    let pipe = std::env::temp_dir().join(format!("fasticreator-{name}-{}.nut", std::process::id()));
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    pipe
}

/// Кладёт видео в трубу по частям. Перед каждой, кроме первой, зовёт `pause`. Проигрыватель закрывает файл, не дочитав:
/// остаток ему не нужен.
fn pour(pipe: PathBuf, parts: [&[u8]; 2], pause: impl FnOnce()) {
    let mut pipe = OpenOptions::new().write(true).open(pipe).unwrap();
    pipe.write_all(parts[0]).unwrap();
    pause();
    let _ = pipe.write_all(parts[1]);
}

/// Файл, который посреди чтения замолкает: так ведёт себя уснувший диск или сеть.
fn stalling_file() -> (PathBuf, thread::JoinHandle<()>) {
    let file = pipe("story");
    let path = file.clone();
    let writer = thread::spawn(move || {
        let bytes = std::fs::read(raw_pictures()).unwrap();
        // Кадры одинаковой длины: место в файле — это место в монтаже.
        let stall = (bytes.len() as f64 * FAULT_AT / RAW_SECONDS) as usize;
        let (before, after) = bytes.split_at(stall);
        pour(path, [before, after], || thread::sleep(SLOW));
    });
    (file, writer)
}

fn a_slow_file(flight: &FlightRecorder, gpu: &Gpu) {
    let (file, writer) = stalling_file();
    let montage = montage(vec![footage(7, file.clone(), 0.0, RAW_SECONDS)]);
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage, UNTIL);
    let (story, harmed) = story_of_harm(scene, player);
    writer.join().unwrap();
    std::fs::remove_file(file).unwrap();
    let guilty = story.explain(harmed);
    let read = assert_guilty(&guilty, "decoding.read");
    assert_eq!(whole(read, "clip"), 7);
    // Кадр без подробностей: какой он и что процессор читал его сам, видно и на уровне событий.
    let fallback = named(&story, "decoding.on_processor").next().unwrap();
    assert_eq!(whole(fallback, "clip"), 7);
}

/// Файл следующего клипа открывают впрок, но до самой склейки он не отвечает. Кадр ждёт его, и виновато открытие, а не
/// ожидание и не чтение.
fn a_slow_opening(flight: &FlightRecorder, gpu: &Gpu) {
    let file = pipe("opening");
    let path = file.clone();
    let (reached, is_reached) = mpsc::channel();
    let writer = thread::spawn(move || {
        let bytes = std::fs::read(raw_pictures()).unwrap();
        pour(path, [&[], &bytes], || {
            is_reached.recv().unwrap();
            thread::sleep(SLOW);
        });
    });
    let mut late = footage(7, file.clone(), 0.0, RAW_SECONDS);
    late.range = range(FAULT_AT, RAW_SECONDS);
    let scene = Scene::begin(flight);
    let montage = montage(vec![plain(1, 0.0, FAULT_AT), late]);
    let player = play_with(gpu, montage, UNTIL, |_, at| {
        if at >= FAULT_AT {
            // Второй раз слушать уже некому.
            let _ = reached.send(());
        }
    });
    let (story, harmed) = story_of_harm(scene, player);
    writer.join().unwrap();
    std::fs::remove_file(file).unwrap();
    let guilty = story.explain(harmed);
    let opened = assert_guilty(&guilty, "decoding.open_ahead");
    assert_eq!(whole(opened, "clip"), 7);
    let mut waits = guilty.delays.iter();
    let waited = waits.find(|delay| delay.entry.name() == "decoding.wait_open");
    let waited = waited.expect("кадр стоял и ждал файла");
    assert_eq!(whole(waited.entry, "clip"), 7);
    assert!(waited.length_ns * 2 > SLOW.as_nanos() as u64);
}

/// Эффект из одного долгого прохода. Больше этого числа оборотов на точку рендер не даёт никому, поэтому тяжелее он
/// становится от длины оборота.
fn toil(steps: usize) -> VideoEffect {
    let step = "sum = fract(sin(sum + f32(turn) + at.uv.x) * 43758.5);\n".repeat(steps);
    let shader = format!(
        "fn pixel(color: Grade, at: Place) -> Grade {{
        var sum = color.r;
        for (var turn = 0; turn < 4000; turn += 1) {{
            {step}
        }}
        return vec4f(color.rgb + vec3f(sum * 0.0001), color.a);
    }}"
    );
    let files = effect_catalog::EffectFiles::new(
        "format_version = 1\nid = \"toil\"\nname = \"Toil\"\nabout = \"Test\"\n\
         category = \"Test\"\n[[pass]]\nshader = \"toil.wgsl\"\n",
        [("toil.wgsl", shader.as_str())],
    );
    let effect = Arc::new(effect_catalog::Effect::from_files(files).unwrap());
    VideoEffect::Catalog {
        settings: effect_catalog::Settings::new(effect),
        cost: EffectCost::BUILT_IN,
        head_start: MediaTime::ZERO,
        past: None,
    }
}

/// Быстрейший из нескольких замеров. Один замер врёт: соседние тесты занимают ядра, работа кажется вдвое тяжелее, а
/// в самой сцене проходит быстро и никого не задерживает.
fn at_best(measure: impl Fn() -> Duration) -> Duration {
    (0..3).map(|_| measure()).min().unwrap()
}

/// Эффект, на который этой видеокарте нужно не меньше [`SLOW`].
fn heavy_effect(gpu: &Gpu) -> VideoEffect {
    let mut steps = 1;
    loop {
        let effect = toil(steps);
        let took = at_best(|| time_of(gpu, &effect));
        if took >= SLOW {
            return effect;
        }
        let wanted = SLOW.as_secs_f64() / took.as_secs_f64().max(1e-4) * steps as f64 * 1.2;
        steps = (wanted.ceil() as usize).clamp(steps + 1, steps * 32);
        assert!(
            steps < 20_000,
            "видеокарта слишком быстрая для этой проверки"
        );
    }
}

/// Сколько видеокарта рисует один кадр с таким эффектом.
fn time_of(gpu: &Gpu, effect: &VideoEffect) -> Duration {
    let mut worn = plain(1, 0.0, 2.0);
    worn.effects = vec![effect.clone()].into();
    let montage = Arc::new(montage(vec![worn]));
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
    for _ in 0..2 {
        // Первый кадр собирает шейдеры, меряют второй.
        feed.take();
        let frame = renderer.render(&montage, seconds(0.5), CANVAS).unwrap();
        gpu.wait(frame.submission.unwrap(), Duration::from_secs(60))
            .unwrap();
    }
    gpu.tidy();
    let timings = feed.take().timings;
    let spans = timings.iter().flat_map(|timing| &timing.spans);
    Duration::from_secs_f64(spans.map(|span| span.milliseconds / 1e3).sum())
}

fn a_slow_shader(flight: &FlightRecorder, gpu: &Gpu) {
    // Ровно один кадр.
    let after = FAULT_AT + 1.0 / 30.0;
    let mut heavy = plain(2, FAULT_AT, after);
    heavy.effects = vec![heavy_effect(gpu)].into();
    let clips = vec![plain(1, 0.0, FAULT_AT), heavy, plain(3, after, 6.0)];
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage(clips), UNTIL);
    let (story, harmed) = story_of_harm(scene, player);
    let guilty = story.explain(harmed);
    let pass = assert_guilty(&guilty, "card.pass");
    // Имя прохода в записи не лежит: по номеру его говорит расшифровка.
    let number = whole(pass, "pass");
    let names = gpu::journal::pass_names();
    let name = names.iter().find(|name| name.pass == number).unwrap();
    assert!(!name.content.is_empty());
    assert!(guilty.delays[0].error_ns < 1_000_000, "часы сверены");
}

/// Посторонняя работа в полосе кадра.
struct Stranger {
    gpu: Gpu,
    pipeline: ComputePipeline,
    numbers: gpu::Buffer,
}

impl Stranger {
    fn new(gpu: &Gpu) -> Self {
        let wgsl = "
@group(0) @binding(0) var<storage, read_write> numbers: array<u32>;
var<immediate> rounds: u32;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    var number = numbers[id.x] + id.x;
    for (var round = 0u; round < rounds; round++) { number = number * 1664525u + 1013904223u; }
    numbers[id.x] = number;
}";
        let spec = ComputeSpec {
            label: "посторонний",
            wgsl,
            entry: "main",
        };
        Self {
            gpu: gpu.clone(),
            pipeline: gpu.create_compute_pipeline(&spec).unwrap(),
            numbers: gpu.create_storage(Purpose::Simulation, 1 << 20).unwrap(),
        }
    }

    /// `label` — `None`: о такой работе видеокарта не расскажет ничего, кроме того, что она была.
    fn work(&self, rounds: u32, label: Option<&str>) -> gpu::Submission {
        let mut work = self.gpu.recorder().unwrap();
        let span = label.map(|label| work.begin_span(label));
        work.dispatch(&Dispatch {
            pipeline: &self.pipeline,
            textures: &[],
            buffers: &[&self.numbers],
            parameters: &rounds.to_le_bytes(),
            groups: [(1 << 18) / 64, 1, 1],
        })
        .unwrap();
        span.into_iter().for_each(|span| work.end_span(span));
        work.submit().unwrap()
    }

    /// Сколько оборотов эта видеокарта крутит [`SLOW`].
    fn rounds(&self) -> u32 {
        let mut rounds = 1_000u32;
        loop {
            let took = at_best(|| {
                let began = Instant::now();
                let sent = self.work(rounds, None);
                self.gpu.wait(sent, Duration::from_secs(60)).unwrap();
                began.elapsed()
            });
            if took >= SLOW {
                return rounds;
            }
            let wanted = SLOW.as_secs_f64() / took.as_secs_f64() * f64::from(rounds) * 1.3;
            rounds = (wanted as u32).clamp(rounds + 1, rounds.saturating_mul(100));
        }
    }
}

/// Кадр прост, но видеокарту перед ним занял кто-то ещё. Если тот о себе рассказывает, виноват он сам, а если нет —
/// ожидание в очереди.
fn a_busy_queue(flight: &FlightRecorder, gpu: &Gpu) {
    let stranger = Stranger::new(gpu);
    let rounds = stranger.rounds();
    for (label, stage) in [(None, "card.queued"), (Some("посторонний"), "card.pass")] {
        let montage = montage(vec![plain(1, 0.0, 6.0)]);
        let mut sent = None;
        let scene = Scene::begin(flight);
        let player = play_with(gpu, montage, UNTIL, |_, at| {
            if at >= FAULT_AT && sent.is_none() {
                sent = Some(stranger.work(rounds, label));
            }
        });
        let (story, harmed) = story_of_harm(scene, player);
        let sent = gpu.numbered(sent.unwrap());
        let guilty = story.explain(harmed);
        let guilty = assert_guilty(&guilty, stage);
        match label {
            None => assert!(guilty.causes().any(|cause| cause == sent.into())),
            Some(_) => assert!(guilty.is_about(sent)),
        }
    }
}

fn a_slow_processor(flight: &FlightRecorder, gpu: &Gpu) {
    let mut sleepy = plain(1, 0.0, 6.0);
    sleepy.style = Arc::new(Sleepy::seen(FAULT_AT));
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage(vec![sleepy]), UNTIL);
    let (story, harmed) = story_of_harm(scene, player);
    assert_guilty(&story.explain(harmed), "playback.frame.prepare");
    // Следующему кадру пришлось перескочить через пропавшие, и виноватым назван тот, кто их задержал.
    let skipped = named(&story, "playback.frame.skipped")
        .find(|entry| entry.causes().any(|cause| cause == harmed));
    assert!(whole(skipped.unwrap(), "frames") > 5);
}

/// Рисовать успевают, а окно посреди игры перестаёт приходить за кадрами. Пропажу нельзя свалить ни на видеокарту, ни на
/// кадр, который рисовали последним.
fn a_frozen_window(flight: &FlightRecorder, gpu: &Gpu) {
    let mut frozen = None;
    let scene = Scene::begin(flight);
    let montage = montage(vec![plain(1, 0.0, 6.0)]);
    let player = play_with(gpu, montage, UNTIL, |_, at| {
        if at >= FAULT_AT && frozen.is_none() {
            let began = Instant::now();
            thread::sleep(SLOW);
            frozen = Some(began.elapsed());
        }
    });
    let story = scene.story(player);
    let absence = named(&story, "playback.window_away").max_by_key(|entry| {
        let explanation = story.explain(entry.id);
        explanation.delays.first().map(|delay| delay.length_ns)
    });
    let absence = absence
        .expect("окно не приходило")
        .subjects()
        .next()
        .unwrap();
    let skipped = named(&story, "playback.frame.skipped");
    let skipped: Vec<&Entry> = skipped
        .filter(|entry| entry.causes().eq([absence]))
        .collect();
    let lost = |why: i64| -> i64 {
        let mine = skipped.iter().filter(|entry| whole(entry, "why") == why);
        mine.map(|entry| whole(entry, "frames")).sum()
    };
    // Впрок лежали три кадра: два из них пропали уже готовыми, третий окно забрало, а остальных не рисовали вовсе.
    assert_eq!(lost(2), 2);
    let passed = (frozen.unwrap().as_secs_f64() * 30.0).round() as i64;
    assert!(
        (lost(3) - (passed - 3)).abs() <= 2,
        "{} из {passed}",
        lost(3)
    );
    for entry in skipped {
        assert_guilty(&story.explain(entry.id), "playback.window_away");
    }
    // Кадр, который окно всё-таки забрало, опоздал по той же причине, и о рассинхроне сказано с тем же числом.
    let handed = named(&story, "playback.frame.handed").filter(|one| one.value("behind").is_some());
    let last = handed.max_by_key(|entry| whole(entry, "behind")).unwrap();
    let frame = frame_of(last);
    assert_guilty(&story.explain(frame), "playback.window_away");
    let drift = named(&story, "synchronization.drift").find(|entry| entry.is_about(frame));
    assert_eq!(whole(drift.unwrap(), "by"), whole(last, "behind"));
    // Человек увидел заминку: картинка простояла, пока окна не было.
    let stumble = named(&story, "playback.stumbled").max_by_key(|entry| whole(entry, "by"));
    let stumble = stumble.expect("заминку заметили");
    assert_eq!(whole(stumble, "why"), 2);
    let by = Duration::from_nanos(whole(stumble, "by").unsigned_abs());
    assert!(by > SLOW / 2, "{by:?}");
    assert_guilty(&story.explain(stumble.id), "playback.window_away");
}

fn a_slow_sound(flight: &FlightRecorder, gpu: &Gpu) {
    let tone = media(
        "story-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=6 -ac 2 -c:a pcm_s16le",
    );
    let mut sleepy = audio_clip(9, tone.clone(), 0.0, 6.0, 0.0);
    sleepy.style = Arc::new(Sleepy::heard(FAULT_AT));
    let mut inner = montage(Vec::new());
    inner.audio_clips = vec![sleepy];
    // Медленный клип лежит внутри составного: виноват он, а не обёртка.
    let mut compound = audio_clip(5, tone, 0.0, 6.0, 0.0);
    compound.segment = MediaSegment::new(Material::Montage(Arc::new(inner)), MediaTime::ZERO);
    let mut montage = montage(vec![plain(1, 0.0, 6.0)]);
    montage.audio_clips = vec![compound];
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage, UNTIL);
    let story = scene.story(player);
    let starved = named(&story, "sound.starved").max_by_key(|entry| whole(entry, "frames"));
    let starved = starved.expect("карта обязана остаться без звука");
    let explanation = story.explain(starved.id);
    let guilty = assert_guilty(&explanation, "sound.clip");
    assert_eq!(whole(guilty, "clip"), 9);
    // Тишина длилась почти всю заминку: запаса карты хватило на её начало.
    assert!(whole(starved, "frames") > 48_000 / 5);
    assert!(named(&story, "sound.late").next().is_some());
}

/// Рисуют и сводят мгновенно, но потоки не пускают к работе. Кадры пропали не из-за нарисованного последним, а карта
/// молчит не из-за куска, который сделали первым после этого.
fn stuck_threads(flight: &FlightRecorder, gpu: &Gpu) {
    let tone = media(
        "story-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=6 -ac 2 -c:a pcm_s16le",
    );
    let mut montage = montage(vec![plain(1, 0.0, 6.0)]);
    montage.audio_clips = vec![audio_clip(9, tone, 0.0, 6.0, 0.0)];
    let mut has_held = false;
    let scene = Scene::begin(flight);
    let player = play_with(gpu, montage, UNTIL, |player, at| {
        if at >= FAULT_AT && !has_held {
            has_held = true;
            take_a_frame_and_hold(player, SLOW);
        }
    });
    let story = scene.story(player);
    let starved = named(&story, "sound.starved").max_by_key(|entry| whole(entry, "frames"));
    let starved = starved.expect("карта обязана остаться без звука");
    assert!(whole(starved, "frames") > 48_000 / 5);
    assert_guilty(&story.explain(starved.id), "sound.thread_away");
    // Часы отступают вместе со звуком ровно на столько, сколько он молчал.
    let jumped = named(&story, "synchronization.clock_jumped").next();
    let back = Duration::from_nanos(whole(jumped.unwrap(), "by") as u64);
    let silence = Duration::from_secs_f64(whole(starved, "frames") as f64 / 48_000.0);
    assert!(
        back.abs_diff(silence) < Duration::from_millis(100),
        "{back:?} и {silence:?}"
    );
    let lost = named(&story, "playback.frame.skipped").filter(|entry| whole(entry, "why") == 4);
    let lost = lost.max_by_key(|entry| whole(entry, "frames"));
    let lost = lost.expect("поток картинки стоял");
    // Если звук вернулся раньше картинки, часы к этому времени уже отступили, и кадров пропало меньше. Ещё три лежали
    // впрок, а граница между кадрами могла попасть внутрь заминки.
    let missed = (SLOW.saturating_sub(back).as_secs_f64() * 30.0) as i64;
    let lost_frames = whole(lost, "frames");
    assert!(lost_frames >= missed - 4, "{lost_frames} из {missed}");
    let explanation = story.explain(lost.id);
    let away = assert_guilty(&explanation, "playback.thread_away");
    assert_eq!(
        away.causes().count(),
        1,
        "названа работа, после которой поток пропал"
    );
}

/// Программа положила рядом с монтажом номер команды и версию документа, и от кадра до них доходят по причинам. Пока
/// она этого не сделала, план есть, а причина честно неизвестна.
fn the_command_is_reachable_from_the_frame(flight: &FlightRecorder, gpu: &Gpu) {
    let command = OperationId::new(41);
    let version = RevisionId::new(17);
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage(vec![plain(1, 0.0, 6.0)]), 0.2);
    let edited = Programme::from(Arc::new(montage(vec![plain(2, 0.0, 6.0)])));
    let plan = PlanTrace::fresh().caused_by(command).caused_by(version);
    player.set_content(edited.planned(plan), CANVAS);
    let wanted = Id::from(plan.plan);
    let deadline = Instant::now() + Duration::from_secs(20);
    let frame = loop {
        let frame = player.poll().frame.map(|frame| frame.trace);
        if let Some(frame) = frame.filter(|frame| frame.plan == Some(plan.plan)) {
            break frame;
        }
        assert!(Instant::now() < deadline, "кадр новой версии не пришёл");
        thread::sleep(Duration::from_millis(2));
    };
    let story = scene.story(player);
    let origins = story.graph().origins(frame.frame.unwrap());
    let sent = frame.submission.unwrap();
    for origin in [wanted, command.into(), version.into(), sent.into()] {
        assert!(origins.contains(&origin), "{origin} не среди {origins:?}");
    }
    let first = named(&story, "playback.frame.ordered").next().unwrap();
    let origins = story.graph().origins(frame_of(first));
    assert!(origins.iter().any(|id| matches!(id, Id::Plan(_))));
    assert!(
        !origins
            .iter()
            .any(|id| matches!(id, Id::Operation(_) | Id::Revision(_)))
    );
}
