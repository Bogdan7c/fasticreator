//! Подставное для служб о файлах и звуке: окно и ряд проверяются с ними без настоящих записей.
use super::{
    cache::CacheShelf,
    captions::CaptionsInput,
    clean_voices::{Cleaner, NotCleaned},
    hear::{Ears, HearInput, path_of},
    import::MediaImportInput,
    speech::Speech,
    unfinished::{FindInput, FoundVoice, ShownVoice},
    voice::VoiceInput,
};
use crate::{
    drawings::{ReadDrawing, fonts_with},
    editor::{CompoundEdit, EditorCommand, ParticlesEdit},
    engine::{
        cache_care::{CacheCare, CacheKind},
        models::fake::FakeModels,
        speech::fake::FakeSpeech,
    },
    media::simulated_waveform,
    model::{
        ear::SoundSpectrum,
        knowledge::Knowledge,
        media::{MediaKind, MediaSource, MediaSourceSpec, MediaStreams},
        per_row::Whereabouts,
        project::{CellEdit, Place, Project, SequenceId, TableEdit},
        settings::ProjectSettings,
        shape::{ShapeEdit, ShapeKnob},
        sound_care::VoiceCare,
        table::{TableFile, TableSpec},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    session::works::{
        DraftBook, ModelShelf,
        fake::{self, ENDLESS, spoken_film},
        proof::{Stage, Trial, midst::Files},
        proof_kinds as kinds,
        tools::Tools,
    },
    test_support::{DirectEdits as _, TempDir, performed},
};
use document::editor::Rehearsal;
use media_engine::{
    error::EngineError,
    recording::{leave_restored, leave_unfinished, look_for_unfinished, sign_of},
    transcript::SpeechProgress,
};
use model_store::Presence;
use operations::wire::ids::Numbered as _;
use property::KnobValue;
use protocol::{Value, VariantId};
use serde_json::json;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Настоящий файл слушают по-настоящему, а выдуманный звучит так, как велит его имя.
pub(super) fn ears_by_name() -> Ears {
    Ears {
        draw: |source, watch| {
            if is_real(source) {
                return (Ears::REAL.draw)(source, watch);
            }
            let path = source.asset_path().unwrap_or_default();
            // Такой файл не кончается, пока не велят остановиться.
            while path.contains(ENDLESS) {
                if watch(Time::ZERO) {
                    return Err(EngineError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let range = TimeRange::new(Time::ZERO, source.duration()).map_err(|error| {
                EngineError::InvalidRequest(format!("у файла нет длины: {error:?}"))
            })?;
            Ok(simulated_waveform(path, range))
        },
        spectrum: |source, watch| {
            if is_real(source) {
                (Ears::REAL.spectrum)(source, watch)
            } else {
                Ok(Arc::new(Silence))
            }
        },
    }
}

/// Есть ли такой файл на диске.
fn is_real(source: &MediaSource) -> bool {
    path_of(source).is_ok_and(Path::exists)
}

/// В выдуманном файле частот нет.
#[derive(Debug)]
struct Silence;

impl SoundSpectrum for Silence {
    fn steps_per_second(&self) -> u32 {
        1
    }

    fn power_between(&self, _: f32, _: f32) -> Vec<f32> {
        Vec::new()
    }
}

/// Голос, барабан и две фигуры: одна прыгает под голос, другая — под барабан.
pub fn film_that_listens() -> Project {
    let (spoken, _, voice) = spoken_film();
    let voice = protocol::ObjectId::Track(voice.value()).to_string();
    let drum = json!([{"op": "instrument.place", "input": {"new": {
        "name": "Барабан", "sound": {"name": "drum"}, "values": {"decay": 0.2},
        "timeline": {"start": "0s", "end": "4s"},
        "plays": {"notes": {"length": "1s", "repeats": "round", "notes": [
            {"from": "0.5s", "to": "0.6s", "pitch": 33}]}}}}}]);
    let film = performed(&spoken, drum).document;
    let drums = film.tracks().iter().find(|track| {
        let mut clips = track.clips().iter();
        clips.any(|clip| clip.performance().is_some())
    });
    let drums = protocol::ObjectId::Track(drums.unwrap().id().value()).to_string();
    let jumps = |name: &str, track: &str| {
        json!([
            {"op": "clip.connect", "as": "shape", "input": {"new": {
                "name": name, "content": {"shape": {"kind": "ellipse"}},
                "timeline": {"start": "0s", "end": "4s"}}}},
            {"op": "motion.add", "input": {"clip": {"$created": "shape"}, "motion": {"cycle": {
                "kind": "pulse", "unit": "whole", "strength": 100, "period": "1s",
                "ear": {"track": track, "low": 20, "high": 150, "hears": "loudness", "quiet": 10, "fade": "0.3s"}}}}},
        ])
    };
    let film = performed(&film, jumps("Под голос", &voice)).document;
    performed(&film, jumps("Под барабан", &drums)).document
}

/// Чего нет ни в одном из этих монтажей.
const USUAL_LACKS: [&[&str]; 6] = [
    kinds::PICTURE,
    kinds::BESIDE_THE_FILM,
    kinds::SWAPPED_FILE,
    kinds::DRESSED_CLIPS,
    kinds::SPEECH,
    &[kinds::ANSWERS],
];

/// То же, но `present` здесь есть, а `more` нет.
fn lacks(present: &[&str], more: &[&'static str]) -> Vec<&'static str> {
    let usual = USUAL_LACKS.concat().into_iter();
    let usual = usual.filter(|kind| !present.contains(kind));
    usual.chain(more.iter().copied()).collect()
}

/// Просят послушать барабан: от документа такой звук зависит весь, а от файла — только его содержимое.
pub fn trial_of_hearing() -> Trial {
    let film = film_that_listens();
    let mut clips = film.clips_everywhere();
    let drum = clips
        .find(|clip| clip.performance().is_some())
        .unwrap()
        .id();
    drop(clips);
    // Чем и как играют, сведено в одну примету звука: `Project::played_key`.
    let more = [
        "instruments/state",
        "music/meters/from_bar",
        "music/tempos/from_beat",
        "patterns/parts/notes/expression",
    ];
    let lacks = lacks(&["tracks/clips/motions"], &more);
    let trial = Stage::of(film, json!(HearInput::of_clip(drum)), [&*lacks]);
    trial.reading(Files::OfTheFilm).beyond_key(
        "round",
        "рисунок повторяется, и на слух один круг от другого не отличить: расслышанное в одном годится и для другого",
    )
}

/// Монтаж с рисунком и таблицей из этих файлов, и больше в нём ничего.
pub fn film_with_pages(drawing: &Path, table: &Path) -> Project {
    with_pages(Project::new(ProjectSettings::default()), drawing, table)
}

/// Тот же монтаж, а в нём ещё рисунок и таблица из этих файлов.
pub fn with_pages(mut film: Project, drawing: &Path, table: &Path) -> Project {
    let read = ReadDrawing::read(drawing, SUN.as_bytes(), &fonts_with(None)).unwrap();
    let frame = film.settings().frame_size();
    let table = TableSpec {
        name: "cities.csv".to_owned(),
        sheet: sheets::read_file(CITIES.as_bytes()).unwrap().sheet,
        file: Some(TableFile {
            path: table.to_string_lossy().into_owned(),
            is_followed: true,
        }),
        mark: None,
    };
    let commands = [
        EditorCommand::Compound(CompoundEdit::AddDrawing {
            drawing: Box::new(read.fitted(frame, 0.5)),
            length: Time::from_ticks(TICKS_PER_SECOND),
        }),
        EditorCommand::EditTable(TableEdit::Add(table)),
    ];
    for command in commands {
        film =
            Rehearsal::of(&film, Place::MAIN, vec![command], &Knowledge::default()).into_document();
    }
    film
}

/// Круг на белом листе и таблица из двух городов.
pub const SUN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
    <circle id="Sun" cx="150" cy="30" r="15" fill="#ff7a3d"/></svg>"##;
pub const CITIES: &str = "City;People\nKyiv;2 950 000\nLviv;717 000\n";

/// Главный монтаж здесь пуст, а клипы есть только внутри графики, и это простые фигуры.
fn lacks_of_pages() -> Vec<String> {
    let inside = [
        "chart",
        "ends",
        "frame",
        "looks",
        "markers",
        "outside",
        "template",
        "transitions",
        "tracks/balance",
        "tracks/clips/voice_cleaning",
        "tracks/clips/voice_evenness",
        "tracks/ducking_db",
        "tracks/role",
        "tracks/solo",
        "tracks/volume_db",
    ];
    let usual = lacks(&["compounds", "tables"], kinds::NOTES);
    let (of_tracks, around): (Vec<_>, Vec<_>) = usual
        .into_iter()
        .partition(|kind| kind.starts_with("tracks/"));
    let inside = inside.into_iter().chain(of_tracks);
    let around = around
        .into_iter()
        .filter(|kind| !kind.starts_with("sources/"));
    inside
        .map(|kind| format!("compounds/{kind}"))
        .chain(around.map(str::to_owned))
        .chain(["sources".to_owned(), "tracks".to_owned()])
        .collect()
}

/// Те же вещи, а файлы у них уже другие: прочитай их служба, документ бы изменился.
fn trial_of_pages(input: impl FnOnce(&Project, &Path) -> Value) -> Trial {
    let folder = TempDir::new("pages-trial");
    let (drawing, table) = (folder.file("sun.svg"), folder.file("cities.csv"));
    std::fs::write(&drawing, SUN.replace("ff7a3d", "0000ff")).unwrap();
    std::fs::write(&table, "City;People\nOdesa;1 010 000\n").unwrap();
    let film = film_with_pages(&drawing, &table);
    let input = input(&film, folder.path());
    let lacks = lacks_of_pages();
    let lacks: Vec<_> = lacks.iter().map(String::as_str).collect();
    let mut trial = Stage::of(film, input, [&*lacks]);
    if let Trial::On(stage) = &mut trial {
        let every = Duration::from_secs(3600);
        stage.settings.media.files_checked_every = every;
        let pages = &stage.tools.media.memory.pages;
        // Держит их сама проверка: вариация с другим путём иначе забыла бы приметы прежнего файла.
        pages.follow("trial", [drawing, table].into(), every);
        // Дальше смотреть незачем: приметы известны, и служба знает, чего просить.
        pages.look_now();
    }
    trial.within(folder)
}

/// Ввезти файл из этой папки.
fn trial_of_import(file: &str) -> Trial {
    trial_of_pages(|_, folder| {
        let path = folder.join(file).to_string_lossy().into_owned();
        json!({ "paths": [path] })
    })
}

pub fn trial_of_drawing_import() -> Trial {
    trial_of_import("sun.svg").only_adds("графика всегда новая")
}

pub fn trial_of_table_import() -> Trial {
    trial_of_import("cities.csv").only_adds("таблица всегда новая")
}

/// Цвет в файле сменили, и человек тем временем перекрасил ту же фигуру.
pub fn trial_of_drawing_refresh() -> Trial {
    let mut by_hand = None;
    let trial = trial_of_pages(|film, _| {
        let (graphic, _) = film.drawings().next().unwrap();
        let place = Place::of(SequenceId::Compound(graphic.id()));
        let inside = film.opened_at(place.sequence).unwrap();
        let shape = inside.tracks()[0].clips()[0].id();
        let green = KnobValue::Color([0.0, 1.0, 0.0, 1.0]);
        let edit = ShapeEdit::Values([(ShapeKnob::FillColor.id(), green)].into());
        by_hand = Some((place, EditorCommand::EditClipShape { clip: shape, edit }));
        json!({ "graphic": graphic.id().name() })
    });
    let trial = trial.by_hand(by_hand);
    let trial = trial.beyond_hand("drawing/print", "примета файла, каким его прочли");
    trial.beyond_hand(
        "origin/values/fill_color/color",
        "каким цвет пришёл из файла: по нему и узнают перекрашенное рукой",
    )
}

/// Таблица идёт за файлом, и ячейки её рукой не правят, пока не велят больше за ним не следить.
pub fn trial_of_table_refresh() -> Trial {
    let mut by_hand = None;
    let trial = trial_of_pages(|film, _| {
        let own = film.tables().iter().next().unwrap();
        let table = own.id();
        let mut file = own.file().unwrap().clone();
        file.is_followed = false;
        let write = CellEdit::Write {
            row: 0,
            column: 0,
            text: "Poltava".to_owned(),
        };
        let edits = [
            TableEdit::SetFile {
                table,
                file: Some(file),
            },
            TableEdit::Cells { table, edit: write },
        ];
        let edits = edits.map(EditorCommand::EditTable).into();
        by_hand = Some((Place::MAIN, EditorCommand::Group(edits)));
        json!({ "table": table.name() })
    });
    trial.by_hand(by_hand)
}

/// Папка, где лежит незаконченная запись, и просьба о ней.
fn trial_of_cut_off(input: impl FnOnce(&Path, &FoundVoice) -> Value) -> Trial {
    let folder = TempDir::new("cut-off-trial");
    let recordings = folder.file("Voice recordings");
    let file = leave_unfinished(&recordings, 1);
    let found = look_for_unfinished(&recordings).unwrap().found;
    let input = input(&recordings, &FoundVoice::of(&found[0]));
    Stage::beside(input, |_| ())
        .reading(Files::These(vec![file]))
        .within(folder)
}

pub fn trial_of_find() -> Trial {
    trial_of_cut_off(|folder, _| json!(FindInput::of(vec![folder.to_string_lossy().into_owned()])))
}

pub fn trial_of_restore() -> Trial {
    let trial = trial_of_cut_off(|_, found| json!(ShownVoice::of(found.clone())));
    trial.may_stop_halfway(
        "заголовок уже верный, а имя прежнее: такую запись найдут снова, и в ней всё цело",
    )
}

pub fn trial_of_discard() -> Trial {
    trial_of_cut_off(|_, found| json!(ShownVoice::of(found.clone())))
}

/// Запись вернули, а в проект её так и не взяли.
pub fn trial_of_set_aside() -> Trial {
    let folder = TempDir::new("set-aside-trial");
    let file = leave_restored(&folder.file("Voice recordings"), 1);
    let input = ShownVoice {
        file: file.to_string_lossy().into_owned(),
        sign: sign_of(&file),
    };
    Stage::beside(json!(input), |_| ())
        .reading(Files::These(vec![file]))
        .within(folder)
}

/// Кеш в своей папке, и в нём одна плёнка.
pub fn trial_of_cache(input: Value) -> Trial {
    let folder = TempDir::new("cache-trial");
    let frames = folder.file(CacheKind::Frames.folder());
    std::fs::create_dir_all(&frames).unwrap();
    std::fs::write(frames.join("00000000000000aa"), [0_u8; 64]).unwrap();
    let trial = Stage::beside(input, |stage| {
        let care = CacheCare::of(folder.path().to_owned());
        let media = &mut stage.tools.media;
        media.memory.cache = CacheShelf::new(&care, stage.tools.afresh.clone());
        media.cache = care;
    });
    trial
        .reading(Files::None(
            "в кеше только то, что посчитала сама программа",
        ))
        .may_stop_halfway("всё стёртое посчитают снова, когда оно понадобится")
        .within(folder)
}

/// Монтаж, где под голосом стоят два субтитра.
pub fn film_with_captions() -> Project {
    let captions = json!([{"op": "captions.place", "input": {"captions": [
        {"text": "раз два", "timeline": {"start": "1s", "end": "2s"}},
        {"text": "три", "timeline": {"start": "3s", "end": "4s"}}]}}]);
    performed(&spoken_film().0, captions).document
}

pub fn trial_of_captions() -> Trial {
    let folder = TempDir::new("captions-trial");
    let path = folder.file("film.srt").to_string_lossy().into_owned();
    let input = CaptionsInput::of(path, None, (VariantId::MAIN, Place::MAIN));
    // В файл уходит только текст и время: вида субтитров он не знает.
    let look = [
        "tracks/clips/text_presentation/animation",
        "tracks/clips/text_presentation/design",
        "tracks/clips/text_presentation/parts",
        "tracks/clips/text_presentation/words",
    ];
    let more = [kinds::NOTES, &look].concat();
    let lacks = lacks(&["tracks/clips/text_presentation"], &more);
    let mut trial = Stage::of(film_with_captions(), json!(input), [&*lacks]);
    if let Trial::On(stage) = &mut trial {
        stage.tools.drafts = DraftBook::at(folder.file("book"));
    }
    trial
        .reading(Files::None("в файл уходит текст самих титров"))
        .within(folder)
}

/// Ввозят картинку сразу для частиц: клип их — вход, а остального монтажа ввоз не читает.
pub fn trial_of_media_import() -> Trial {
    let (mut film, _, _) = spoken_film();
    let length = Time::from_ticks(TICKS_PER_SECOND);
    let petal = MediaSourceSpec::new("petal.mp4", MediaStreams::only(MediaKind::Video), length);
    let petal = petal.with_video_frame_size(film.settings().frame_size());
    let petal = film
        .add_source(petal.with_path("/pictures/petal.mp4"))
        .unwrap();
    let cloud = json!([{"op": "clip.connect", "input": {"new": {
        "name": "Снег", "content": {"particles": {"preset": "snow"}},
        "timeline": {"start": "0s", "end": "4s"}}}}]);
    let film = performed(&film, cloud).document;
    let mut clips = film.clips_everywhere();
    let cloud = clips.find(|clip| clip.simulation().is_some()).unwrap().id();
    drop(clips);
    let path = "/pictures/leaf.mp4".to_owned();
    let input = MediaImportInput::of(vec![path], Some(cloud), VariantId::MAIN);
    let lacks = lacks(&["sources/frame_size"], kinds::NOTES);
    // Картинку выбрали и рукой: другой файл той же библиотеки.
    let edit = ParticlesEdit::Media(petal);
    let by_hand = EditorCommand::EditParticles { clip: cloud, edit };
    Stage::of(film, json!(input), [&*lacks]).by_hand([(Place::MAIN, by_hand)])
}

/// Чем кончится чистка голоса.
#[derive(Clone, Debug)]
pub enum VoiceAnswer {
    Cleaned,
    /// Дошла до этой доли и стоит, пока её не бросят или проверка не передумает.
    Stuck(f32),
    /// Прежние минуты файла готовы, а на этой стоит.
    StuckAt {
        minute: u64,
        share: f32,
    },
    Failed(EngineError),
    /// Падает.
    Crashes,
}

/// Чистка голосов, которой распоряжается проверка: на диск ничего не ложится. Копия — та же самая чистка.
#[derive(Clone)]
pub struct FakeVoices(Arc<Mutex<Cleaning>>);

struct Cleaning {
    answer: VoiceAnswer,
    asked: Vec<(PathBuf, u64)>,
}

/// Корзина проверок: выброшенное лежит рядом с прежним местом, под именем с «.thrown».
pub fn bin() -> super::Bin {
    Arc::new(|file| std::fs::rename(file, thrown(file)))
}

fn thrown(file: &Path) -> PathBuf {
    file.with_added_extension("thrown")
}

/// Выбросили ли что-нибудь из этой папки. Имя у выброшенного своё: запись сперва берут в сторону и сверяют уже там.
pub fn is_thrown_from(folder: &Path) -> bool {
    let files = std::fs::read_dir(folder).unwrap();
    let mut files = files.map(|own| own.unwrap().path());
    files.any(|own| own.extension().is_some_and(|end| end == "thrown"))
}

impl Default for FakeVoices {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Cleaning {
            answer: VoiceAnswer::Cleaned,
            asked: Vec::new(),
        })))
    }
}

impl FakeVoices {
    fn now(&self) -> MutexGuard<'_, Cleaning> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn answer(&self, answer: VoiceAnswer) {
        self.now().answer = answer;
    }

    /// Какие минуты каких файлов брались чистить, по порядку.
    pub fn asked(&self) -> Vec<(PathBuf, u64)> {
        self.now().asked.clone()
    }

    pub fn cleaner(&self) -> Cleaner {
        let own = self.clone();
        Arc::new(move |_, voice, minute, watch| {
            own.now().asked.push((voice.source.clone(), minute));
            loop {
                let answer = match own.now().answer.clone() {
                    VoiceAnswer::StuckAt { minute: last, .. } if minute < last => {
                        VoiceAnswer::Cleaned
                    }
                    VoiceAnswer::StuckAt { share, .. } => VoiceAnswer::Stuck(share),
                    answer => answer,
                };
                match answer {
                    VoiceAnswer::StuckAt { .. } => unreachable!("разобрано выше"),
                    VoiceAnswer::Cleaned => return Ok(Box::new(|| Ok(()))),
                    VoiceAnswer::Failed(error) => return Err(NotCleaned::Engine(error)),
                    VoiceAnswer::Crashes => panic!("проверка велела упасть"),
                    VoiceAnswer::Stuck(share) => {
                        if !watch(share) {
                            return Err(NotCleaned::Engine(EngineError::Cancelled));
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            }
        })
    }
}

/// Голос, который велено чистить: клип целиком слышен в первой минуте файла.
pub fn trial_of_voice() -> Trial {
    let (mut film, ..) = spoken_film();
    let clip = film.clips_everywhere().next().unwrap().id();
    let care = VoiceCare::default().with_cleaning(100.0);
    film.set_clip_voice_care(clip, care).unwrap();
    Stage::of(
        film,
        json!(VoiceInput::of(clip)),
        [&*lacks(&[], kinds::NOTES)],
    )
}

/// Модели на месте, и всё уже расслышано. Чем кончится просьба, от монтажа не зависит: слова отдаёт чтение.
pub fn trial_of_speech() -> Trial {
    let trial = Stage::of(spoken_film().0, json!({}), [&*lacks(&[], kinds::NOTES)]);
    let Trial::On(mut stage) = trial else {
        return trial;
    };
    let models = FakeModels::default();
    let shelf = ModelShelf::new(Arc::new(models.clone()));
    for (_, model) in shelf.known().catalogue().all() {
        models.put(&model.id, Presence::Ready);
    }
    shelf.look_at_all();
    stage.tools.models = shelf;
    let ear = FakeSpeech::default();
    ear.state().at_once = Some(SpeechProgress::Ready);
    let texts = "/nonexistent/transcripts".into();
    let afresh = stage.tools.afresh.clone();
    stage.tools.media.memory.speech = Speech::new(Arc::new(ear), texts, afresh);
    Trial::On(stage).reading(Files::OfTheFilm)
}

/// Столько ждут первого взгляда на файлы.
const LOOKED_WITHIN: Duration = Duration::from_secs(60);

/// На файлы проекта уже смотрели, и где они лежат, известно.
pub fn looks_at_files(tools: &Tools, film: &Project) {
    let pages = &tools.media.memory.pages;
    let paths: BTreeSet<PathBuf> = paths_of(film).collect();
    let every = fake::settings().now().media.files_checked_every;
    pages.follow(super::renew::RENEW, paths.clone(), every);
    let deadline = Instant::now() + LOOKED_WITHIN;
    let is_unknown = |path: &PathBuf| pages.whereabouts(path) == Whereabouts::Unknown;
    while paths.iter().any(is_unknown) {
        assert!(Instant::now() < deadline, "на файлы так и не посмотрели");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Посмотрели, а потом каждый файл переписали: тот же размер, другое содержимое.
pub fn rewrites_files(tools: &Tools, film: &Project) {
    looks_at_files(tools, film);
    for path in paths_of(film) {
        let mut content = std::fs::read(&path).unwrap();
        *content.last_mut().expect("в файле что-то есть") ^= 1;
        std::fs::write(path, content).unwrap();
    }
}

fn paths_of(film: &Project) -> impl Iterator<Item = PathBuf> {
    let sources = film.media_sources().iter();
    sources.filter_map(|own| own.asset_path().map(PathBuf::from))
}

/// Перестать слушать можно в любом монтаже.
pub fn trial_of_stop() -> Trial {
    let trial = Stage::of(spoken_film().0, json!({}), [&*lacks(&[], kinds::NOTES)]);
    trial.reading(Files::None("только снимает просьбу расслышать"))
}
