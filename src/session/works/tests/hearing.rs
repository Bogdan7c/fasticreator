//! Звук файлов и инструментов: никто не просит, а услышанное есть. Второй раз не слушают, а неудача не повторяется.
use super::*;
use crate::{
    model::{
        ear::SoundKey,
        media::{MediaContentKey, MediaKind, MediaSourceSpec, MediaStreams},
    },
    session::services::media::{fake::film_that_listens, hear::HEAR},
    session::works::{attention::SoundsSought, fake::ENDLESS},
    test_support::DirectEdits as _,
};
use protocol::ServerMessage;

impl Bench {
    fn listenings(&self) -> Vec<Job> {
        self.jobs_of(HEAR)
    }

    /// Все работы этой службы, какие ядро помнит.
    pub(super) fn jobs_of(&self, kind: &str) -> Vec<Job> {
        let session = self.host.session();
        let asked = session.handle(self.owner, RequestId(0), Request::Situation);
        let ServerMessage::Situation { situation, .. } = asked else {
            panic!("ждали положения дел: {asked:?}");
        };
        let jobs = situation.jobs.into_iter();
        jobs.filter(|job| job.kind == kind).collect()
    }

    pub(super) fn until_so(&self, what: &str, is_so: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn known(&self) -> Knowledge {
        self.host.session().view(self.owner).unwrap().knowledge
    }

    /// Чего движения этого монтажа ещё не слышали.
    fn unheard(&self) -> Vec<SoundKey> {
        let known = self.known();
        known.hear(&self.document()).unheard_sounds(&known)
    }

    /// Окно показывает волны этих файлов.
    fn shows(&self, waves: &[MediaContentKey]) {
        let sought = SoundsSought {
            waves: waves.to_vec(),
            ..Default::default()
        };
        self.engine.attention().seeks_sounds(&Arc::new(sought));
    }

    fn is_drawn(&self, sound: impl Into<SoundKey>) -> bool {
        let hearing = self.engine.heard().in_project(self.project());
        hearing.wave(sound).is_some()
    }

    fn project(&self) -> kernel::ProjectTurn {
        self.host.everywhere().project
    }

    /// Правки, до которых звуку нет дела. Служба успевает спросить себя после каждой.
    fn edits_aside(&self) {
        for number in 1..=20 {
            let at = Time::from_ticks(crate::model::time::TICKS_PER_SECOND * number);
            self.person(EditorCommand::AddMarker { at });
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Показывает волну этого файла и отвечает, до чего она достаёт.
pub(super) fn shown_wave(bench: &Bench, file: MediaContentKey) -> f32 {
    bench.shows(&[file]);
    bench.until_so("волны", || bench.is_drawn(file));
    let hearing = bench.engine.heard().in_project(bench.project());
    let wave = hearing.wave(file).unwrap();
    let peaks = wave.peaks().iter().map(|peak| peak.max());
    peaks.fold(0.0, f32::max)
}

/// Файл библиотеки: этот монтаж его не играет.
fn with_file(project: &mut Project, path: &str) -> MediaContentKey {
    let streams = MediaStreams::only(MediaKind::Audio);
    let minute = Time::from_ticks(60 * crate::model::time::TICKS_PER_SECOND);
    let spec = MediaSourceSpec::new(path, streams, minute).with_path(path);
    let media = project.add_source(spec).unwrap();
    project.media_source(media).unwrap().content_key()
}

/// Окна нет, и никто не просил, а движения слышат и файл, и инструмент. Правят дальше — второй раз не слушают. Правкой услышанное не становится.
#[test]
fn what_moves_to_a_sound_hears_it_by_itself() {
    let bench = Bench::new();
    bench.host.open(Opened::new(film_that_listens())).unwrap();
    let revision = bench.host.revision();
    bench.until_so("голоса и барабана", || {
        bench.unheard().is_empty() && bench.listenings().iter().all(|job| job.state.is_over())
    });
    let done = bench.listenings();
    assert_eq!(done.len(), 2, "{done:?}");
    assert!(
        done.iter()
            .all(|job| matches!(job.state, JobState::Done { .. })),
        "{done:?}"
    );
    assert_eq!(bench.host.revision(), revision, "услышанное — не правка");
    let document = bench.document();
    let file = document.media_sources()[0].content_key();
    assert!(bench.known().heard().knows(file));
    assert!(!bench.is_drawn(file), "волну рисовать некому");
    // Волна инструмента вышла вместе с частотами: слушают его один раз.
    let clips = document.clips_everywhere();
    let mut played = clips.filter_map(|clip| document.played_key(clip));
    assert!(bench.is_drawn(played.next().unwrap()));
    bench.edits_aside();
    assert_eq!(bench.listenings().len(), 2);
}

/// Файл не прочитался: это ответ, а не вечный вопрос. Движения под него стоят, а спрашивать снова незачем.
#[test]
fn a_spoiled_file_is_heard_once() {
    let folder = TempDir::new("spoiled-sound");
    let spoiled = folder.file("spoiled.wav");
    std::fs::write(&spoiled, b"not a sound").unwrap();
    let mut film = film_that_listens();
    let voice = film.media_sources()[0].id();
    let path = spoiled.to_str().unwrap().to_owned();
    film = document::editor::Rehearsal::of(
        &film,
        crate::model::project::Place::MAIN,
        vec![EditorCommand::RelinkMediaSource { media: voice, path }],
        &Knowledge::default(),
    )
    .into_document();
    let bench = Bench::new();
    bench.host.open(Opened::new(film)).unwrap();
    let file = bench.document().media_sources()[0].content_key();
    bench.shows(&[file]);
    bench.until_so("трёх ответов", || {
        let jobs = bench.listenings();
        jobs.len() == 3 && jobs.iter().all(|job| job.state.is_over())
    });
    assert!(
        bench.known().heard().knows(file),
        "«не расслышали» — тоже ответ"
    );
    assert!(!bench.is_drawn(file));
    let told: Vec<_> = bench.listenings();
    assert!(
        told.iter()
            .all(|job| !format!("{job:?}").contains("spoiled")),
        "{told:?}"
    );
    bench.edits_aside();
    assert_eq!(bench.listenings().len(), 3);
}

/// Карточку прокрутили мимо, пока её файл слушали: его бросают, а берутся за ту, что на экране. Вернулись — слушают снова, и отказом это не считается.
#[test]
fn a_card_scrolled_away_gives_way() {
    let mut project = Project::new(Default::default());
    let long = with_file(&mut project, &format!("/nonexistent/{ENDLESS}.wav"));
    let short = with_file(&mut project, "/nonexistent/song.wav");
    let bench = Bench::new();
    bench.host.open(Opened::new(project)).unwrap();
    bench.shows(&[long, short]);
    let running = |jobs: &[Job]| jobs.iter().filter(|job| is_running(&job.state)).count();
    bench.until_so("первого файла", || {
        running(&bench.listenings()) == 1
    });
    assert_eq!(
        bench.listenings().len(),
        1,
        "рука одна, и очереди за ней нет"
    );
    bench.shows(&[short]);
    bench.until_so("второго файла", || bench.is_drawn(short));
    // По номеру, а не по месту: незаконченные стоят в списке первыми, а волна появляется раньше, чем кончится работа о ней.
    let jobs = bench.listenings().into_iter();
    let first = jobs.min_by_key(|job| job.id).unwrap();
    assert_eq!(first.state, JobState::Cancelled);
    bench.shows(&[long, short]);
    // Работа о втором файле могла ещё и не кончиться: идущей считалась бы она.
    bench.until_so("возвращения", || {
        let jobs = bench.listenings();
        jobs.len() == 3 && running(&jobs) == 1
    });
    bench.shows(&[]);
    bench.until_so("тишины", || running(&bench.listenings()) == 0);
}

/// Услышанное в прежнем проекте к новому не относится: номера файлов в нём те же, а сами файлы другие.
#[test]
fn another_project_hears_its_own_files() {
    let bench = Bench::new();
    let film = || {
        let mut project = Project::new(Default::default());
        let file = with_file(&mut project, "/nonexistent/song.wav");
        (project, file)
    };
    let (project, file) = film();
    bench.host.open(Opened::new(project)).unwrap();
    bench.shows(&[file]);
    bench.until_so("волны", || bench.is_drawn(file));
    let (project, same) = film();
    assert_eq!(same, file, "номера у проектов совпадают");
    bench.host.open(Opened::new(project)).unwrap();
    bench.until_so("волны нового", || bench.is_drawn(file));
    assert_eq!(bench.listenings().len(), 2);
}

/// Программа просит послушать сама: номер предмета и «вышло» — вот и весь ответ. У немого файла и у клипа без инструмента слушать нечего.
#[test]
fn a_program_may_ask_to_listen() {
    let bench = Bench::new();
    bench.host.open(Opened::new(film_that_listens())).unwrap();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::ReadContent]);
    let document = bench.document();
    let file = document.media_sources()[0].id();
    let name = format!("media:{}", file.value());
    let job = bench.orders(guest, HEAR, json!({ "sound": { "media": name } }));
    let JobState::Done { result } = bench.ended(job) else {
        panic!("не послушали");
    };
    let told = result.unwrap();
    assert_eq!(
        (&told["media"], &told["heard"]),
        (&json!(name), &json!(true))
    );

    let shape = document
        .clips_everywhere()
        .find(|clip| clip.media_source().is_none() && clip.performance().is_none());
    let shape = format!("clip:{}", shape.unwrap().id().value());
    let refused = bench.acts(guest, HEAR, json!({ "sound": { "clip": shape } }));
    assert_eq!(reason(&refused.unwrap_err()), reasons::SOUND_SILENT);
    let blind = bench.guest("blind", &[Right::ReadProject]);
    let refused = bench.acts(blind, HEAR, json!({ "sound": { "media": name } }));
    assert_eq!(refused.unwrap_err().missing_right, Some(Right::ReadContent));
}
