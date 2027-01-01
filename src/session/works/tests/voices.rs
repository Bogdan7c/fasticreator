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
        Self::beside(|_| ())
    }

    /// То же, но и остальные инструменты нужны не обычные.
    fn beside(change: impl FnOnce(&mut Tools)) -> Self {
        let voices = FakeVoices::default();
        let cleaner = voices.cleaner();
        let bench = Bench::with(|tools| {
            tools.media.cleaner = cleaner;
            change(tools);
        });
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

/// До самой чистки дело не дошло: полок не дали. Клип говорит о неудаче, а не о вечном нуле процентов.
#[test]
fn a_voice_that_could_not_even_start_says_so() {
    let studio = Studio::beside(|tools| {
        tools.workshop = Arc::new(NoCard {
            has_no_shelves: true,
            ..NoCard::default()
        });
    });
    studio.cleans(0, true);
    studio.until("неудача", |own| own.is(0, "failed"));
    let reason = studio.status(0).unwrap().2.unwrap();
    assert_eq!(reason, reasons::ENGINE_NOT_HERE);
}

/// Работа упала, или её остановил человек. Сами за неё больше не возьмутся, и ждать её никто не зовёт. Включили очистку заново — пробуют ещё раз.
#[test]
fn a_voice_whose_work_is_over_is_never_left_waiting() {
    let studio = Studio::new();
    let bench = &studio.bench;
    studio.voices.answer(VoiceAnswer::Crashes);
    studio.cleans(0, true);
    studio.until("упала", |own| own.is(0, "failed"));
    assert_eq!(studio.status(0).unwrap().2.unwrap(), reasons::CRASHED);

    studio.voices.answer(VoiceAnswer::Stuck(0.5));
    studio.cleans(1, true);
    studio.until("второй чистят", |own| own.minutes().len() == 2);
    let situation = |kind: &str| {
        let session = bench.host.session();
        let told = session.handle(bench.owner, RequestId(9), Request::Situation);
        let ServerMessage::Situation { situation, .. } = told else {
            panic!("ждали состояния: {told:?}");
        };
        let mut jobs = situation.jobs.into_iter();
        let own = jobs.find(|job| job.kind == kind && !job.state.is_over());
        own.map(|job| job.id)
    };
    let job = situation(CLEAN).unwrap();
    bench.host.session().cancel_job(bench.owner, job).unwrap();
    studio.until("остановили", |own| own.is(1, "failed"));

    studio.voices.answer(VoiceAnswer::Cleaned);
    for (clip, left) in [(0, 1), (1, 0)] {
        studio.cleans(clip, false);
        studio.until("забыли", |own| own.status(clip).is_none());
        // Служба видит не каждую правку: ей дают заметить и эту.
        studio.until("и служба тоже", |own| {
            own.bench.engine.voices().failures() == left
        });
        studio.cleans(clip, true);
        studio.until("вычищен", |own| own.is(clip, "ready"));
    }
}

/// Один файл у двух клипов, и очистка сорвалась. Человек выключает и включает её у одного, а второй просит о ней по-прежнему — это всё равно новая попытка.
#[test]
fn switching_one_of_two_clips_of_a_file_tries_again() {
    let studio = Studio::new();
    let bench = &studio.bench;
    studio
        .voices
        .answer(VoiceAnswer::Failed(EngineError::Neural(
            "нет памяти".into(),
        )));
    studio.cleans(0, true);
    studio.until("неудача", |own| own.is(0, "failed"));
    // Второй клип того же файла: слышно ту же первую минуту.
    let document = bench.document();
    let (track, source) = (document.tracks()[0].id(), document.media_sources()[0].id());
    let range = TimeRange::new(second(330), second(350)).unwrap();
    let (kind, speed) = (MediaKind::Audio, Speed::NORMAL);
    let spec = ClipSpec::media_stream("again", source, kind, range, Time::ZERO, speed);
    let place = crate::model::project::MediaPlace::Track(track);
    bench.person(EditorCommand::InsertMedia { spec, place });
    let second_clip = {
        let document = bench.document();
        document
            .clips_everywhere()
            .find(|clip| clip.name() == "again")
            .unwrap()
            .id()
    };
    let cleans_second = |percent| {
        bench.person(EditorCommand::SetClipVoiceCare {
            clip: second_clip,
            care: VoiceCare::default().with_cleaning(percent),
        });
    };
    let notices = |clips: usize, what: &str| {
        studio.until(what, |own| own.bench.engine.voices().clips_seen() == clips);
    };
    cleans_second(100.0);
    notices(2, "о втором узнали");
    assert!(
        studio.is(0, "failed"),
        "сам по себе второй клип ничего не меняет"
    );
    assert_eq!(studio.minutes(), [0]);

    studio.voices.answer(VoiceAnswer::Cleaned);
    cleans_second(0.0);
    notices(1, "выключили");
    assert!(studio.is(0, "failed"));
    cleans_second(100.0);
    studio.until("попробовали снова", |own| {
        own.is(0, "ready")
    });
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

/// Голос очистить не вышло.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let studio = Studio::new();
    let lost = VoiceAnswer::Failed(EngineError::SourceMissing(TALK.into()));
    studio.voices.answer(lost);
    studio.cleans(0, true);
    studio.until("неудачи", |studio| studio.is(0, "failed"));
    let [told] = switching.switched(&studio.bench, [("voice.status", json!({}))]);
    assert_eq!(told[0]["state"], "working", "{told}");
}
