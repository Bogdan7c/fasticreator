//! Общие средства проверок: всё от документа и то, что знает о движке.
pub use document::test_support::*;

use crate::{
    editor::Basis,
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
        settings::ProjectSettings,
    },
    plan::Purpose,
    shelves::Shelves,
    solids::SolidsWorks,
    sound_graphs::{SoundChoices, SoundGraphs},
    whole_montage::{Assembly, Show, WholeMontage},
};
use media_engine::{Gpu, timeline::Timeline};
use operations::{Performed, Stage, perform};
use protocol::{Command, VariantId};
use std::sync::{Arc, atomic::AtomicBool};

/// Проект после этих команд языка операций, записанных как в журнале: `[{"op": …, "input": …}]`.
#[expect(clippy::unwrap_used, clippy::panic, reason = "это часть тестов")]
pub fn performed(project: &Project, commands: serde_json::Value) -> Performed {
    let commands: Vec<Command> = serde_json::from_value(commands).unwrap();
    let knowledge = Knowledge::default();
    let stage = Stage {
        snapshot: project,
        place: Place::MAIN,
        variant: VariantId(1),
        basis: Basis::Final(&knowledge),
    };
    perform(stage, &commands).unwrap_or_else(|refusal| panic!("{refusal:?}"))
}

/// Новый проект из этих команд.
pub fn written(commands: serde_json::Value) -> Project {
    performed(&Project::new(ProjectSettings::default()), commands).document
}

/// Проект, собранный целиком и без окна: картинка, физика и звук, графы которого считает видеокарта.
pub struct Film {
    pub timeline: Timeline,
    /// Записанные движения тел живут, пока жив их расчёт.
    _solids: SolidsWorks,
}

/// Собирает проект так же, как порт, который отдаёт чужим программам звук файла. Удары физики и шейдеры графов здесь ждут.
pub fn film(
    gpu: &Gpu,
    project: Project,
    shelves: Shelves,
    choices: SoundChoices,
) -> Result<Film, String> {
    let solids =
        SolidsWorks::new(gpu.clone(), Arc::new(|| {})).map_err(|error| error.to_string())?;
    let whole = WholeMontage::assemble(Assembly {
        gpu,
        project,
        knowledge: &Knowledge::default(),
        shelves: Shelves {
            sounds: SoundGraphs::of_helper(gpu.clone(), choices),
            ..shelves
        },
        solids: &solids,
        purpose: Purpose::Final,
        show: Show::Sound,
        cancel: &AtomicBool::new(false),
        because: trace::Causes::UNKNOWN,
    });
    Ok(Film {
        timeline: whole.map_err(|error| error.to_string())?.timeline,
        _solids: solids,
    })
}

/// Число ручки эффекта, который дошёл до движка.
#[expect(clippy::panic, reason = "это часть тестов")]
pub fn engine_knob(effect: &media_engine::timeline::VideoEffect, name: &str) -> f32 {
    let media_engine::timeline::VideoEffect::Catalog { settings, .. } = effect else {
        panic!("ожидался эффект каталога: {effect:?}");
    };
    let value = settings.value(knob(name)).and_then(|value| value.number());
    value.unwrap_or_else(|| panic!("нет числа {name}: {effect:?}"))
}

/// Файл WAV: ровный тон такой громкости, один канал.
pub fn tone(seconds: f64, loudness: f64) -> Vec<u8> {
    const RATE: u32 = 8000;
    let samples = (seconds * f64::from(RATE)) as u32;
    let bytes = samples * 2;
    let mut file = Vec::new();
    file.extend(b"RIFF");
    file.extend((36 + bytes).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend([1_u16, 1].map(u16::to_le_bytes).concat());
    file.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    file.extend([2_u16, 16].map(u16::to_le_bytes).concat());
    file.extend(b"data");
    file.extend(bytes.to_le_bytes());
    for number in 0..samples {
        let turn = f64::from(number) / f64::from(RATE) * 220.0 * std::f64::consts::TAU;
        let sample = (turn.sin() * loudness * f64::from(i16::MAX)) as i16;
        file.extend(sample.to_le_bytes());
    }
    file
}
