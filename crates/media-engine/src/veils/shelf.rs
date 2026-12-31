//! Готовые накидки на диске: по файлу на поверхность.
//!
//! Имя зависит от исходника, углов во всех кадрах и версии счёта: после любой перемены прежняя
//! накидка перестаёт находиться и со временем удаляется.
use super::{CELLS, POINTS, flat::Gains, optics::Filming};
use crate::{
    error::{EngineError, Result},
    fingerprint::{Fingerprint, SeenFile},
    time::MediaTime,
    timeline::Veil,
    used_mark::mark_as_used,
};
use std::{
    fs, io,
    ops::Range,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Растёт, когда та же поверхность должна дать другую накидку или накидка пишется иначе. Прежние тогда не находятся: их считают заново.
const VERSION: u32 = 4;
const MARK: [u8; 4] = *b"FCW3";
/// Вместо накидки — приговор: узнать закрытое на этой поверхности не по чему.
const HOPELESS_MARK: [u8; 4] = *b"FCWN";
/// Сумма всего файла стоит в его конце.
const SUM: usize = 8;
/// Кадр в оглавлении: момент файла, где он начинается и какой он мягкий.
const ENTRY: usize = 24;
/// Свет одного кадра: по байту на канал каждой клетки. Свет всех кадров стоит сразу за оглавлением.
const GAINS: usize = CELLS * CELLS * 3;
/// Свет хранится степенью двойки: столько ступеней на удвоение вокруг середины байта.
const GAIN_STEPS: f32 = 60.0;
const SAME_LIGHT: u8 = 128;
/// Столько ступеней плотности хватает краю.
const STEPS: u8 = 17;

/// Где лежит накидка по тому файлу, что на месте сейчас. Ходит на диск.
pub(super) fn path_of(veil: &Veil) -> Result<PathBuf> {
    Ok(path_by(&SeenFile::of(&veil.source)?, veil))
}

/// Где лежит накидка по файлу, каким его видели раньше.
pub(super) fn path_by(file: &SeenFile, veil: &Veil) -> PathBuf {
    let mut name = file.print();
    name.add(&VERSION.to_le_bytes());
    veil.add_shape(&mut name);
    veil.shelf.folder().join(name.name())
}

/// Где лежит приговор этой поверхности по тому файлу, что на месте сейчас. Ходит на диск.
fn verdict_of(veil: &Veil) -> Result<PathBuf> {
    Ok(verdict_by(&SeenFile::of(&veil.source)?, veil))
}

/// То же по файлу, каким его видели раньше. Имя у приговора своё: готовой накидки по её имени нет.
fn verdict_by(file: &SeenFile, veil: &Veil) -> PathBuf {
    let mut name = file.print();
    name.add(&VERSION.to_le_bytes());
    veil.add_shape(&mut name);
    name.add(&HOPELESS_MARK);
    veil.shelf.folder().join(name.name())
}

/// Файл, который решает, как выглядит клип над этой поверхностью: накидка или приговор. `None` — её ещё не смотрели.
pub(super) fn settled_file(veil: &Veil) -> Option<PathBuf> {
    let files = [path_of(veil).ok()?, verdict_of(veil).ok()?];
    files.into_iter().find(|file| file.is_file())
}

/// Почему накидки не будет: в самом ролике нет того, по чему её считают. Второй раз он ответит то же, и смотреть его заново незачем.
const VERDICTS: [(u8, EngineError); 2] = [
    (1, EngineError::NothingToTrack),
    (2, EngineError::SurfaceChanges),
];

/// Записывает приговор ролику, каким его видели. Прочие неудачи — не о нём, и в другой раз выйдет: о них здесь не помнят.
pub(super) fn condemn((veil, file): (&Veil, &SeenFile), why: &EngineError) -> Result<()> {
    let Some((code, _)) = VERDICTS.iter().find(|(_, known)| known == why) else {
        return Ok(());
    };
    write_whole(
        &verdict_by(file, veil),
        [&HOPELESS_MARK[..], &[*code]].concat(),
    )
}

fn verdict_on(veil: &Veil) -> Option<EngineError> {
    let whole = fs::read(verdict_of(veil).ok()?).ok()?;
    let own = checked(&whole)?.strip_prefix(&HOPELESS_MARK)?;
    let known = VERDICTS.into_iter().find(|(code, _)| own == [*code]);
    known.map(|(_, why)| why)
}

/// Содержимое файла без его суммы. `None` — оно не то, что записали.
fn checked(whole: &[u8]) -> Option<&[u8]> {
    let (own, sum) = whole.split_last_chunk::<SUM>()?;
    (sum_of(own) == *sum).then_some(own)
}

fn sum_of(own: &[u8]) -> [u8; SUM] {
    let mut sum = Fingerprint::default();
    sum.add(own);
    sum.number().to_le_bytes()
}

/// Пишет файл целиком или никак. Половина его под своим именем показалась бы готовой.
fn write_whole(path: &Path, mut whole: Vec<u8>) -> Result<()> {
    whole.extend(sum_of(&whole));
    let draft = path.with_extension(format!("{}.draft", std::process::id()));
    let written = fs::create_dir_all(path.parent().unwrap_or(Path::new("")))
        .and_then(|()| fs::write(&draft, whole))
        .and_then(|()| fs::rename(&draft, path));
    written.map_err(|error| {
        // Черновик мог и не появиться: главная причина уже известна.
        let _ = fs::remove_file(&draft);
        EngineError::Output {
            path: path.to_owned(),
            reason: error.to_string(),
        }
    })
}

/// Складывает кадры по порядку и пишет файл целиком или никак.
#[derive(Default)]
pub(super) struct Weaver {
    entries: Vec<(MediaTime, u64)>,
    frames: Vec<u8>,
}

impl Weaver {
    pub(super) fn add(&mut self, from: MediaTime, cover: &[u8]) {
        self.entries.push((from, self.frames.len() as u64));
        // Соседние точки почти всегда одинаковы: пишем плотность и сколько раз она подряд.
        for run in cover.chunk_by(|a, b| a / STEPS == b / STEPS) {
            for part in run.chunks(256) {
                self.frames
                    .extend([part[0] / STEPS, (part.len() - 1) as u8]);
            }
        }
    }

    /// `filming` — как снят ролик; мягкость в долях ширины картинки, по числу на кадр.
    /// `gains` — во сколько раз светлее обычного каждая клетка каждого кадра.
    pub(super) fn write(&self, path: &Path, filming: &Filming, gains: &[Gains]) -> Result<()> {
        let count = self.entries.len() as u32;
        let mut whole = [
            MARK,
            count.to_le_bytes(),
            (filming.shutter as f32).to_le_bytes(),
        ]
        .concat();
        for ((from, start), softness) in self.entries.iter().zip(&filming.softness) {
            whole.extend(from.ticks().to_le_bytes());
            whole.extend(start.to_le_bytes());
            whole.extend(softness.to_le_bytes());
        }
        for gains in gains {
            whole.extend(gains.as_flattened().iter().map(|gain| {
                let steps = gain.max(1e-3).log2() * GAIN_STEPS;
                (steps + f32::from(SAME_LIGHT)).round().clamp(0.0, 255.0) as u8
            }));
        }
        whole.extend(&self.frames);
        write_whole(path, whole)
    }
}

struct Moment {
    from: MediaTime,
    /// Где в точках всех кадров лежат его собственные. Пусто — поверхность на нём не распрямить, и не закрыто ничего.
    points: Range<usize>,
    softness: f64,
}

/// Что известно о поверхности.
pub(crate) enum Laid {
    Ready(OpenVeil),
    /// Узнать закрытое не по чему: клип остаётся открытым, и ждать нечего.
    Hopeless(EngineError),
}

/// `None` — её ещё не смотрели, а [`EngineError::FilmDamaged`] — накидка испорчена.
pub(crate) fn laid_on(veil: &Veil) -> Result<Option<Laid>> {
    let ready = OpenVeil::open(veil)?.map(Laid::Ready);
    Ok(ready.or_else(|| verdict_on(veil).map(Laid::Hopeless)))
}

/// Накидка, прочитанная в память: она невелика.
pub(crate) struct OpenVeil {
    moments: Vec<Moment>,
    /// Какую часть кадра был открыт затвор.
    pub(crate) shutter: f64,
    /// Свет всех кадров подряд.
    gains: Vec<u8>,
    frames: Vec<u8>,
}

impl OpenVeil {
    /// `None` — её ещё не посчитали, а [`EngineError::FilmDamaged`] — файл испорчен. Такой убирают: сам он уже не поправится, а место его займёт новый.
    pub(crate) fn open(veil: &Veil) -> Result<Option<Self>> {
        let Ok(path) = path_of(veil) else {
            return Ok(None);
        };
        let Ok(whole) = fs::read(&path) else {
            return Ok(None);
        };
        if let Some(open) = Self::parse(&whole) {
            mark_as_used(&path);
            return Ok(Some(open));
        }
        eprintln!("Накидка {} испорчена", path.display());
        if let Err(error) = fs::remove_file(&path) {
            eprintln!("Убрать её не удалось: {error}");
        }
        Err(EngineError::FilmDamaged(path))
    }

    fn parse(whole: &[u8]) -> Option<Self> {
        let rest = checked(whole)?.strip_prefix(&MARK)?;
        let (count, rest) = rest.split_first_chunk::<4>()?;
        let (shutter, rest) = rest.split_first_chunk::<4>()?;
        let shutter = f64::from(f32::from_le_bytes(*shutter));
        let entries = (u32::from_le_bytes(*count) as usize).checked_mul(ENTRY)?;
        let (entries, rest) = rest.split_at_checked(entries)?;
        let (gains, frames) = rest.split_at_checked(entries.len() / ENTRY * GAINS)?;
        let entries = entries.as_chunks::<ENTRY>().0;
        let start = |number: usize| match entries.get(number) {
            Some(entry) => {
                let (_, rest) = entry.split_first_chunk::<8>()?;
                Some(u64::from_le_bytes(*rest.first_chunk::<8>()?) as usize)
            }
            None => Some(frames.len()),
        };
        let moments = entries.iter().enumerate().map(|(number, entry)| {
            let from = i64::from_le_bytes(*entry.first_chunk::<8>()?);
            let softness = f64::from_le_bytes(*entry.last_chunk::<8>()?);
            let points = start(number)?..start(number + 1)?;
            // Кадр полон или пуст: половина покрова открыла бы то, что закрыто.
            let runs = frames.get(points.clone())?.as_chunks::<2>().0.iter();
            let count: usize = runs.map(|[_, more]| usize::from(*more) + 1).sum();
            let is_whole = points.is_empty() || count == POINTS;
            (is_whole && softness.is_finite()).then_some(Moment {
                from: MediaTime::from_ticks(from),
                points,
                softness,
            })
        });
        Some(Self {
            moments: moments.collect::<Option<_>>()?,
            shutter: Some(shutter).filter(|it| (0.0..=1.0).contains(it))?,
            gains: gains.to_vec(),
            frames: frames.to_vec(),
        })
    }

    /// Номер кадра, который виден в момент файла.
    pub(crate) fn frame_at(&self, moment: MediaTime) -> Option<usize> {
        let next = self.moments.partition_point(|known| known.from <= moment);
        next.checked_sub(1)
    }

    /// Мягкость кадра в долях ширины картинки.
    pub(crate) fn softness(&self, frame: usize) -> f64 {
        self.moments.get(frame).map_or(0.0, |known| known.softness)
    }

    /// Во сколько раз светлее обычного каждая клетка: красный, зелёный, синий и единица. `None` —
    /// свет обычный везде.
    pub(crate) fn gains(&self, frame: usize) -> Option<Vec<[f32; 4]>> {
        let bytes = self.gains.as_chunks::<GAINS>().0.get(frame)?;
        let is_same = bytes.iter().all(|byte| *byte == SAME_LIGHT);
        let gain = |byte: u8| ((f32::from(byte) - f32::from(SAME_LIGHT)) / GAIN_STEPS).exp2();
        let cells = bytes.as_chunks::<3>().0.iter();
        (!is_same).then(|| {
            cells
                .map(|[red, green, blue]| [gain(*red), gain(*green), gain(*blue), 1.0])
                .collect()
        })
    }

    /// Насколько закрыта каждая точка кадра. `None` — не закрыто ничего.
    pub(crate) fn cover(&self, frame: usize) -> Option<Vec<u8>> {
        let points = self.moments.get(frame)?.points.clone();
        let mut cover = Vec::with_capacity(POINTS);
        for [step, more] in self.frames[points].as_chunks::<2>().0 {
            let value = step.saturating_mul(STEPS);
            cover.resize(cover.len() + usize::from(*more) + 1, value);
        }
        cover.iter().any(|it| *it > 0).then_some(cover)
    }
}

/// Удаляет самые старые файлы папки с готовыми расчётами, пока все вместе не уместятся в `limit`
/// байт.
pub(crate) fn tidy(folder: &Path, limit: u64) -> io::Result<()> {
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
