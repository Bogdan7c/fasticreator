//! Закрепления рядом с записью. Держать закреплённое только в памяти мало: следующий запуск о нём не узнал бы и стёр бы файлы вместе со
//! всеми. Поэтому рядом с журналом лежит маленький файл: какой запуск, о каком времени и из-за чего. Он живёт, пока человек не
//! скажет забыть.
//!
//! Закреплённое самим рекордером так не хранят: своё он уступает новому, и следующему запуску обещать тут нечего.
use super::files::{beginning_of, is_run_name};
use crate::{
    block::{Beginning, BlockKind, Part, SIGNATURE, parts, sealed},
    chapter::Opening,
    entry::Period,
    fragments::{FragmentId, Hold},
    storage::{Storage, is_flat},
    trigger::{Fired, TriggerKind},
};
use serde::{Deserialize, Serialize};
use std::io::{self, Read as _};

const EXTENSION: &str = ".fckept";
/// Больше закрепление не бывает: чужой файл под его именем память не займёт.
const MOST_BYTES: u64 = 64 << 10;

/// Что в нём записано.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    fragment: FragmentId,
    fired: Fired,
    period: Period,
    fired_unix_ms: i64,
}

pub(super) struct DiskPin {
    /// Имя файла.
    pub name: String,
    /// `None` — файл наш, а что в нём, уже не прочесть: тогда держится весь его запуск.
    note: Option<Note>,
}

/// Момент, который сберегли в прошлый запуск программы. Файлы его лежат в папке журнала, пока их не разрешат забыть.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeptBefore {
    /// Имя для [`FlightRecorder::forget_kept_before`](crate::FlightRecorder::forget_kept_before).
    pub name: String,
    /// `None` — закрепление испорчено, и чем был этот момент, уже не узнать.
    pub kind: Option<TriggerKind>,
    pub fired_unix_ms: Option<i64>,
}

fn name_of(run: &str, FragmentId(fragment): FragmentId) -> String {
    format!("{run}-{fragment:06}{EXTENSION}")
}

/// Файл закрепления для этого фрагмента: имя и содержимое.
pub(super) fn written(run: &str, opening: Opening, hold: &Hold) -> io::Result<(String, Vec<u8>)> {
    let note = Note {
        fragment: hold.id,
        fired: hold.fired,
        period: hold.period,
        fired_unix_ms: opening.unix_milliseconds_of(hold.fired.at),
    };
    let mut bytes = SIGNATURE.to_vec();
    bytes.extend(sealed(BlockKind::Pin, &serde_json::to_vec(&note)?, 0)?);
    Ok((name_of(run, hold.id), bytes))
}

impl DiskPin {
    fn read(storage: &mut dyn Storage, name: String) -> Self {
        let mut content = Vec::new();
        let read = storage.open(&name);
        let read = read.and_then(|file| file.take(MOST_BYTES).read_to_end(&mut content));
        let note = read.ok().and_then(|_| note_in(&content));
        Self { name, note }
    }

    pub fn just_written(name: String, content: &[u8]) -> Self {
        Self {
            name,
            note: note_in(content),
        }
    }

    pub fn run(&self) -> &str {
        let own = self.name.strip_suffix(EXTENSION).unwrap_or(&self.name);
        own.rsplit_once('-').map_or(own, |(run, _)| run)
    }

    pub fn is_of(&self, run: &str, fragment: FragmentId) -> bool {
        self.name == name_of(run, fragment)
    }

    pub fn holds(&self, period: Period) -> bool {
        self.note.is_none_or(|note| note.period.overlaps(period))
    }

    pub fn told(&self) -> KeptBefore {
        KeptBefore {
            name: self.name.clone(),
            kind: self.note.map(|note| note.fired.kind),
            fired_unix_ms: self.note.map(|note| note.fired_unix_ms),
        }
    }
}

fn note_in(content: &[u8]) -> Option<Note> {
    parts(content).find_map(|part| match part {
        Part::Block {
            kind: BlockKind::Pin,
            content,
            ..
        } => serde_json::from_slice(&content).ok(),
        _ => None,
    })
}

/// Поставил ли эту отметку рекордер. Испорченная или написанная другой версией — тоже его: она держит, пока человек не разрешит забыть.
pub(super) fn is_ours(storage: &mut dyn Storage, name: &str) -> io::Result<bool> {
    let run = name.strip_suffix(EXTENSION).and_then(|own| {
        let (run, fragment) = own.rsplit_once('-')?;
        let fragment = FragmentId(fragment.parse().ok()?);
        (name_of(run, fragment) == name).then_some(run)
    });
    let is_named_here = run.is_some_and(is_run_name);
    Ok(is_named_here
        && match beginning_of(storage, name)? {
            Beginning::Known(kind) => kind == BlockKind::Pin,
            Beginning::Unclear => true,
            Beginning::Strangers => false,
        })
}

/// Закрепления папки. Чужое под похожим именем закреплением не считается.
pub(super) fn all(storage: &mut dyn Storage) -> io::Result<Vec<DiskPin>> {
    let mut pins = Vec::new();
    for file in storage.files()? {
        let is_named = is_flat(&file.name) && file.name.ends_with(EXTENSION);
        // Не прочлось — считается закреплением: лучше удержать лишнее, чем стереть сбережённое.
        if is_named && is_ours(storage, &file.name).unwrap_or(true) {
            pins.push(DiskPin::read(storage, file.name));
        }
    }
    pins.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(pins)
}
