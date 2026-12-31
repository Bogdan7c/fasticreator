//! Подставные исполнители служб: окно и служба без окна проверяются с ними без сети, без ожиданий и без настоящих моделей.
use super::{
    Choices, Chosen, DraftBook, Examine, Examined, ModelShelf, Tools, attention::Attention,
};
use crate::{
    cache_making::fake::FakeMaker,
    effect_trial::{Judge, fake::FakeJudge},
    engine::{
        ahead::{KnownFrames, KnownProxies},
        models::fake::FakeModels,
        ports::{Kit, Workshop},
        provider::examine_until,
        shelves::{FootageLooks, Shelves},
    },
    export::ExportDesk,
    media::simulated_report,
    model::{
        ids::{ClipId, MediaId, TrackId},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    session::services::ahead::{Ahead, Judging, Makers, Making},
    test_support::DirectEdits as _,
    workspace::{ProxySettings, RenderCacheSettings},
};
use kernel::reasons;
use media_engine::{Gpu, Neural, test_support::media};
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

/// Плёнки кеша «пишет» этот исполнитель: события придумывает проверка.
pub fn making(maker: &FakeMaker) -> Making {
    let maker = maker.clone();
    Arc::new(move |task, minder, say| maker.make(task, minder, say))
}

/// Подставные исполнители служб, которые готовят впрок: любой эффект исправен, а помощник кеша справляется сразу.
pub fn makers() -> Makers {
    Makers {
        judging: judging(&FakeJudge::passing()),
        making: making(&FakeMaker::obedient()),
    }
}

/// Эффекты пробует этот судья.
pub fn judging<Own: Judge + Clone + 'static>(judge: &Own) -> Judging {
    let judge = judge.clone();
    Arc::new(move |_| Ok(Box::new(judge.clone())))
}

/// То же, а поверх голоса титр: на звуковой клип эффекта картинки не положить.
pub fn titled_film() -> (Project, ClipId) {
    let (mut project, _, _) = spoken_film();
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND)).unwrap();
    let title = ClipSpec::text("Гость", "Гость", range);
    let clip = project.add_clip(track, title).unwrap();
    (project, clip)
}

/// Инструменты служб над этой мастерской. Моделей здесь нет, файлы — какие назовут, а любой эффект исправен.
pub fn tools(workshop: Arc<dyn Workshop>, exports: &ExportDesk) -> Tools {
    let attention = Attention::new(exports.clone());
    Tools {
        ahead: Ahead::new(
            makers(),
            (KnownProxies::absent(), KnownFrames::absent()),
            &attention,
        ),
        workshop,
        models: ModelShelf::new(Arc::new(FakeModels::default())),
        examine: examine_by_name(),
        heard: Default::default(),
        attention,
        drafts: DraftBook::at("/nonexistent/drafts".into()),
        afresh: Default::default(),
    }
}

/// Настройки, каких никто не менял.
pub fn settings() -> Choices {
    Choices::of(|| Chosen {
        calm: Duration::ZERO,
        looks: FootageLooks::usual(),
        proxies: ProxySettings::default().rules(),
        ahead: RenderCacheSettings::default().rules(),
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
