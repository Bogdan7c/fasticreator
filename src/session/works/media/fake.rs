//! Подставное для служб о файлах и звуке: окно и ряд проверяются с ними без настоящих записей.
use super::{
    FilesInput,
    captions::CaptionsInput,
    hear::{Ears, HearInput, path_of},
};
use crate::{
    drawings::{ReadDrawing, fonts_with},
    editor::{CompoundEdit, EditorCommand},
    media::simulated_waveform,
    model::{
        ear::SoundSpectrum,
        knowledge::Knowledge,
        media::MediaSource,
        project::{Place, Project, TableEdit},
        table::{TableFile, TableSpec},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    session::works::{
        DraftBook,
        fake::{ENDLESS, spoken_film},
        proof::{Stage, Trial},
    },
    test_support::{TempDir, performed},
};
use document::editor::Rehearsal;
use media_engine::error::EngineError;
use operations::wire::ids::Numbered as _;
use protocol::{Value, VariantId};
use serde_json::json;
use std::{path::Path, sync::Arc, time::Duration};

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

/// Просят послушать барабан: от документа такой звук зависит весь, а от файла — только его содержимое.
pub fn trial_of_hearing() -> Trial {
    let film = film_that_listens();
    let mut clips = film.clips_everywhere();
    let drum = clips
        .find(|clip| clip.performance().is_some())
        .unwrap()
        .id();
    drop(clips);
    Stage::of(film, json!(HearInput::of_clip(drum)))
}

/// Монтаж с рисунком и таблицей из этих файлов.
pub fn film_with_pages(drawing: &Path, table: &Path) -> Project {
    let mut film = spoken_film().0;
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

/// Те же вещи, а файлы у них уже другие: прочитай их служба, документ бы изменился.
fn trial_of_pages(input: impl FnOnce(&Project, &Path) -> Value) -> Trial {
    let folder = TempDir::new("pages-trial");
    let (drawing, table) = (folder.file("sun.svg"), folder.file("cities.csv"));
    std::fs::write(&drawing, SUN.replace("ff7a3d", "0000ff")).unwrap();
    std::fs::write(&table, "City;People\nOdesa;1 010 000\n").unwrap();
    let film = film_with_pages(&drawing, &table);
    let input = input(&film, folder.path());
    let mut trial = Stage::of(film, input);
    if let Trial::On(stage) = &mut trial {
        let every = Duration::from_secs(3600);
        stage.settings.files_checked_every = every;
        let pages = &stage.tools.pages;
        // Держит их сама проверка: вариация с другим путём иначе забыла бы приметы прежнего файла.
        pages.follow("trial", [drawing, table].into(), every);
        // Дальше смотреть незачем: приметы известны, и служба знает, чего просить.
        pages.look_now();
    }
    keep(&mut trial, folder);
    trial
}

/// Ввезти файл из этой папки.
fn trial_of_import(file: &str) -> Trial {
    trial_of_pages(|_, folder| {
        let path = folder.join(file).to_string_lossy().into_owned();
        json!(FilesInput::of(vec![path], VariantId::MAIN))
    })
}

pub fn trial_of_drawing_import() -> Trial {
    trial_of_import("sun.svg")
}

pub fn trial_of_table_import() -> Trial {
    trial_of_import("cities.csv")
}

pub fn trial_of_drawing_refresh() -> Trial {
    trial_of_pages(|film, _| {
        let graphic = film.drawings().next().unwrap().0.id();
        json!({ "graphic": graphic.name() })
    })
}

pub fn trial_of_table_refresh() -> Trial {
    trial_of_pages(|film, _| {
        let table = film.tables().iter().next().unwrap().id();
        json!({ "table": table.name() })
    })
}

/// Папка нужна, пока живы инструменты: у них её и держат.
fn keep(trial: &mut Trial, folder: TempDir) {
    if let Trial::On(stage) = trial {
        let examine = Arc::clone(&stage.tools.examine);
        stage.tools.examine = Arc::new(move |path, steps| {
            let _kept = &folder;
            examine(path, steps)
        });
    }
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
    let mut trial = Stage::of(film_with_captions(), json!(input));
    if let Trial::On(stage) = &mut trial {
        stage.tools.drafts = DraftBook::at(folder.file("book"));
    }
    keep(&mut trial, folder);
    trial
}
