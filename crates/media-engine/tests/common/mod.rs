//! Общее для проверок журнала: проигрыватель без звуковой карты человека и чёрный ящик, который за ним следит.
#![allow(dead_code)]
// Каждая проверка собирается отдельно и берёт отсюда своё.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "../../../trace/tests/table/mod.rs"]
mod table;

use media_engine::{
    playback::{
        PlaybackPhase, Player,
        stand::{StandCard, player_of},
    },
    test_support::{FixedStyle, clip, media, seconds, segment, timeline},
    time::MediaTime,
    timeline::*,
};
use recorder::{Entry, Explanation, FlightRecorder, Folders, Levels, Ports, Settings, Story};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use table::{Table, Told};
use trace::{FrameId, Id, Level, Number, Recorder};

/// Дольше исправный проигрыватель не думает, даже если видеокарту изображает занятый процессор.
pub const PATIENCE: Duration = Duration::from_secs(60);
/// Намного дольше запаса готовых кадров и звука: такую заминку не спутать с работой занятой машины.
pub const SLOW: Duration = Duration::from_millis(700);

/// Чёрный ящик, который помнит всё, что расскажет движок. Один на программу: журнал у процесса один.
pub fn black_box(level: Level) -> FlightRecorder {
    let mut settings = Settings::default();
    settings.memory.levels = Levels::everywhere(level);
    // Картинка с подробностями пишет до тысячи записей в секунду, а сцена длится секунды.
    settings.memory.records_per_thread = 1 << 15;
    settings.memory.rings_bytes = 256 << 20;
    let journal = Recorder::new(settings.rings()).unwrap();
    trace::install(journal.clone()).unwrap();
    let ports = Ports {
        storages: Arc::new(Folders),
        signals: Vec::new(),
    };
    let (flight, corrections) = FlightRecorder::start(journal, settings, ports).unwrap();
    assert_eq!(corrections, []);
    flight
}

/// Несжатое видео: разбирает его процессор на любой машине, а кадры в файле одинаковой длины.
pub fn raw_pictures() -> PathBuf {
    media(
        "raw-pictures.nut",
        &format!(
            "-f lavfi -i testsrc2=s=320x180:r=30:d={RAW_SECONDS} -c:v rawvideo -pix_fmt yuv420p -f nut"
        ),
    )
}
pub const RAW_SECONDS: f64 = 4.0;

/// Клип из файла с его начала.
pub fn footage(id: u64, path: PathBuf, from: f64, to: f64) -> VisualClip {
    let content = VisualContent::Media(segment(path, from));
    let mut footage = clip(id, content, VisualStyle::default());
    footage.range = media_engine::test_support::range(from, to);
    footage
}

/// Проигрывает монтаж до места `until` и забирает кадры, как это делает окно.
pub fn play_until(gpu: &gpu::Gpu, montage: Timeline, until: f64) -> Player {
    play_with(gpu, montage, until, |_, _| {})
}

/// То же, но `meanwhile` зовут всё время игры и говорят ему место.
pub fn play_with(
    gpu: &gpu::Gpu,
    montage: Timeline,
    until: f64,
    mut meanwhile: impl FnMut(&Player, f64),
) -> Player {
    let player = player_of(&StandCard::default(), gpu.clone(), montage, Arc::new(|| {}));
    player.play(1.0);
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = player.poll();
        let issues = status.frame.map(|frame| frame.issues).unwrap_or_default();
        assert_eq!(issues, [], "кадр обязан нарисоваться");
        assert_eq!(status.device_error, None);
        assert_ne!(status.phase, PlaybackPhase::Paused, "игра оборвалась");
        meanwhile(&player, status.position.as_secs_f64());
        if status.position >= seconds(until) {
            return player;
        }
        assert!(Instant::now() < deadline, "игра стоит на месте");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Каждая запись обязана быть такой, какой её обещает `docs/core/events.md`.
#[track_caller]
pub fn check_against_the_document(story: &Story) {
    let table = Table::read();
    for entry in story.entries() {
        let names = &entry.kind.value_names;
        let values = entry.values.iter();
        table.check(&Told {
            name: entry.name(),
            phase: entry.phase,
            values: values
                .map(|(place, value)| (names[*place].as_str(), value.unit))
                .collect(),
            about: entry.subjects().collect(),
            causes: entry.causes().collect(),
        });
    }
}

/// Ответ чёрного ящика словами: его читают, когда проверка не прошла.
pub fn describe(explanation: &Explanation) -> String {
    let milliseconds = |nanoseconds: u64| Duration::from_nanos(nanoseconds).as_secs_f64() * 1e3;
    let mut lines = vec![format!(
        "{:?}, жил {:?}",
        explanation.about, explanation.lived
    )];
    lines.extend(explanation.delays.iter().take(12).map(|delay| {
        let about: Vec<String> = delay.entry.subjects().map(|id| id.to_string()).collect();
        let causes: Vec<String> = delay.entry.causes().map(|id| id.to_string()).collect();
        format!(
            "{:>9.3} из {:>9.3} мс ±{:.3} {} о {about:?} из-за {causes:?}",
            milliseconds(delay.own_ns),
            milliseconds(delay.length_ns),
            milliseconds(delay.error_ns),
            delay.entry.name(),
        )
    }));
    let names = |entries: &[&recorder::Entry]| -> Vec<String> {
        entries
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect()
    };
    lines.push(format!("без конца {:?}", names(&explanation.unfinished)));
    lines.push(format!("без времени {:?}", names(&explanation.untimed)));
    lines.push(format!("неясно {:?}", names(&explanation.unclear)));
    lines.push(format!("не видны {:?}", explanation.blind));
    lines.push(format!("без записей {:?}", explanation.unknown));
    lines.push(format!("потери {:?}", explanation.losses));
    lines.join("\n")
}

/// Монтаж из одной дорожки картинки.
pub fn montage(clips: Vec<VisualClip>) -> Timeline {
    timeline(vec![clips])
}

/// Клип сплошного цвета.
pub fn plain(id: u64, from: f64, to: f64) -> VisualClip {
    let mut plain = clip(
        id,
        VisualContent::Media(segment(media_engine::test_support::solid("c03030"), 0.0)),
        VisualStyle::default(),
    );
    plain.range = media_engine::test_support::range(from, to);
    plain.style = Arc::new(FixedStyle(VisualStyle::default(), 1.0));
    plain
}

/// Клип, у которого вид или громкость один раз считаются очень долго.
#[derive(Debug)]
pub struct Sleepy {
    /// Место, с которого сон уже положен.
    from: MediaTime,
    has_slept: AtomicBool,
    is_heard: bool,
}

impl Sleepy {
    /// Долго считается вид.
    pub fn seen(from: f64) -> Self {
        Self::new(from, false)
    }

    /// Долго считается громкость.
    pub fn heard(from: f64) -> Self {
        Self::new(from, true)
    }

    fn new(from: f64, is_heard: bool) -> Self {
        Self {
            from: seconds(from),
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

pub fn named<'a>(story: &'a Story, name: &'a str) -> impl Iterator<Item = &'a Entry> {
    story
        .entries()
        .iter()
        .filter(move |entry| entry.name() == name)
}

pub fn whole(entry: &Entry, name: &str) -> i64 {
    match entry.value(name).unwrap().number {
        Number::Whole(number) => number,
        Number::Real(_) => panic!("здесь только целые"),
    }
}

pub fn frame_of(entry: &Entry) -> FrameId {
    let frame = entry.subjects().find_map(|id| match id {
        Id::Frame(frame) => Some(frame),
        _ => None,
    });
    frame.unwrap()
}

/// Первый в ответе — эта стадия, и заняла она большую часть заминки.
#[track_caller]
pub fn assert_guilty<'a>(explanation: &'a Explanation, stage: &str) -> &'a Entry {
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

/// Проигрывает сцену и отдаёт то, что о ней рассказал чёрный ящик.
pub struct Scene<'a> {
    flight: &'a FlightRecorder,
    began: Instant,
}

impl<'a> Scene<'a> {
    pub fn begin(flight: &'a FlightRecorder) -> Self {
        let began = Instant::now();
        // Рассказ отсчитывают от вопроса, а не от начала: первые записи не должны оказаться на самом краю.
        thread::sleep(Duration::from_millis(100));
        Self { flight, began }
    }

    /// Рассказ обо всём, что было до сих пор.
    pub fn so_far(&self) -> Story {
        let story = self.flight.remembered(self.began.elapsed()).unwrap();
        check_against_the_document(&story);
        story
    }

    /// Проигрыватель закрывают раньше: его потоки договаривают.
    pub fn story(self, player: Player) -> Story {
        drop(player);
        self.so_far()
    }
}
