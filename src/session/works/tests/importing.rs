//! Файлы человека становятся материалом проекта: чем каждый станет, решает служба, и ни один не держит остальных.
use super::*;
use crate::{
    model::{
        ids::ClipId,
        media::MediaSource,
        project::{ClipSpec, GapPolicy, LinkPolicy, Speed},
        simulation::{ParticlePicture, ParticlePreset},
        time::{TICKS_PER_SECOND, TimeRange},
    },
    session::services::media::{
        fake::{CITIES, SUN},
        import::IMPORT,
    },
};
use fake::{FakeFiles, FileAnswer};
use operations::wire::ids::Numbered as _;
use std::path::Path;

/// Ряд, в котором чтением файлов распоряжается проверка.
fn bench_with(files: &FakeFiles) -> Bench {
    Bench::with(|tools| tools.examine = files.examine())
}

impl Bench {
    /// Просит ввезти файлы и отдаёт работы в порядке путей.
    fn imports(&self, input: Value) -> Vec<JobId> {
        let answer = self.acts(self.owner, IMPORT, input).unwrap();
        let jobs = answer["jobs"].as_array().unwrap().iter();
        jobs.map(|job| JobId(job.as_u64().unwrap())).collect()
    }

    fn import_one(&self, path: impl AsRef<Path>) -> JobState {
        let jobs = self.imports(json!({ "paths": [path.as_ref()] }));
        self.ended(jobs[0])
    }

    /// Что ввозят сейчас и что не вышло: имя файла, состояние и причина.
    fn under_import(&self) -> Vec<(String, String, Option<String>)> {
        let told = self.reads(self.owner, "media.imports", json!({})).unwrap();
        let files = told.as_array().unwrap().iter().map(|file| {
            let text = |value: &Value| value.as_str().map(str::to_owned);
            let path = text(&file["path"]).unwrap();
            let name = path.rsplit('/').next().unwrap().to_owned();
            let reason = text(&file["refusal"]["reason"]);
            (name, text(&file["state"]).unwrap(), reason)
        });
        files.collect()
    }
}

fn result(state: &JobState) -> &Value {
    match state {
        JobState::Done { result } => result.as_ref().unwrap(),
        other => panic!("файл не лёг: {other:?}"),
    }
}

/// Видео, рисунок и таблица одной просьбой: каждый стал тем, чем и должен, и у каждого свой шаг отмены.
#[test]
fn every_file_becomes_what_it_is() {
    let folder = TempDir::new("import-kinds");
    let own = |name: &str, content: &str| {
        let file = folder.file(name);
        std::fs::write(&file, content).unwrap();
        file
    };
    let bench = Bench::new();
    let before = bench.document();
    let voice = folder.file("voice.wav");
    std::fs::copy(fake::voice(), &voice).unwrap();
    let paths = [voice, own("sun.svg", SUN), own("cities.csv", CITIES)];
    let jobs = bench.imports(json!({ "paths": paths }));
    let states = jobs.iter().map(|job| bench.ended(*job));
    let told: Vec<_> = states.map(|state| result(&state).clone()).collect();
    let document = bench.document();
    let voice = document.media_sources().iter().last().unwrap();
    assert_eq!(voice.name(), "voice.wav");
    assert_eq!(told[0], {
        let revision = told[0]["revision"].clone();
        json!({ "media": voice.id().name(), "changed": true, "revision": revision })
    });
    assert_eq!(
        told[1]["graphic"],
        document.compounds()[0].id().name().to_string()
    );
    assert_eq!(told[2]["rows"], 2);
    for _ in 0..3 {
        bench.host.session().undo(bench.owner).unwrap();
    }
    assert!(bench.document() == before);
}

/// Один из пяти битый, один ещё читают: остальные уже в проекте, и ими можно пользоваться.
#[test]
fn neither_a_bad_nor_a_slow_file_holds_the_others() {
    let gate = Gate::default();
    let limits = ClientSettings {
        files_at_once: 2,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |tools| {
        let (usual, gate) = (examine_by_name(), gate.clone());
        tools.examine = Arc::new(move |path, steps| {
            if path.as_str().contains("slow") {
                gate.pass();
            }
            if path.as_str().contains("bad") {
                return Err(media_engine::error::EngineError::Decode {
                    path: path.as_str().into(),
                    reason: "мусор".into(),
                });
            }
            usual(path, steps)
        });
    });
    let count = bench.document().media_sources().len();
    let names = ["slow", "bad", "a", "b", "c"];
    let paths = names.map(|name| format!("/files/{name}.mp4"));
    let jobs = bench.imports(json!({ "paths": paths }));
    for ready in &jobs[2..] {
        result(&bench.ended(*ready));
    }
    assert_eq!(why(&bench.ended(jobs[1])), reasons::MEDIA_FILE_UNREADABLE);
    let document = bench.document();
    assert_eq!(document.media_sources().len(), count + 3);
    let ready = document.media_sources().iter().last().unwrap();
    let span = TimeRange::new(Time::ZERO, Time::from_ticks(1000)).unwrap();
    bench.person(EditorCommand::ConnectClip {
        spec: ClipSpec::media("a", ready.id(), span, Time::ZERO, Speed::NORMAL),
    });
    assert_eq!(
        bench.under_import(),
        [
            ("slow.mp4".to_owned(), "reading".to_owned(), None),
            (
                "bad.mp4".to_owned(),
                "failed".to_owned(),
                Some(reasons::MEDIA_FILE_UNREADABLE.to_owned())
            )
        ]
    );
    gate.open();
    result(&bench.ended(jobs[0]));
    assert_eq!(bench.document().media_sources().len(), count + 4);
}

/// О неудаче помнят, пока тот же файл не попросят снова; об отменённом не помнят вовсе.
#[test]
fn a_failure_is_remembered_until_the_file_is_asked_for_again() {
    let files = FakeFiles::default();
    let bench = bench_with(&files);
    files.answer(FileAnswer::Unreadable);
    assert_eq!(
        why(&bench.import_one("/files/film.mp4")),
        reasons::MEDIA_FILE_UNREADABLE
    );
    assert_eq!(bench.under_import()[0].1, "failed");
    files.answer(FileAnswer::Silent);
    let job = bench.imports(json!({ "paths": ["/files/film.mp4"] }))[0];
    bench.wait(job, "чтения", is_running);
    bench.until_so("рассказа о чтении", || {
        let told = bench.under_import();
        told.len() == 1 && told[0].1 == "reading"
    });
    bench.host.session().cancel_job(bench.owner, job).unwrap();
    assert_eq!(bench.ended(job), JobState::Cancelled);
    assert!(bench.under_import().is_empty());
}

/// Файл уже в проекте: второй раз он не ложится, номер назван, а в истории ничего.
#[test]
fn a_known_file_is_named_and_not_added() {
    let bench = Bench::new();
    let first = bench.import_one("/files/film.mp4");
    let (document, revision) = (bench.document(), bench.host.revision());
    let again = bench.import_one("/files/film.mp4");
    assert_eq!(result(&again)["media"], result(&first)["media"]);
    assert_eq!(result(&again)["changed"], false);
    assert!(bench.document() == document);
    assert_eq!(bench.host.revision(), revision);
}

/// Что источником не станет, названо причиной, и в проекте от него ничего.
#[test]
fn a_file_that_is_no_material_is_refused_with_a_reason() {
    let folder = TempDir::new("import-refused");
    let pipe = folder.file("pipe.mp4");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let bench = Bench::new();
    let before = bench.document();
    let template = folder.file("title.fcreatortemplate");
    let cases = [
        (template, reasons::MEDIA_IS_TEMPLATE),
        (folder.file("Book.xlsx"), reasons::TABLE_IS_WORKBOOK),
        (folder.path().to_owned(), reasons::MEDIA_NOT_A_FILE),
        // Читать её некому писать: открой её служба, поток работы остался бы здесь навсегда.
        (pipe, reasons::MEDIA_NOT_A_FILE),
    ];
    for (path, expected) in cases {
        let state = bench.import_one(&path);
        assert_eq!(why(&state), expected, "{}", path.display());
    }
    assert!(bench.document() == before);
}

fn snow(bench: &Bench) -> ClipId {
    let span = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND)).unwrap();
    let preset = ParticlePreset::find(property::Id::new("snow").unwrap()).unwrap();
    let snow = preset.simulation(bench.document().settings().frame_size());
    bench.person(EditorCommand::ConnectClip {
        spec: ClipSpec::simulation("Snow", snow, span),
    });
    let document = bench.document();
    let mut clips = document.clips_everywhere();
    clips.find(|clip| clip.simulation().is_some()).unwrap().id()
}

/// Картинка для частиц и сами частицы — один шаг. А клип тем временем убрали — не ложится и файл: просили его ради них.
#[test]
fn a_picture_for_particles_comes_with_them_or_not_at_all() {
    let files = FakeFiles::default();
    let bench = bench_with(&files);
    let cloud = snow(&bench);
    let picture = |document: &Project| {
        let clip = document.clip(cloud).unwrap();
        clip.simulation().unwrap().picture().cloned()
    };
    let before = bench.document();
    let asked = json!({ "paths": ["/files/leaf.mp4"], "for": cloud.name() });
    let job = bench.imports(asked.clone())[0];
    result(&bench.ended(job));
    let document = bench.document();
    let media = document.media_sources().iter().last().unwrap().id();
    let expected = ParticlePicture::Media(media);
    assert_eq!(picture(&document), Some(expected));
    bench.host.session().undo(bench.owner).unwrap();
    assert!(bench.document() == before, "шаг был не один");

    files.answer(FileAnswer::Silent);
    let job = bench.imports(asked)[0];
    bench.wait(job, "чтения", is_running);
    bench.person(EditorCommand::DeleteClips {
        clips: vec![cloud],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    });
    let without = bench.document();
    files.answer(FileAnswer::Read);
    assert_eq!(bench.ended(job), JobState::Outdated);
    assert!(bench.document() == without);

    let refused = |input: Value| {
        let answer = bench.acts(bench.owner, IMPORT, input);
        reason(&answer.unwrap_err()).to_owned()
    };
    let lost = json!({ "paths": ["/files/leaf.mp4"], "for": cloud.name() });
    assert_eq!(refused(lost), operations::reasons::CLIP_NOT_FOUND);
    let cloud = snow(&bench);
    let two = json!({ "paths": ["/a.mp4", "/b.mp4"], "for": cloud.name() });
    assert_eq!(refused(two), reasons::MEDIA_ONE_PICTURE);
    let drawing = json!({ "paths": ["/files/sun.svg"], "for": cloud.name() });
    let state = bench.ended(bench.imports(drawing)[0]);
    assert_eq!(why(&state), reasons::MEDIA_NOT_A_PICTURE);
}

/// Просили медленную картинку, потом другую. Победила последняя, а поздний ответ прежней остался источником. То же, если за это время картинку выбрали рукой.
#[test]
fn the_last_wish_about_a_picture_wins() {
    let files = FakeFiles::default();
    // Читают разом: иначе второй файл ждал бы первого, и поздних ответов не бывало бы.
    let limits = ClientSettings {
        files_at_once: 3,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |tools| tools.examine = files.examine());
    let cloud = snow(&bench);
    let picture = || {
        let document = bench.document();
        let clip = document.clip(cloud).unwrap();
        clip.simulation().unwrap().picture().cloned()
    };
    let media = |name: &str| {
        let document = bench.document();
        let mut sources = document.media_sources().iter();
        sources.find(|own| own.name() == name).map(MediaSource::id)
    };
    let asks = |path: &str| bench.imports(json!({ "paths": [path], "for": cloud.name() }))[0];
    files.hold(Some("slow"));
    let slow = asks("/files/slow.mp4");
    bench.wait(slow, "чтения", is_running);
    let told = bench.ended(asks("/files/fast.mp4"));
    assert_eq!(result(&told)["for"], json!(cloud.name()));
    let chosen = Some(ParticlePicture::Media(media("fast.mp4").unwrap()));
    assert_eq!(picture(), chosen);
    files.hold(None);
    let told = bench.ended(slow);
    assert!(
        result(&told)["for"].is_null(),
        "картинка ему уже не досталась"
    );
    assert!(media("slow.mp4").is_some(), "файл в проекте всё равно есть");
    assert_eq!(picture(), chosen);

    files.hold(Some("late"));
    let late = asks("/files/late.mp4");
    bench.wait(late, "чтения", is_running);
    let by_hand = media("slow.mp4").unwrap();
    bench.person(EditorCommand::EditParticles {
        clip: cloud,
        edit: crate::editor::ParticlesEdit::Media(by_hand),
    });
    files.hold(None);
    result(&bench.ended(late));
    assert!(media("late.mp4").is_some());
    assert_eq!(picture(), Some(ParticlePicture::Media(by_hand)));
}

/// Две картинки попросили одну за другой, а составили просьбы наоборот. Последней остаётся та, о которой попросили последней.
#[test]
fn the_last_wish_is_the_one_asked_last() {
    let files = FakeFiles::default();
    let limits = ClientSettings {
        files_at_once: 3,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |tools| tools.examine = files.examine());
    let cloud = snow(&bench);
    files.answer(FileAnswer::Silent);
    let asks = |path: &str| {
        let input = json!({ "paths": [path], "for": cloud.name(), "variant": VariantId::MAIN });
        bench.accepts(IMPORT, input)
    };
    let (first, second) = (asks("/files/first.mp4"), asks("/files/second.mp4"));
    let late = second.place().unwrap().jobs().next().unwrap();
    let early = first.place().unwrap().jobs().next().unwrap();
    files.answer(FileAnswer::Named);
    result(&bench.ended(late));
    result(&bench.ended(early));
    let document = bench.document();
    let clip = document.clip(cloud).unwrap();
    let Some(ParticlePicture::Media(media)) = clip.simulation().unwrap().picture() else {
        panic!("картинки нет вовсе");
    };
    let picture = document.media_source(*media).unwrap();
    assert_eq!(picture.name(), "second.mp4");
}

/// Вторую просьбу приняли, а составить ещё не успели, и первая тем временем уже дала клипу картинку. Это не выбор человека: победить обязана вторая. А выбранное рукой она не
/// трогает.
#[test]
fn a_picture_given_by_a_former_wish_is_not_a_choice_of_the_person() {
    for by_hand in [false, true] {
        let files = FakeFiles::default();
        let bench = bench_with(&files);
        let cloud = snow(&bench);
        files.answer(FileAnswer::Named);
        let asks = |path: &str| {
            let input = json!({ "paths": [path], "for": cloud.name(), "variant": VariantId::MAIN });
            bench.accepts(IMPORT, input)
        };
        let (first, second) = (asks("/files/first.mp4"), asks("/files/second.mp4"));
        let job = |asked: kernel::Placing| asked.place().unwrap().jobs().next().unwrap();
        result(&bench.ended(job(first)));
        if by_hand {
            result(&bench.ended(bench.imports(json!({ "paths": ["/files/own.mp4"] }))[0]));
            let own = bench.document().media_sources().iter().last().unwrap().id();
            let edit = crate::editor::ParticlesEdit::Media(own);
            bench.person(EditorCommand::EditParticles { clip: cloud, edit });
        }
        let picture = |document: &Project| {
            let clip = document.clip(cloud).unwrap();
            clip.simulation().unwrap().picture().cloned()
        };
        let chosen = picture(&bench.document());
        result(&bench.ended(job(second)));
        let document = bench.document();
        let shown = picture(&document);
        if by_hand {
            assert_eq!(shown, chosen);
        } else {
            let Some(ParticlePicture::Media(media)) = shown else {
                panic!("картинки нет вовсе");
            };
            assert_eq!(document.media_source(media).unwrap().name(), "second.mp4");
        }
    }
}

/// Картинку А частицам дал ввоз, потом человек взял другую, попросил ввезти третью и, не дождавшись её, вернулся к А. Последним решил он: третья остаётся источником. Что А когда-то дала служба,
/// ничего не меняет.
#[test]
fn a_picture_chosen_again_by_hand_is_not_taken_for_the_given_one() {
    let files = FakeFiles::default();
    let bench = bench_with(&files);
    let cloud = snow(&bench);
    files.answer(FileAnswer::Named);
    let asks = |path: &str| bench.imports(json!({ "paths": [path], "for": cloud.name() }))[0];
    let given = media_of(&bench.ended(asks("/files/given.mp4")));
    let other = media_of(&bench.import_one("/files/other.mp4"));
    let picks = |media| {
        let edit = crate::editor::ParticlesEdit::Media(media);
        bench.person(EditorCommand::EditParticles { clip: cloud, edit });
    };
    picks(other);
    files.answer(FileAnswer::Silent);
    let late = asks("/files/late.mp4");
    bench.wait(late, "чтения", is_running);
    picks(given);
    let before = bench.document();
    files.answer(FileAnswer::Named);
    let end = bench.ended(late);
    assert!(result(&end)["for"].is_null(), "{end:?}");
    let document = bench.document();
    let clip = document.clip(cloud).unwrap();
    let shown = clip.simulation().unwrap().picture();
    assert_eq!(shown, Some(&ParticlePicture::Media(given)));
    assert_eq!(
        document.media_sources().len(),
        before.media_sources().len() + 1
    );
}

fn media_of(end: &JobState) -> MediaId {
    let name = result(end)["media"].as_str().unwrap().parse().unwrap();
    MediaId::of_name(&name).unwrap()
}

/// Пока файл читали, ушли в другую ветку или открыли другой проект. Файл ложится туда, где о нём просили, а в чужой проект не ложится.
#[test]
fn a_file_lands_where_it_was_asked_for() {
    let files = FakeFiles::default();
    let bench = bench_with(&files);
    let made = json!({ "name": "Try", "parent": 1 });
    let made = bench.acts(bench.owner, "variant.make", made).unwrap();
    let other = VariantId(made["id"].as_u64().unwrap());
    let names = |document: &Project| -> Vec<String> {
        let sources = document.media_sources().iter();
        sources.map(|own| own.name().to_owned()).collect()
    };
    files.answer(FileAnswer::Silent);
    let input = json!({ "paths": ["/files/late.mp4"], "variant": other.0 });
    let job = bench.imports(input)[0];
    bench.wait(job, "чтения", is_running);
    let before = bench.document();
    files.answer(FileAnswer::Read);
    result(&bench.ended(job));
    assert!(bench.document() == before);
    let project = bench.host.project_turn();
    let landed = bench.host.frozen(project, other).unwrap().document;
    assert!(names(&landed).contains(&"late.mp4".to_owned()));

    files.answer(FileAnswer::Silent);
    let job = bench.imports(json!({ "paths": ["/files/former.mp4"] }))[0];
    bench.wait(job, "чтения", is_running);
    let new = Project::new(Default::default());
    bench.host.open(Opened::new(new)).unwrap();
    files.answer(FileAnswer::Read);
    bench.until_so("тишины", || {
        bench.host.session().job(bench.owner, job).is_err() || bench.job(job).state.is_over()
    });
    assert!(names(&bench.document()).is_empty());
    assert!(bench.under_import().is_empty());
}

/// Файл читают.
pub(super) fn forgets_the_former_project(switching: &mut switching::Switching) {
    let files = FakeFiles::default();
    let bench = bench_with(&files);
    files.answer(FileAnswer::Silent);
    let job = bench.imports(json!({ "paths": ["/files/leaf.mp4"] }))[0];
    bench.wait(job, "чтения", is_running);
    let [under] = switching.switched(&bench, [("media.imports", json!({}))]);
    assert_eq!(under, json!([]));
}
