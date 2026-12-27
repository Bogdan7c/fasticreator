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
    timeline::*,
};
use recorder::{Explanation, FlightRecorder, Folders, Levels, Ports, Settings, Story};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use table::{Table, Told};
use trace::{Level, Recorder};

/// Дольше исправный проигрыватель не думает, даже если видеокарту изображает занятый процессор.
const PATIENCE: Duration = Duration::from_secs(60);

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
    play_with(gpu, montage, until, |_| {})
}

/// То же, но `meanwhile` зовут всё время игры и говорят ему место.
pub fn play_with(
    gpu: &gpu::Gpu,
    montage: Timeline,
    until: f64,
    mut meanwhile: impl FnMut(f64),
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
        meanwhile(status.position.as_secs_f64());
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
