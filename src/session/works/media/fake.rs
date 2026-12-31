//! Подставное для служб о файлах и звуке: окно и ряд проверяются с ними без настоящих записей.
use super::{
    captions::CaptionsInput,
    hear::{Ears, HearInput, path_of},
};
use crate::{
    media::simulated_waveform,
    model::{
        ear::SoundSpectrum,
        media::MediaSource,
        project::{Place, Project},
        time::{Time, TimeRange},
    },
    session::works::{
        DraftBook,
        fake::{ENDLESS, spoken_film},
        proof::{Stage, Trial},
    },
    test_support::{TempDir, performed},
};
use media_engine::error::EngineError;
use protocol::VariantId;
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
        // Папка нужна, пока живы инструменты: у них её и держат.
        let examine = Arc::clone(&stage.tools.examine);
        stage.tools.examine = Arc::new(move |path, steps| {
            let _kept = &folder;
            examine(path, steps)
        });
    }
    trial
}
