//! Речь монтажа: что слушают сами, когда перестают, за что второй раз не берутся и что читают программы.
use super::*;
use crate::{
    engine::{cache_care::CacheKind, speech::fake::FakeSpeech},
    model::{
        project::{ClipSpec, MediaPlace, Speed},
        sound_care::{RoleChoice, SoundRole},
        time::{TICKS_PER_SECOND, TimeRange},
    },
    session::services::media::speech::{STOP, Speech, TRANSCRIBE},
};
use media_engine::{
    error::EngineError,
    test_support::spoken,
    transcript::{Reach, SpeechProgress, Transcripts},
};

/// Открытый монтаж, речь которого слушает проверка: шесть секунд записи.
struct Studio {
    bench: Bench,
    ear: FakeSpeech,
}

fn second(at: i64) -> Time {
    Time::from_ticks(TICKS_PER_SECOND * at)
}

impl Studio {
    /// Модели уже на месте.
    fn new() -> Self {
        let studio = Self::without_models();
        studio.brings_models();
        studio
    }

    fn without_models() -> Self {
        Self::within(ClientSettings::default())
    }

    fn within(limits: ClientSettings) -> Self {
        let ear = FakeSpeech::default();
        let own = ear.clone();
        let bench = Bench::within(limits, |tools| {
            let texts = "/nonexistent/transcripts".into();
            tools.media.memory.speech = Speech::new(Arc::new(own), texts, tools.afresh.clone());
        });
        // Звук файла измеряет другая служба, а что здесь говорят, известно заранее.
        bench.person(EditorCommand::SetTrackState {
            track: bench.track,
            state: TrackState::Role(RoleChoice::Chosen(SoundRole::Voice)),
        });
        Self { bench, ear }
    }

    fn brings_models(&self) {
        let known = self.bench.engine.known_models();
        let names = known.catalogue().all().map(|(_, model)| model.id.clone());
        for name in names.collect::<Vec<_>>() {
            self.bench.models.put(&name, Presence::Ready);
        }
        self.bench.engine.look_at_models();
    }

    fn speech(&self) -> &Speech {
        self.bench.engine.speech()
    }

    fn transcribes(&self) -> JobId {
        self.bench.orders(self.bench.owner, TRANSCRIBE, json!({}))
    }

    fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so(self) {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Сколько раз просили слушать всё и сколько мест назвали в последний раз.
    fn asked(&self) -> (usize, usize) {
        let state = self.ear.state();
        let mut all = state.wanted.iter();
        let all = all.by_ref().filter(|own| own.reach == Reach::Everything);
        let (mut count, mut places) = (0, 0);
        for own in all {
            (count, places) = (count + 1, own.needs.len());
        }
        (count, places)
    }

    fn has_heard(&self, phrases: &[(&str, f64)]) {
        let own = self.bench.document();
        let path = own.media_sources()[0].asset_path().unwrap().to_owned();
        let phrases = phrases.iter();
        let phrases = phrases.map(|(text, start)| spoken(text, *start, 2.0));
        let mut state = self.ear.state();
        state.transcripts = Transcripts::from_iter([(path.into(), phrases.collect())]);
        state.progress = Some(SpeechProgress::Ready);
    }

    /// Тот же файл ещё раз, другим его местом.
    fn adds_a_clip(&self) {
        let bench = &self.bench;
        let range = TimeRange::new(second(20), second(22)).unwrap();
        let (kind, speed) = (crate::model::media::MediaKind::Audio, Speed::NORMAL);
        let clip = ClipSpec::media_stream("more", bench.media, kind, range, Time::ZERO, speed);
        let place = MediaPlace::Track(bench.track);
        bench.person(EditorCommand::InsertMedia { spec: clip, place });
    }

    fn moves_the_clip(&self, to: i64) {
        let clip = self
            .bench
            .document()
            .clips_everywhere()
            .next()
            .unwrap()
            .id();
        let (to_track, start) = (self.bench.track, second(to));
        self.bench.person(EditorCommand::MoveClip {
            clip,
            to_track,
            start,
        });
    }

    fn reads(&self, query: &str, input: Value) -> Result<Value, Refusal> {
        self.bench.reads(self.bench.owner, query, input)
    }

    fn status(&self) -> Value {
        self.reads("speech.status", json!({})).unwrap()
    }
}

/// Попросили — и дальше текст догоняет правки сам. Новое место файла слушают, а сдвинутый клип ничего не стоит: текст принадлежит файлу.
#[test]
fn the_text_follows_the_edits_until_it_is_told_to_stop() {
    let studio = Studio::new();
    let bench = &studio.bench;
    studio.moves_the_clip(1);
    assert_eq!(
        studio.status()["state"],
        "idle",
        "сам редактор не слушает ничего"
    );
    let job = studio.transcribes();
    studio.until("начали", |own| own.asked() == (1, 1));
    assert_eq!(studio.status()["state"], "working");
    studio.has_heard(&[("раз два", 1.0)]);
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    let status = studio.status();
    assert_eq!(
        (&status["state"], &status["listens"]),
        (&json!("ready"), &json!(true))
    );
    assert_eq!(status["material"], "speech");

    studio.moves_the_clip(3);
    studio.adds_a_clip();
    studio.until("новое место", |own| own.asked().1 == 2);
    assert_eq!(studio.asked().0, 2, "сдвиг сам по себе ничего не просит");

    let job = bench.orders(bench.owner, STOP, json!({}));
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    assert_eq!(studio.status()["listens"], json!(false));
    bench.undoes();
    studio.moves_the_clip(5);
    // Вторая служба доказывает, что после правки уже спросили всех.
    assert_eq!(studio.asked().0, 2);
}

/// Правка посреди дела ничего не бросает: та же работа дослушивает и новое.
#[test]
fn an_edit_in_the_middle_joins_the_same_job() {
    let studio = Studio::new();
    let job = studio.transcribes();
    studio.until("начали", |own| own.asked() == (1, 1));
    studio.adds_a_clip();
    studio.until("узнали о новом", |own| own.asked() == (2, 2));
    assert!(is_running(&studio.bench.job(job).state));
    studio.has_heard(&[]);
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    assert_eq!(studio.asked().0, 2);
}

/// Моделей нет. Отказ несёт готовый вход и вес, и той же просьбой после скачивания начинают слушать.
#[test]
fn missing_models_are_named_with_everything_needed_to_get_them() {
    let studio = Studio::without_models();
    let bench = &studio.bench;
    let ended = bench.ended(studio.transcribes());
    assert_eq!(why(&ended), reasons::SPEECH_MODEL_MISSING);
    let JobState::Failed { refusal } = ended else {
        unreachable!();
    };
    let models = refusal.details["fetch"]["models"].as_array().unwrap();
    assert_eq!(models.len(), 2, "сама речь и места слов: {models:?}");
    assert!(refusal.details["bytes"].as_u64().unwrap() > 0);
    assert_eq!(studio.asked().0, 0);
    assert!(!studio.speech().listens(), "отказ ничего не включает");

    let fetching = bench.orders(
        bench.owner,
        "models.fetch",
        refusal.details["fetch"].clone(),
    );
    for model in models {
        bench.models.finish(model.as_str().unwrap(), Ok(()));
    }
    assert!(matches!(bench.ended(fetching), JobState::Done { .. }));
    studio.has_heard(&[]);
    assert!(matches!(
        bench.ended(studio.transcribes()),
        JobState::Done { .. }
    ));
}

/// Не вышло — причину видно в чтении, и правки за дело больше не берутся. Попросили снова — пробуют.
#[test]
fn a_failure_is_not_repeated_until_somebody_asks() {
    let studio = Studio::new();
    let job = studio.transcribes();
    studio.until("начали", |own| own.asked() == (1, 1));
    let error = EngineError::Neural("нет памяти".into());
    studio.ear.state().progress = Some(SpeechProgress::Failed(error));
    assert_eq!(why(&studio.bench.ended(job)), reasons::SPEECH_NOT_RUN);
    let status = studio.status();
    assert_eq!(status["state"], "failed");
    assert_eq!(status["refusal"]["reason"], reasons::SPEECH_NOT_RUN);
    studio.adds_a_clip();
    assert_eq!(studio.asked().0, 1);
    let job = studio.transcribes();
    studio.until("снова", |own| own.asked() == (2, 2));
    studio.has_heard(&[]);
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    assert_eq!(studio.status()["state"], "ready");
}

/// Просьбу исполнили, правку догоняют сами, и слух на ней упал, ничего не сказав. Отвечают «не вышло», а не «слушаю», и попросить можно снова.
#[test]
fn listening_that_crashed_is_not_said_to_go_on() {
    let studio = Studio::new();
    let job = studio.transcribes();
    studio.until("начали", |own| own.asked() == (1, 1));
    studio.has_heard(&[]);
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    studio.ear.state().crashes = true;
    studio.adds_a_clip();
    studio.until("неудачи", |own| own.status()["state"] == "failed");
    assert_eq!(studio.status()["refusal"]["reason"], reasons::CRASHED);
    studio.ear.state().crashes = false;
    let job = studio.transcribes();
    studio.until("снова", |own| own.ear.state().sat_down == 3);
    studio.has_heard(&[]);
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    assert_eq!(studio.status()["state"], "ready");
}

/// Остановить можно и самой просьбой, и отдельным действием: чужая работа тогда говорит, что её перестали ждать. Другая модель и другой проект выключают её тоже.
#[test]
fn listening_ends_in_every_way_a_person_expects() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let session = bench.host.session();
    let job = studio.transcribes();
    studio.until("начали", |own| own.asked().0 == 1);
    session.cancel_job(bench.owner, job).unwrap();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    studio.until("желание снято", |own| !own.speech().listens());

    let job = studio.transcribes();
    studio.until("начали снова", |own| own.asked().0 == 2);
    let stop = bench.orders(bench.owner, STOP, json!({}));
    assert_eq!(why(&bench.ended(job)), reasons::SPEECH_STOPPED);
    assert!(matches!(bench.ended(stop), JobState::Done { .. }));

    studio.has_heard(&[]);
    assert!(matches!(
        bench.ended(studio.transcribes()),
        JobState::Done { .. }
    ));
    assert!(studio.speech().listens());
    let models = bench.engine.known_models().catalogue().speech.clone();
    let other = models[1].id.as_str();
    bench.chosen.lock().unwrap().media.speech_model = Some(other.into());
    studio.adds_a_clip();
    studio.until("о другой модели не просили", |own| {
        !own.speech().listens()
    });

    assert!(matches!(
        bench.ended(studio.transcribes()),
        JobState::Done { .. }
    ));
    let wanted = studio
        .ear
        .state()
        .wanted
        .last()
        .unwrap()
        .listener
        .model
        .clone();
    assert_eq!(wanted, other);
    bench.host.open(Opened::new(bench.document())).unwrap();
    studio.until("другой проект", |own| !own.speech().listens());
}

/// Программа читает слова, паузы и ход, каждая со своим правом. Правила пауз — в просьбе, а не названное — из настроек человека.
#[test]
fn programs_read_words_and_gaps() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let refusal = studio.reads("speech.gaps", json!({})).unwrap_err();
    assert_eq!(reason(&refusal), reasons::SPEECH_NOT_HEARD);
    // Чтение само просит достать готовое с диска, но слушать не начинает.
    studio.until("за готовым сходили", |own| {
        !own.ear.state().wanted.is_empty()
    });
    assert_eq!(studio.asked().0, 0);

    studio.has_heard(&[("раз два", 1.0), ("три пять", 5.0)]);
    let words = studio.reads("speech.words", json!({})).unwrap();
    let texts: Vec<_> = words
        .as_array()
        .unwrap()
        .iter()
        .map(|own| &own["text"])
        .collect();
    assert_eq!(texts, ["раз два", "три пять"]);
    assert_eq!(words[0]["words"][1]["text"], "два");
    assert_eq!(
        (&words[0]["start"], &words[1]["end"]),
        (&json!("1s"), &json!("7s"))
    );
    let near = json!({ "range": { "start": "4s", "end": "6s" } });
    let near = studio.reads("speech.words", near).unwrap();
    assert_eq!(near.as_array().unwrap().len(), 1);

    let gaps = studio.reads("speech.gaps", json!({})).unwrap();
    assert_eq!(gaps.as_array().unwrap().len(), 1);
    assert_eq!(
        (&gaps[0]["kind"], &gaps[0]["length"]),
        (&json!("pause"), &json!("2s"))
    );
    let long = studio
        .reads("speech.gaps", json!({ "longer_than": "3s" }))
        .unwrap();
    assert_eq!(long, json!([]), "названное важнее настроек");
    bench.chosen.lock().unwrap().media.gaps.shortens_pauses = false;
    studio.moves_the_clip(2);
    studio.until("настройки дошли", |own| {
        own.reads("speech.gaps", json!({})).unwrap() == json!([])
    });

    let guest = bench.guest("watcher", &[Right::ReadProject]);
    for query in ["speech.words", "speech.gaps"] {
        let refusal = bench.reads(guest, query, json!({})).unwrap_err();
        assert_eq!(refusal.code, RefusalCode::Forbidden, "{query}");
    }
    let status = bench.reads(guest, "speech.status", json!({})).unwrap();
    assert_eq!(status["state"], "ready");
    assert!(!status.to_string().contains("раз"), "слов в ходе дела нет");
}

/// Пропавший файл не мешает слушать остальные: о нём и так говорит библиотека.
#[test]
fn a_lost_file_is_left_out() {
    let studio = Studio::new();
    let path = studio.bench.document().media_sources()[0]
        .asset_path()
        .unwrap()
        .to_owned();
    studio.ear.state().lost.push(path.into());
    studio.has_heard(&[]);
    assert!(matches!(
        studio.bench.ended(studio.transcribes()),
        JobState::Done { .. }
    ));
    assert_eq!(studio.asked(), (1, 0));
    assert_eq!(studio.status()["material"], "nothing");
    studio.ear.state().lost.clear();
    studio.speech().files_have_changed();
    studio.until("файл вернулся", |own| own.asked() == (2, 1));
}

/// Слушать просила программа — значит, и дальше слушают по её праву. Отобрали — новое не слушают, а возвращённое право прежней просьбы не оживляет.
#[test]
fn listening_for_a_program_ends_with_its_right() {
    const RIGHTS: [Right; 3] = [Right::ReadProject, Right::ReadContent, Right::EditDirectly];
    let studio = Studio::new();
    let bench = &studio.bench;
    let program = bench.guest("listener", &RIGHTS);
    let job = bench.orders(program, TRANSCRIBE, json!({}));
    studio.until("начали", |own| own.asked() == (1, 1));
    studio.has_heard(&[("раз два", 1.0)]);
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    assert!(studio.speech().listens());

    bench.gives("listener", &[Right::ReadProject]);
    assert!(!studio.speech().listens(), "отобранное видно сразу");
    bench.gives("listener", &RIGHTS);
    studio.adds_a_clip();
    // Заказ человека доказывает, что после правки службы уже спросили.
    let stop = bench.orders(bench.owner, STOP, json!({}));
    assert!(matches!(bench.ended(stop), JobState::Done { .. }));
    assert_eq!(studio.asked().0, 1, "новое место слушать было некому");
}

/// Просьбу человека программа своим уходом или отзывом не снимает.
#[test]
fn a_persons_listening_outlives_a_programs_rights() {
    const RIGHTS: [Right; 3] = [Right::ReadProject, Right::ReadContent, Right::EditDirectly];
    let studio = Studio::new();
    let bench = &studio.bench;
    let job = studio.transcribes();
    studio.until("начали", |own| own.asked() == (1, 1));
    studio.has_heard(&[]);
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    let program = bench.guest("listener", &RIGHTS);
    let job = bench.orders(program, TRANSCRIBE, json!({}));
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    let stop = bench.orders(program, STOP, json!({}));
    assert!(matches!(bench.ended(stop), JobState::Done { .. }));
    assert!(studio.speech().listens(), "своё остановила, чужое осталось");

    bench.gives("listener", &[]);
    assert!(studio.speech().listens());
    studio.adds_a_clip();
    studio.until("человеку слушают дальше", |own| {
        own.asked().1 == 2
    });
}

/// Монтаж поправили, а служба до правки ещё не дошла. Молчание нового клипа — не пауза: о нём пока не известно ничего.
#[test]
fn gaps_are_never_told_about_a_montage_nobody_has_heard() {
    let studio = Studio::new();
    studio.has_heard(&[("раз два", 1.0), ("три пять", 5.0)]);
    let job = studio.transcribes();
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    let gaps = || studio.reads("speech.gaps", json!({}));
    assert_eq!(gaps().unwrap().as_array().unwrap().len(), 1);

    let looks = {
        let mut state = studio.ear.state();
        state.is_stuck = true;
        state.looks
    };
    studio.adds_a_clip();
    let refusal = gaps().unwrap_err();
    assert_eq!(reason(&refusal), reasons::SPEECH_NOT_HEARD);
    studio.until("служба пошла смотреть", |own| {
        own.ear.state().looks > looks
    });
    assert_eq!(reason(&gaps().unwrap_err()), reasons::SPEECH_NOT_HEARD);
    studio.ear.state().is_stuck = false;
    studio.until("расслышали и новое", |own| {
        own.reads("speech.gaps", json!({})).is_ok()
    });
}

/// У показанной ветки файла нет, а в другой его нашли под другим именем. О другой судят по её файлам: реплику, которая там звучит, за паузу не выдают.
#[test]
fn another_variant_is_judged_by_its_own_files() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let made = bench.acts(bench.owner, "variant.make", json!({ "name": "Found" }));
    let other = made.unwrap()["id"].as_u64().unwrap();
    let shows = |variant: u64| {
        let input = json!({ "variant": variant });
        bench.acts(bench.owner, "variant.choose", input).unwrap();
    };
    let lost = bench.document().media_sources()[0]
        .asset_path()
        .unwrap()
        .to_owned();
    shows(other);
    bench.person(EditorCommand::RelinkMediaSource {
        media: bench.media,
        path: "/found/voice.wav".to_owned(),
    });
    studio.has_heard(&[("раз два", 1.0), ("три пять", 5.0)]);
    shows(VariantId::MAIN.0);
    studio.ear.state().lost.push(lost.into());
    let job = studio.transcribes();
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
    let reads = |query, variant| {
        let place = protocol::Place::root(VariantId(variant));
        bench.reads_in(place, query, json!({})).unwrap()
    };
    let count = |told: Value| told.as_array().unwrap().len();
    let main = VariantId::MAIN.0;
    assert_eq!(
        (
            count(reads("speech.words", main)),
            count(reads("speech.gaps", main))
        ),
        (0, 0)
    );
    assert_eq!(count(reads("speech.words", other)), 2);
    let gaps = reads("speech.gaps", other);
    let gaps = gaps.as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{gaps:?}");
}

/// Перестать — это обо всех, кто просил раньше, и о той просьбе, до которой очередь ещё не дошла. А новая после этого — уже другая.
#[test]
fn stopping_calls_off_the_requests_still_waiting() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let first = studio.transcribes();
    studio.until("начали", |own| own.asked().0 == 1);
    let second = studio.transcribes();
    let stop = bench.orders(bench.owner, STOP, json!({}));
    assert_eq!(why(&bench.ended(first)), reasons::SPEECH_STOPPED);
    assert_eq!(why(&bench.ended(second)), reasons::SPEECH_STOPPED);
    assert!(matches!(bench.ended(stop), JobState::Done { .. }));
    assert!(!studio.speech().listens(), "слушают снова");
    assert_eq!(studio.asked().0, 1);

    let third = studio.transcribes();
    studio.until("новая просьба", |own| own.asked().0 == 2);
    studio.has_heard(&[]);
    assert!(matches!(bench.ended(third), JobState::Done { .. }));
}

/// Слушать и тут же перестать. Составили просьбы наоборот, но перестать велели последним.
#[test]
fn the_word_said_last_is_the_last_word() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let listen = bench.accepts(TRANSCRIBE, json!({}));
    let stop = bench.accepts(STOP, json!({}));
    let stop = stop.place().unwrap().jobs().next().unwrap();
    assert!(matches!(bench.ended(stop), JobState::Done { .. }));
    let listen = listen.place().unwrap().jobs().next().unwrap();
    assert_eq!(why(&bench.ended(listen)), reasons::SPEECH_STOPPED);
    assert!(!studio.speech().listens() && studio.asked().0 == 0);
}

/// Паузы спросили в тот миг, когда дослушивали последнюю реплику: текст взяли без неё, а «всё расслышано» прозвучало сразу за этим. Реплику паузой не называют.
#[test]
fn a_phrase_heard_between_two_looks_is_not_a_pause() {
    let studio = Studio::new();
    let job = studio.transcribes();
    studio.until("слушают", |own| own.asked().0 == 1);
    let path = studio.bench.document().media_sources()[0]
        .asset_path()
        .unwrap()
        .to_owned();
    let heard = |phrases: &[(&str, f64)]| {
        let phrases = phrases.iter();
        let phrases = phrases.map(|(text, start)| spoken(text, *start, 0.9));
        Transcripts::from_iter([(path.clone().into(), phrases.collect())])
    };
    let whole = heard(&[("раз", 0.0), ("два", 2.0), ("три", 4.0)]);
    {
        let (ear, speech) = (studio.ear.clone(), studio.speech().clone());
        let mut state = studio.ear.state();
        state.transcripts = heard(&[("раз", 0.0), ("три", 4.0)]);
        state.progress = Some(SpeechProgress::Working(0.9));
        state.after_look = Some(Box::new(move || {
            let mut state = ear.state();
            state.transcripts = whole;
            state.progress = Some(SpeechProgress::Ready);
            drop(state);
            // Служба должна успеть сказать, что всё известно. Спрашивают её из другого потока и вечно не ждут: читающий вправе держать память, пока не дочитает.
            let (tell, told) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                while speech.is_working() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let _ = tell.send(());
            });
            let _ = told.recv_timeout(Duration::from_millis(500));
        }));
    }
    let told = studio.reads("speech.gaps", json!({ "longer_than": "2s" }));
    match told {
        Err(refusal) => assert_eq!(reason(&refusal), reasons::SPEECH_NOT_HEARD),
        Ok(gaps) => assert_eq!(gaps, json!([]), "реплику предложили вырезать"),
    }
    assert!(matches!(studio.bench.ended(job), JobState::Done { .. }));
    let gaps = studio.reads("speech.gaps", json!({ "longer_than": "2s" }));
    assert_eq!(gaps.unwrap(), json!([]));
}

/// Диск завис над файлами прежнего проекта, и руку заменили. Очнулся он, когда новый проект уже слушают: дело давно не его, и садиться слушать ему нечего.
#[test]
fn a_late_hand_never_sits_down_to_listen() {
    let limits = ClientSettings {
        ahead_silent_seconds: 1,
        stuck_seconds: 1,
        ..ClientSettings::default()
    };
    let studio = Studio::within(limits);
    studio.brings_models();
    let bench = &studio.bench;
    studio.ear.state().is_stuck = true;
    studio.transcribes();
    studio.until("спросили диск", |own| own.ear.state().looks > 0);
    let film = bench.document();
    bench.host.open(Opened::new(film)).unwrap();
    // Диск ожил для всех, кроме того, кто уже завис.
    studio.ear.state().is_stuck_for_new = false;
    let job = studio.transcribes();
    studio.until("новый проект слушают", |own| {
        own.ear.state().sat_down == 1
    });
    let asked = studio.asked();
    studio.ear.state().is_stuck = false;
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(studio.ear.state().sat_down, 1, "сел слушать и прежний");
    assert_eq!(studio.asked(), asked, "и просит о своём");
    studio.has_heard(&[]);
    assert!(matches!(bench.ended(job), JobState::Done { .. }));
}

/// Диск задумался над файлами прежнего проекта и ответил, когда открыт уже другой. О чужих файлах никто не просит, и пропажи их здесь не помнят.
#[test]
fn a_slow_disk_brings_nothing_into_another_project() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let lost = bench.document().media_sources()[0]
        .asset_path()
        .unwrap()
        .to_owned();
    {
        let mut state = studio.ear.state();
        state.lost.push(lost.into());
        state.is_stuck = true;
    }
    studio.transcribes();
    studio.until("спросили диск", |own| own.ear.state().looks > 0);
    let empty = crate::model::project::Project::new(Default::default());
    bench.host.open(Opened::new(empty)).unwrap();
    studio.until("разговор уже о новом", |own| {
        !own.speech().listens()
    });
    let count = |own: &Studio| own.ear.state().wanted.len();
    let before = count(&studio);
    studio.ear.state().is_stuck = false;
    // Чтение просит достать готовое: служба нового проекта на это ответит, и рука прежней работы к тому мигу свободна.
    let words = studio.reads("speech.words", json!({})).unwrap();
    assert_eq!(words, json!([]));
    studio.until("за готовым нового проекта", |own| {
        count(own) > before
    });
    std::thread::sleep(Duration::from_millis(50));
    let state = studio.ear.state();
    let of_former = state.wanted[before..].iter();
    let of_former = of_former.filter(|own| own.reach == Reach::Everything || !own.files.is_empty());
    assert_eq!(of_former.count(), 0, "просят о файлах прежнего проекта");
    drop(state);
    assert!(!studio.speech().has_lost_files());
    assert!(!studio.speech().listens());
}

/// Тексты очищают, и очистка зависла на диске. Просьбу отменили — рука свободна, и следующая ждёт не дольше, чем сама того хочет.
#[test]
fn a_stuck_clearing_does_not_hold_the_hand_for_ever() {
    let studio = Studio::new();
    let bench = &studio.bench;
    let session = bench.host.session();
    studio.ear.state().writes = true;
    studio.has_heard(&[]);
    let gates = bench.engine.works.tools().media.cache.gates().clone();
    let (free, freed) = std::sync::mpsc::channel::<()>();
    let (tell, told) = std::sync::mpsc::channel();
    let clearing = std::thread::spawn(move || {
        gates.clears(&[CacheKind::Transcripts], || {
            tell.send(()).unwrap();
            let _ = freed.recv();
        });
    });
    told.recv().unwrap();
    let job = studio.transcribes();
    studio.until("слушают", |own| own.asked().0 == 1);
    session.cancel_job(bench.owner, job).unwrap();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    bench.quiet(TRANSCRIBE);

    studio.ear.state().writes = false;
    let next = studio.transcribes();
    let ended = bench.ended(next);
    assert!(matches!(ended, JobState::Done { .. }), "{ended:?}");
    assert_eq!(studio.ear.state().written, 0);
    drop(free);
    clearing.join().unwrap();
}

/// Речь услышана.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let studio = Studio::new();
    let job = studio.transcribes();
    studio.until("заказа", |studio| studio.asked().0 > 0);
    studio.has_heard(&[("раз", 0.0), ("два", 4.0)]);
    studio.bench.ended(job);
    let reads = ["speech.words", "speech.gaps", "speech.status"];
    let reads = reads.map(|query| (query, json!({})));
    let [words, gaps, status] = switching.switched(&studio.bench, reads);
    assert_eq!(words, json!([]), "{gaps} {status}");
    assert_eq!(gaps, json!({ "refused": "speech.not_heard" }));
    assert_eq!(status["state"], "idle");
}
