//! Голоса чистятся сами: какие минуты берут первыми, что бросают и за что второй раз не берутся.
use super::*;
use crate::{
    model::{
        ids::ClipId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind},
        sound_care::VoiceCare,
        time::{TICKS_PER_SECOND, TimeRange},
    },
    session::{
        services::media::{
            fake::{FakeVoices, VoiceAnswer},
            voice::CLEAN,
        },
        works::attention::{LookedAt, Sight},
    },
    test_support::DirectEdits as _,
};
use media_engine::error::EngineError;
use operations::wire::ids::Numbered as _;

const TALK: &str = "/nonexistent/talk.wav";
const SPEECH: &str = "/nonexistent/speech.wav";

fn second(at: i64) -> Time {
    Time::from_ticks(TICKS_PER_SECOND * at)
}

/// Пять минут одной записи, а за ними полминуты другой.
fn film() -> (Project, [ClipId; 2]) {
    let mut film = Project::new(Default::default());
    let track = film.add_track(TrackKind::Audio, "A1");
    let parts = [(TALK, 0, 290), (SPEECH, 290, 320)];
    let clips = parts.map(|(path, start, end)| {
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new(path, streams, second(600));
        let source = film.add_source(source.with_path(path)).unwrap();
        let range = TimeRange::new(second(start), second(end)).unwrap();
        let (kind, speed) = (MediaKind::Audio, Speed::NORMAL);
        let clip = ClipSpec::media_stream(path, source, kind, range, Time::ZERO, speed);
        film.add_clip(track, clip).unwrap()
    });
    (film, clips)
}

/// Открытый проект, в котором голоса чистит проверка.
struct Studio {
    bench: Bench,
    voices: FakeVoices,
    clips: [ClipId; 2],
}

impl Studio {
    fn new() -> Self {
        let voices = FakeVoices::default();
        let cleaner = voices.cleaner();
        let bench = Bench::with(|tools| tools.media.cleaner = cleaner);
        let (film, clips) = film();
        bench.host.open(Opened::new(film)).unwrap();
        Self {
            bench,
            voices,
            clips,
        }
    }

    fn cleans(&self, clip: usize, is_cleaned: bool) {
        let percent = if is_cleaned { 100.0 } else { 0.0 };
        self.bench.person(EditorCommand::SetClipVoiceCare {
            clip: self.clips[clip],
            care: VoiceCare::default().with_cleaning(percent),
        });
    }

    /// Человек смотрит сюда.
    fn looks_at(&self, moment: Time) {
        self.bench.engine.attention().watch(Sight {
            at: Duration::ZERO,
            version: 1,
            is_in_hand: false,
            is_playing: false,
            awaits_frame: false,
            looked_at: LookedAt {
                moment,
                ..LookedAt::default()
            },
        });
    }

    /// Чтение о клипе: состояние, доля и причина.
    fn status(&self, clip: usize) -> Option<(String, f64, Option<String>)> {
        let told = self
            .bench
            .reads(self.bench.owner, "voice.status", json!({}));
        let told = told.unwrap();
        let mut clips = told.as_array().unwrap().iter();
        let own = clips.find(|own| own["clip"] == self.clips[clip].name().as_str())?;
        Some((
            own["state"].as_str().unwrap().to_owned(),
            own["share"].as_f64().unwrap_or_default(),
            own["refusal"]["reason"].as_str().map(str::to_owned),
        ))
    }

    fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so(self) {
            let asked = self.voices.asked();
            assert!(Instant::now() < deadline, "не дождались: {what}; {asked:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn is(&self, clip: usize, state: &str) -> bool {
        self.status(clip).is_some_and(|own| own.0 == state)
    }

    /// Какие минуты брались чистить.
    fn minutes(&self) -> Vec<u64> {
        let asked = self.voices.asked().into_iter();
        asked.map(|(_, minute)| minute).collect()
    }
}

/// Плейхед на третьей минуте: с неё и начинают, а дальше — к краям. Готовое помнят: сила очистки только смешивает и ничего заново не заказывает.
#[test]
fn voices_are_cleaned_from_the_playhead() {
    let studio = Studio::new();
    studio.looks_at(second(130));
    assert_eq!(studio.status(0), None, "чистить ещё не велели");
    studio.cleans(0, true);
    studio.until("голос вычищен", |own| own.is(0, "ready"));
    assert_eq!(studio.minutes(), [2, 1, 3, 0, 4]);
    let files = studio.voices.asked().into_iter();
    assert!(files.into_iter().all(|(file, _)| file.as_os_str() == TALK));
    studio.bench.person(EditorCommand::SetClipVoiceCare {
        clip: studio.clips[0],
        care: VoiceCare::default().with_cleaning(40.0),
    });
    // Второй голос доказывает, что службу после правки уже спросили.
    studio.cleans(1, true);
    studio.until("второй голос вычищен", |own| {
        own.is(1, "ready")
    });
    assert_eq!(studio.minutes(), [2, 1, 3, 0, 4, 0]);
}

/// Не вышло — под клипом причина, а за дело больше не берутся, что бы рядом ни правили. Попросили прямо или включили очистку заново — пробуют ещё раз.
#[test]
fn a_failed_voice_waits_until_it_is_asked_for_again() {
    let studio = Studio::new();
    let lost = VoiceAnswer::Failed(EngineError::SourceMissing(TALK.into()));
    studio.voices.answer(lost.clone());
    studio.cleans(0, true);
    studio.until("неудача", |own| own.is(0, "failed"));
    let reason = studio.status(0).unwrap().2.unwrap();
    assert_eq!(reason, reasons::ENGINE_FAILED);
    assert_eq!(
        studio.minutes(),
        [0],
        "остальные минуты того же файла не трогают"
    );
    studio.voices.answer(VoiceAnswer::Cleaned);
    studio.cleans(1, true);
    studio.until("соседа это не касается", |own| {
        own.is(1, "ready")
    });
    assert_eq!(studio.minutes(), [0, 0]);
    assert!(studio.is(0, "failed"));

    let bench = &studio.bench;
    let clip = json!({ "clip": studio.clips[0].name() });
    let job = bench.orders(bench.owner, CLEAN, clip.clone());
    let ended = bench.ended(job);
    let JobState::Done { result } = ended else {
        panic!("голос не вычищен: {ended:?}");
    };
    assert_eq!(result.unwrap()["minutes"], json!([0, 1, 2, 3, 4]));
    assert!(studio.is(0, "ready"));

    studio.voices.answer(lost);
    let source = studio.bench.document().media_sources()[0].id();
    studio.bench.person(EditorCommand::RelinkMediaSource {
        media: source,
        path: "/nonexistent/other.wav".to_owned(),
    });
    studio.until(
        "файл уже другой, и его тоже пробуют",
        |own| own.is(0, "failed"),
    );
    studio.voices.answer(VoiceAnswer::Cleaned);
    studio.cleans(0, false);
    studio.until("служба забыла неудачу", |own| {
        own.bench.engine.voices().failures() == 0
    });
    assert_eq!(studio.status(0), None);
    studio.cleans(0, true);
    studio.until("включили снова", |own| own.is(0, "ready"));
}

/// Очистку выключили на полуслове: начатая минута не нужна никому, и рука достаётся следующему голосу.
#[test]
fn a_voice_nobody_wants_is_dropped() {
    let studio = Studio::new();
    studio.voices.answer(VoiceAnswer::Stuck(0.5));
    studio.cleans(0, true);
    studio.until("первая минута наполовину", |own| {
        own.status(0).is_some_and(|own| (own.1 - 0.1).abs() < 1e-3)
    });
    studio.cleans(1, true);
    studio.cleans(0, false);
    studio.until("взялись за другого", |own| {
        own.voices
            .asked()
            .last()
            .is_some_and(|(file, _)| file.as_os_str() == SPEECH)
    });
    studio.voices.answer(VoiceAnswer::Cleaned);
    studio.until("и дочистили", |own| own.is(1, "ready"));
    assert_eq!(studio.minutes(), [0, 0]);
    assert_eq!(studio.status(0), None);
}

/// Кеш очистили на полуслове. Начатая минута цела, прежние стёрты, и их чистят заново: готовым голос зовут, только когда на полке лежит он весь.
#[test]
fn a_cleared_cache_is_cleaned_again() {
    let studio = Studio::new();
    let clears = || {
        let bench = &studio.bench;
        let job = bench.orders(
            bench.owner,
            "cache.clear",
            json!({ "kinds": ["clean-voices"] }),
        );
        let ended = bench.ended(job);
        assert!(matches!(ended, JobState::Done { .. }), "{ended:?}");
    };
    studio.cleans(1, true);
    studio.until("голос вычищен", |own| own.is(1, "ready"));
    studio.voices.answer(VoiceAnswer::Stuck(0.5));
    studio.cleans(0, true);
    studio.until("первая минута наполовину", |own| {
        own.minutes() == [0, 0]
    });
    // Чистки очистка не ждёт: полку занимают только на миг, когда минуту кладут.
    clears();
    assert!(studio.is(1, "working"), "его минута стёрта");
    studio.voices.answer(VoiceAnswer::Cleaned);
    studio.until("всё вычищено снова", |own| {
        own.is(0, "ready") && own.is(1, "ready")
    });
    let talk = studio
        .voices
        .asked()
        .into_iter()
        .filter(|(file, _)| file.as_os_str() == TALK);
    assert_eq!(talk.count(), 5, "начатая до очистки минута не пропала");
}

/// Очистку включили в ветке, которой нет на экране: голоса готовят и ей.
#[test]
fn voices_of_every_variant_are_cleaned() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let try_out = json!({ "name": "Try", "parent": 1 });
    let made = bench.acts(bench.owner, "variant.make", try_out).unwrap();
    let other = VariantId(made["id"].as_u64().unwrap());
    let edit = protocol::Edit {
        operation: OperationId::new("aside").unwrap(),
        place: protocol::Place::root(other),
        expected: bench
            .host
            .frozen(bench.host.project_turn(), other)
            .unwrap()
            .revision,
        reads: Vec::new(),
        commands: vec![protocol::Command {
            op: "clip.set_voice_care".to_owned(),
            input: json!({ "clip": studio.clips[1].name(), "care": { "evenness": 0.0, "cleaning": 100.0 } }),
            created_as: None,
        }],
        mode: protocol::EditMode::Apply,
        label: None,
    };
    let session = bench.host.session();
    let answer = session.handle(bench.owner, RequestId(7), Request::Edit(edit));
    assert!(
        !matches!(answer, ServerMessage::Refused { .. }),
        "{answer:?}"
    );
    studio.until("голос чужой ветки вычищен", |own| {
        own.minutes() == [0]
    });
    assert_eq!(
        studio.status(1),
        None,
        "в показанной ветке чистить не велели"
    );
}

/// Чистить не велено — просить не о чем. Ход очистки читают те, кому открыт проект.
#[test]
fn only_an_ordered_voice_can_be_asked_for() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let clip = json!({ "clip": studio.clips[0].name() });
    let refusal = bench.acts(bench.owner, CLEAN, clip).unwrap_err();
    assert_eq!(reason(&refusal), reasons::VOICE_NOT_CLEANED);
    let stranger = bench.guest("stranger", &[Right::ReadContent]);
    let refusal = bench
        .reads(stranger, "voice.status", json!({}))
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    let watcher = bench.guest("watcher", &[Right::ReadProject]);
    bench.reads(watcher, "voice.status", json!({})).unwrap();
    assert!(studio.voices.asked().is_empty());
}
