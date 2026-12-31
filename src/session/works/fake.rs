//! Подставные исполнители служб: окно и служба без окна проверяются с ними без сети, без ожиданий и без настоящих моделей.
use super::{
    Afresh, Choices, Chosen, DraftBook, Examine, Examined, ModelShelf, Tools, attention::Attention,
    tools::Memory,
};
use crate::{
    engine::{
        cache_care::CacheCare,
        models::fake::FakeModels,
        ports::{Kit, Workshop},
        provider::examine_until,
        shelves::{FootageLooks, Shelves},
        speech::fake::FakeSpeech,
    },
    export::ExportDesk,
    media::simulated_report,
    model::{
        ids::{MediaId, TrackId},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    session::services::media::{
        ChosenForMedia, Means, Media, NewDrawing, cache::CacheRules, fake::FakeVoices,
    },
    spoken::gaps::GapRules,
    test_support::DirectEdits as _,
};
use kernel::reasons;
use media_engine::{Gpu, Neural, error::EngineError, test_support::media};
use protocol::{Refusal, RefusalCode};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Файл с таким словом в имени читают, пока не остановят.
pub const ENDLESS: &str = "endless";

/// Настоящий файл читает по-настоящему, а о выдуманном рассказывает по его имени.
pub fn examine_by_name() -> Examine {
    Arc::new(|path, steps| {
        Examined::reading(path, || {
            // Чтение, которое не кончается, пока не велят остановиться.
            while path.as_str().contains(ENDLESS) && !steps.should_stop() {
                std::thread::sleep(Duration::from_millis(1));
            }
            if Path::new(path.as_str()).exists() {
                let still_duration = Time::from_ticks(TICKS_PER_SECOND);
                return examine_until(path, still_duration, move || steps.should_stop());
            }
            Ok(simulated_report(path))
        })
    })
}

/// Чем кончается чтение файла в проверке окна.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FileAnswer {
    /// Настоящий файл прочитан, а о выдуманном рассказано по его имени.
    #[default]
    Read,
    /// О любом рассказано по его имени, что бы в нём ни лежало.
    Named,
    Unreadable,
    /// Ответа нет, пока чтение не бросят или пока проверка не передумает.
    Silent,
}

/// Чтение файлов, которым распоряжается проверка. Копия — то же самое чтение.
#[derive(Clone, Default)]
pub struct FakeFiles(Arc<Mutex<FileAnswer>>);

impl FakeFiles {
    fn now(&self) -> FileAnswer {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn answer(&self, answer: FileAnswer) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = answer;
    }

    pub fn examine(&self) -> Examine {
        let (own, usual) = (self.clone(), examine_by_name());
        Arc::new(move |path, steps| {
            while own.now() == FileAnswer::Silent {
                if steps.should_stop() {
                    return Err(EngineError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if own.now() == FileAnswer::Unreadable {
                return Err(EngineError::Decode {
                    path: path.as_str().into(),
                    reason: "так велела проверка".into(),
                });
            }
            if own.now() == FileAnswer::Named {
                return Examined::reading(path, || Ok(simulated_report(path)));
            }
            usual(path, steps)
        })
    }
}

/// Мастерская без видеокарты: сводить звук в ней можно, а рисовать — нет.
#[derive(Default)]
pub struct NoCard {
    /// Стоит на пороге: так проверка ловит звуковую работу посередине.
    pub gate: Option<Gate>,
}

impl Workshop for NoCard {
    fn kit(&self) -> Result<Kit, Refusal> {
        Err(Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        Ok(Shelves::within("/nonexistent"))
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.kit().map(drop)
    }
}

/// Двенадцать секунд тихого прерывистого голоса.
pub fn voice() -> PathBuf {
    media(
        "works-voice.wav",
        "-f lavfi -i aevalsrc='0.02*sin(2*PI*300*t)*lt(mod(t,0.7),0.5)*lt(mod(t,8),4)':s=48000:d=12 -ac 2 -c:a pcm_f32le",
    )
}

/// Три секунды звука: двенадцати секундам монтажа их мало.
pub fn short_voice() -> PathBuf {
    media(
        "works-short.wav",
        "-f lavfi -i sine=frequency=300:duration=3:sample_rate=48000 -ac 2 -c:a pcm_f32le",
    )
}

/// Монтаж, в котором говорит этот голос, номер его файла и дорожки.
pub fn spoken_film() -> (Project, MediaId, TrackId) {
    spoken_film_from(&voice())
}

/// То же, а файл голоса ищут здесь.
pub fn spoken_film_from(voice: &Path) -> (Project, MediaId, TrackId) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND * 12)).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new("voice.wav", streams, range.end());
    let spec = spec.with_path(voice.to_str().unwrap());
    let media = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Audio, "A1");
    let clip = ClipSpec::media_stream(
        "voice",
        media,
        MediaKind::Audio,
        range,
        Time::ZERO,
        Speed::NORMAL,
    );
    project.add_clip(track, clip).unwrap();
    (project, media, track)
}

/// То же, а рядом с голосом громкая музыка: балансу есть что делать с обеими дорожками.
pub fn spoken_film_with_music() -> Project {
    let (mut project, _, _) = spoken_film();
    let song = media(
        "works-music.wav",
        "-f lavfi -i aevalsrc='0.4*sin(2*PI*220*t)+0.3*sin(2*PI*330*t)':s=48000:d=12 -ac 2 -c:a pcm_f32le",
    );
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND * 12)).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new("music.wav", streams, range.end());
    let spec = spec.with_path(song.to_str().unwrap());
    let media = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Audio, "A2");
    let clip = ClipSpec::media_stream(
        "music",
        media,
        MediaKind::Audio,
        range,
        Time::ZERO,
        Speed::NORMAL,
    );
    project.add_clip(track, clip).unwrap();
    project
}

/// Инструменты служб над этой мастерской. Моделей здесь нет, а файлы — какие назовут.
pub fn tools(workshop: Arc<dyn Workshop>, exports: &ExportDesk) -> Tools {
    let afresh = Afresh::default();
    Tools {
        workshop,
        models: ModelShelf::new(Arc::new(FakeModels::default())),
        examine: examine_by_name(),
        heard: Default::default(),
        attention: Attention::new(exports.clone()),
        drafts: DraftBook::at("/nonexistent/drafts".into()),
        media: Media::new(
            Means {
                fonts: crate::drawings::fonts_with(None),
                cache: CacheCare::of("/nonexistent".into()),
                cleaner: FakeVoices::default().cleaner(),
                ear: Arc::new(FakeSpeech::default()),
            },
            &afresh,
        ),
        afresh,
    }
}

/// Память этих инструментов: спрашивают службу над ней.
pub fn memory(tools: &Tools) -> Memory {
    tools.memory()
}

/// Настройки, каких никто не менял.
pub fn settings() -> Choices {
    Choices::of(|| Chosen {
        calm: Duration::ZERO,
        looks: FootageLooks::usual(),
        media: ChosenForMedia {
            new_drawing: NewDrawing {
                share: 0.5,
                length: Time::from_ticks(3 * TICKS_PER_SECOND),
                follows_file: true,
            },
            tables_follow_files: true,
            files_checked_every: Duration::from_millis(5),
            cache: CacheRules {
                limit: u64::MAX,
                keep_outdated: None,
                keep_unused: None,
            },
            speech_model: None,
            gaps: GapRules {
                shortens_pauses: true,
                longer_than: Time::from_ticks(TICKS_PER_SECOND),
                leave: Time::from_ticks(TICKS_PER_SECOND / 4),
                cuts_hums: true,
            },
        },
    })
}

/// Видеокарта проверок и очередь её нейросетей.
pub fn card() -> (Gpu, Neural) {
    let gpu = media_engine::test_support::gpu();
    let neural = Neural::start(gpu.clone(), || {});
    (gpu, neural.unwrap())
}

/// Ворота посреди работы: она доходит до них и стоит, пока проверка не откроет.
#[derive(Clone, Default)]
pub struct Gate(Arc<(Mutex<Passed>, Condvar)>);

#[derive(Default)]
struct Passed {
    is_reached: bool,
    is_open: bool,
}

impl Gate {
    fn change(&self, how: impl FnOnce(&mut Passed)) {
        let (passed, moved) = &*self.0;
        how(&mut passed.lock().unwrap_or_else(PoisonError::into_inner));
        moved.notify_all();
    }

    fn wait(&self, ready: impl Fn(&Passed) -> bool) {
        let (passed, moved) = &*self.0;
        let passed = passed.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = moved.wait_timeout_while(passed, PATIENCE, |passed| !ready(passed));
        let (passed, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        drop(passed);
        assert!(!waited.timed_out(), "у ворот так и не дождались");
    }

    /// Работа дошла и ждёт.
    pub fn pass(&self) {
        self.change(|passed| passed.is_reached = true);
        self.wait(|passed| passed.is_open);
    }

    pub fn wait_for_work(&self) {
        self.wait(|passed| passed.is_reached);
    }

    pub fn open(&self) {
        self.change(|passed| passed.is_open = true);
    }
}
