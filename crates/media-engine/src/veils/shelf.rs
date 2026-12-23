//! Готовые накидки на диске: по файлу на поверхность.
//!
//! Имя зависит от исходника, углов во всех кадрах и версии счёта: после любой перемены прежняя
//! накидка перестаёт находиться и со временем удаляется.
use super::{POINTS, SIDE};
use crate::{
    error::{EngineError, Result},
    fingerprint::Fingerprint,
    time::MediaTime,
    timeline::Veil,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Растёт, когда та же поверхность должна дать другую накидку.
const VERSION: u32 = 2;
const MARK: [u8; 4] = *b"FCW1";
/// Кадр в оглавлении: момент файла и где он начинается.
const ENTRY: usize = 16;
/// Столько ступеней плотности хватает краю.
const STEPS: u8 = 17;

/// Где лежит накидка.
pub(super) fn path_of(veil: &Veil) -> Result<PathBuf> {
    let mut name = Fingerprint::of_file(&veil.source)?;
    name.add(&VERSION.to_le_bytes());
    name.add(format!("{:?}", veil.profile).as_bytes());
    for frame in veil.frames.iter() {
        name.add(&frame.from.ticks().to_le_bytes());
        for side in frame.surface.0.as_flattened() {
            name.add(&side.to_le_bytes());
        }
        name.add(&[u8::from(frame.is_sure)]);
    }
    Ok(veil.shelf.folder().join(name.name()))
}

/// Складывает кадры по порядку и пишет файл целиком или никак.
#[derive(Default)]
pub(super) struct Weaver {
    entries: Vec<u8>,
    frames: Vec<u8>,
}

impl Weaver {
    pub(super) fn add(&mut self, from: MediaTime, cover: &[u8]) {
        self.entries.extend(from.ticks().to_le_bytes());
        self.entries
            .extend((self.frames.len() as u64).to_le_bytes());
        // Соседние точки почти всегда одинаковы: пишем плотность и сколько раз она подряд.
        for run in cover.chunk_by(|a, b| a / STEPS == b / STEPS) {
            for part in run.chunks(256) {
                self.frames
                    .extend([part[0] / STEPS, (part.len() - 1) as u8]);
            }
        }
    }

    pub(super) fn write(&self, path: &Path) -> Result<()> {
        let failure = |error: io::Error| EngineError::Output {
            path: path.to_owned(),
            reason: error.to_string(),
        };
        let count = (self.entries.len() / ENTRY) as u32;
        let whole = [
            &MARK,
            &count.to_le_bytes(),
            &self.entries[..],
            &self.frames[..],
        ]
        .concat();
        let draft = path.with_extension(format!("{}.draft", std::process::id()));
        let written = fs::create_dir_all(path.parent().unwrap_or(Path::new("")))
            .and_then(|()| fs::write(&draft, whole))
            .and_then(|()| fs::rename(&draft, path));
        written.map_err(|error| {
            // Черновик мог и не появиться: главная причина уже известна.
            let _ = fs::remove_file(&draft);
            failure(error)
        })
    }
}

/// Накидка, прочитанная в память: она невелика.
pub(crate) struct OpenVeil {
    moments: Vec<(MediaTime, usize)>,
    frames: Vec<u8>,
}

impl OpenVeil {
    /// `None` — её ещё не посчитали или файл испорчен.
    pub(crate) fn open(veil: &Veil) -> Option<Self> {
        let path = path_of(veil).ok()?;
        let whole = fs::read(&path).ok()?;
        let open = Self::parse(&whole);
        if open.is_none() {
            eprintln!("Накидка {} испорчена", path.display());
            // Без неё клип виден целиком, а при следующей надобности её посчитают заново.
            if let Err(error) = fs::remove_file(&path) {
                eprintln!("Убрать её не удалось: {error}");
            }
        }
        open
    }

    fn parse(whole: &[u8]) -> Option<Self> {
        let rest = whole.strip_prefix(&MARK)?;
        let (count, rest) = rest.split_first_chunk::<4>()?;
        let entries = (u32::from_le_bytes(*count) as usize).checked_mul(ENTRY)?;
        let (entries, frames) = rest.split_at_checked(entries)?;
        let moments = entries.as_chunks::<ENTRY>().0.iter().map(|entry| {
            let (from, start) = entry.as_chunks::<8>().0.split_at(1);
            let start = u64::from_le_bytes(start[0]) as usize;
            let from = MediaTime::from_ticks(i64::from_le_bytes(from[0]));
            (start <= frames.len()).then_some((from, start))
        });
        Some(Self {
            moments: moments.collect::<Option<_>>()?,
            frames: frames.to_vec(),
        })
    }

    /// Номер кадра, который виден в момент файла.
    pub(crate) fn frame_at(&self, moment: MediaTime) -> Option<usize> {
        let next = self.moments.partition_point(|(from, _)| *from <= moment);
        next.checked_sub(1)
    }

    /// Насколько закрыта каждая точка кадра. `None` — не закрыто ничего.
    pub(crate) fn cover(&self, frame: usize) -> Option<Vec<u8>> {
        let start = self.moments.get(frame)?.1;
        let mut cover = Vec::with_capacity(POINTS);
        for [step, more] in self.frames[start..].as_chunks::<2>().0 {
            if cover.len() >= POINTS {
                break;
            }
            let value = step.saturating_mul(STEPS);
            cover.resize((cover.len() + usize::from(*more) + 1).min(POINTS), value);
        }
        cover.resize(SIDE * SIDE, 0);
        cover.iter().any(|it| *it > 0).then_some(cover)
    }
}

/// Удаляет самые старые накидки, пока все вместе не уместятся в `limit` байт.
pub(super) fn tidy(folder: &Path, limit: u64) -> io::Result<()> {
    let mut known = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        // Чужого здесь быть не должно, но удаляем только то, что точно наше.
        let is_ours = name.is_some_and(|name| {
            name.len() == 16 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        if is_ours {
            let about = fs::metadata(&path)?;
            known.push((
                about.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                about.len(),
                path,
            ));
        }
    }
    known.sort();
    let mut whole: u64 = known.iter().map(|(_, bytes, _)| bytes).sum();
    for (_, bytes, path) in known {
        if whole <= limit {
            break;
        }
        fs::remove_file(path)?;
        whole -= bytes;
    }
    Ok(())
}
