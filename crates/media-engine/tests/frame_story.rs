//! Почему кадр опоздал: монтаж играет с одной заранее замедленной стадией, а чёрный ящик по одним записям обязан
//! назвать именно её. Отдельная программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use gpu::{ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, TimingFeed};
use media_engine::{
    effect_cost::EffectCost,
    playback::{Player, Programme},
    render::{FrameRenderer, RenderPace},
    test_support::*,
    time::MediaTime,
    timeline::*,
};
use recorder::{Entry, Explanation, FlightRecorder, Story};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use trace::{FrameId, Id, Level, Number, OperationId, PlanTrace, RevisionId};

/// Намного дольше запаса готовых кадров и звука: такую заминку не спутать с работой занятой машины.
const SLOW: Duration = Duration::from_millis(700);
/// Место монтажа, где стадия замедлена: проигрыватель к нему уже разогнался.
const FAULT_AT: f64 = 1.0;
/// Дальше стадия давно закончилась, и о ней успели рассказать.
const UNTIL: f64 = 2.8;

/// Проигрывает сцену и отдаёт то, что о ней рассказал чёрный ящик.
struct Scene<'a> {
    flight: &'a FlightRecorder,
    began: Instant,
}

impl<'a> Scene<'a> {
    fn begin(flight: &'a FlightRecorder) -> Self {
        let began = Instant::now();
        // Рассказ отсчитывают от вопроса, а не от начала: первые записи не должны оказаться на самом краю.
        thread::sleep(Duration::from_millis(100));
        Self { flight, began }
    }

    /// Проигрыватель закрывают раньше: его потоки договаривают.
    fn story(self, player: Player) -> Story {
        drop(player);
        let story = self.flight.remembered(self.began.elapsed()).unwrap();
        check_against_the_document(&story);
        story
    }
}

fn named<'a>(story: &'a Story, name: &'a str) -> impl Iterator<Item = &'a Entry> {
    story
        .entries()
        .iter()
        .filter(move |entry| entry.name() == name)
}

fn whole(entry: &Entry, name: &str) -> i64 {
    match entry.value(name).unwrap().number {
        Number::Whole(number) => number,
        Number::Real(_) => panic!("здесь только целые"),
    }
}

fn frame_of(entry: &Entry) -> FrameId {
    let frame = entry.subjects().find_map(|id| match id {
        Id::Frame(frame) => Some(frame),
        _ => None,
    });
    frame.unwrap()
}

/// Кадр, который опоздал сильнее всех, и на сколько.
fn latest_frame(story: &Story) -> (FrameId, Duration) {
    let late = named(story, "playback.frame.late").max_by_key(|entry| whole(entry, "late_by"));
    let late = late.expect("кадр обязан опоздать");
    (
        frame_of(late),
        Duration::from_nanos(whole(late, "late_by") as u64),
    )
}

/// Первый в ответе — эта стадия, и заняла она большую часть заминки.
#[track_caller]
fn assert_guilty<'a>(explanation: &'a Explanation, stage: &str) -> &'a Entry {
    let words = describe(explanation);
    assert!(
        explanation.is_certain(),
        "ответ обязан быть уверенным\n{words}"
    );
    let first = &explanation.delays[0];
    assert_eq!(first.entry.name(), stage, "\n{words}");
    assert!(first.own_ns * 2 > SLOW.as_nanos() as u64, "\n{words}");
    first.entry
}

/// Проверки идут подряд: журнал у них общий, а видеокарту чужая сцена заняла бы.
#[test]
fn the_records_name_the_stage_that_was_slow() {
    let flight = black_box(Level::Telemetry);
    let gpu = gpu();
    a_slow_file(&flight, &gpu);
    a_slow_shader(&flight, &gpu);
    a_busy_queue(&flight, &gpu);
    a_slow_processor(&flight, &gpu);
    a_slow_sound(&flight, &gpu);
    the_command_is_reachable_from_the_frame(&flight, &gpu);
}

/// Файл, который посреди чтения замолкает: так ведёт себя уснувший диск или сеть.
fn stalling_file() -> (PathBuf, thread::JoinHandle<()>) {
    let whole = raw_pictures();
    let pipe = std::env::temp_dir().join(format!("fasticreator-story-{}.nut", std::process::id()));
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let path = pipe.clone();
    let writer = thread::spawn(move || {
        let mut bytes = Vec::new();
        File::open(whole).unwrap().read_to_end(&mut bytes).unwrap();
        // Кадры одинаковой длины: место в файле — это место в монтаже.
        let stall = (bytes.len() as f64 * FAULT_AT / RAW_SECONDS) as usize;
        let mut pipe = OpenOptions::new().write(true).open(path).unwrap();
        let (before, after) = bytes.split_at(stall);
        pipe.write_all(before).unwrap();
        thread::sleep(SLOW);
        // Проигрыватель закрывает файл, не дочитав: остаток ему не нужен.
        let _ = pipe.write_all(after);
    });
    (pipe, writer)
}

fn a_slow_file(flight: &FlightRecorder, gpu: &Gpu) {
    let (file, writer) = stalling_file();
    let montage = montage(vec![footage(7, file.clone(), 0.0, RAW_SECONDS)]);
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage, UNTIL);
    let story = scene.story(player);
    writer.join().unwrap();
    std::fs::remove_file(file).unwrap();
    let (frame, _) = latest_frame(&story);
    let guilty = story.explain(frame);
    let read = assert_guilty(&guilty, "decoding.read");
    assert_eq!(whole(read, "clip"), 7);
    // Кадр без подробностей: какой он и что процессор читал его сам, видно и на уровне событий.
    let fallback = named(&story, "decoding.on_processor").next().unwrap();
    assert_eq!(whole(fallback, "clip"), 7);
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

/// Эффект, на который этой видеокарте нужно не меньше [`SLOW`].
fn heavy_effect(gpu: &Gpu) -> VideoEffect {
    let mut steps = 1;
    loop {
        let effect = toil(steps);
        let took = time_of(gpu, &effect);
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
    let story = scene.story(player);
    let (frame, late_by) = latest_frame(&story);
    assert!(late_by * 2 > SLOW, "{late_by:?}");
    let guilty = story.explain(frame);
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
            let began = Instant::now();
            let sent = self.work(rounds, None);
            self.gpu.wait(sent, Duration::from_secs(60)).unwrap();
            let took = began.elapsed();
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
        let player = play_with(gpu, montage, UNTIL, |at| {
            if at >= FAULT_AT && sent.is_none() {
                sent = Some(stranger.work(rounds, label));
            }
        });
        let story = scene.story(player);
        let sent = gpu.numbered(sent.unwrap());
        let (frame, _) = latest_frame(&story);
        let guilty = story.explain(frame);
        let guilty = assert_guilty(&guilty, stage);
        match label {
            None => assert!(guilty.causes().any(|cause| cause == sent.into())),
            Some(_) => assert!(guilty.is_about(sent)),
        }
    }
}

/// Клип, у которого вид или громкость один раз считаются очень долго.
#[derive(Debug)]
struct Sleepy {
    /// Место, с которого сон уже положен.
    from: MediaTime,
    has_slept: AtomicBool,
    is_heard: bool,
}

impl Sleepy {
    fn new(is_heard: bool) -> Self {
        Self {
            from: seconds(FAULT_AT),
            has_slept: AtomicBool::new(false),
            is_heard,
        }
    }

    fn pass(&self, at: MediaTime) {
        if at >= self.from && !self.has_slept.swap(true, Ordering::Relaxed) {
            thread::sleep(SLOW);
        }
    }
}

impl StyleSource for Sleepy {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
        if !self.is_heard {
            self.pass(at.at);
        }
        VisualStyle::default()
    }

    fn gain_at(&self, at: MediaTime) -> f32 {
        if self.is_heard {
            self.pass(at);
        }
        1.0
    }
}

fn a_slow_processor(flight: &FlightRecorder, gpu: &Gpu) {
    let mut sleepy = plain(1, 0.0, 6.0);
    sleepy.style = Arc::new(Sleepy::new(false));
    let scene = Scene::begin(flight);
    let player = play_until(gpu, montage(vec![sleepy]), UNTIL);
    let story = scene.story(player);
    let (frame, late_by) = latest_frame(&story);
    assert!(late_by * 2 > SLOW, "{late_by:?}");
    assert_guilty(&story.explain(frame), "playback.frame.prepare");
    // Следующему кадру пришлось перескочить через пропавшие, и виноватым назван тот, кто их задержал.
    let skipped = named(&story, "playback.frame.skipped")
        .find(|entry| entry.causes().any(|cause| cause == Id::from(frame)));
    assert!(whole(skipped.unwrap(), "frames") > 5);
}

fn a_slow_sound(flight: &FlightRecorder, gpu: &Gpu) {
    let tone = media(
        "story-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=6 -ac 2 -c:a pcm_s16le",
    );
    let mut sleepy = audio_clip(9, tone.clone(), 0.0, 6.0, 0.0);
    sleepy.style = Arc::new(Sleepy::new(true));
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
