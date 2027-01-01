//! Замер движения камеры на диске: по файлу на отрезок исходника. Имя зависит от самого файла,
//! отрезка и версии счёта, поэтому старый замер после перемены просто перестаёт находиться.
use super::{
    Filmed,
    grid::{COLUMNS, ROWS},
    watch::Pose,
};
use crate::{
    error::{EngineError, Result},
    fingerprint::SeenFile,
    time::{MediaRange, MediaTime},
    tracking::motion::Motion,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Растёт, когда тот же файл должен дать другой замер.
const VERSION: u32 = 2;
const MARK: [u8; 4] = *b"FCS1";
/// Начало замера: метка, число кадров и высота картинки в её ширинах.
const HEAD: usize = 16;
/// Время, сцена, уверенность, четыре числа движения и сдвиги узлов.
const ENTRY: usize = 8 + 4 + 4 + 32 + COLUMNS * ROWS * 8;

/// Замер отрезка.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Record {
    /// Высота картинки в её ширинах.
    pub(super) aspect: f64,
    pub(super) poses: Vec<Pose>,
}

/// Где лежит замер файла, каким его видели раньше.
pub(super) fn path_by(file: &SeenFile, folder: &Path, filmed: &Filmed) -> PathBuf {
    let mut name = file.print();
    name.add(&VERSION.to_le_bytes());
    name.add(format!("{:?}", filmed.profile).as_bytes());
    for edge in [filmed.span.start, filmed.span.end] {
        name.add(&edge.ticks().to_le_bytes());
    }
    folder.join(name.name())
}

impl Record {
    /// Замер, в котором держаться не за что: картинки в файле нет. Это тоже итог, и лежит он на диске наравне с другими: иначе файл с таким клипом не вышел бы никогда.
    pub(super) const fn hopeless() -> Self {
        Self {
            aspect: 1.0,
            poses: Vec::new(),
        }
    }

    /// Та часть замера, что видна на отрезке. `None` — там нет ни одного кадра.
    pub(super) fn within(&self, span: MediaRange) -> Option<Self> {
        // Кадр, который начался раньше отрезка, на его первом мгновении ещё виден.
        let started = |pose: &Pose| pose.from <= span.start;
        let first = self.poses.partition_point(started).saturating_sub(1);
        let last = self.poses.partition_point(|pose| pose.from < span.end);
        let poses = self.poses.get(first..last)?;
        (!poses.is_empty()).then(|| Self {
            aspect: self.aspect,
            poses: poses.to_vec(),
        })
    }

    /// Пишет файл целиком или никак.
    pub(super) fn write(&self, path: &Path) -> Result<()> {
        let mut whole = Vec::with_capacity(HEAD + self.poses.len() * ENTRY);
        whole.extend(MARK);
        whole.extend((self.poses.len() as u32).to_le_bytes());
        whole.extend(self.aspect.to_le_bytes());
        for pose in &self.poses {
            whole.extend(pose.from.ticks().to_le_bytes());
            whole.extend(pose.scene.to_le_bytes());
            whole.extend(u32::from(pose.is_sure).to_le_bytes());
            whole.extend(pose.motion.numbers().iter().flat_map(|it| it.to_le_bytes()));
            let bends = pose.bends.as_flattened().iter();
            whole.extend(bends.flat_map(|it| it.to_le_bytes()));
        }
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

    /// `None` — замера ещё нет или файл испорчен: тогда его делают заново.
    pub(super) fn read(path: &Path) -> Option<Self> {
        let whole = fs::read(path).ok()?;
        let record = Self::parse(&whole);
        if record.is_some() {
            crate::used_mark::mark_as_used(path);
        } else {
            eprintln!("Замер {} испорчен и будет сделан заново", path.display());
        }
        record
    }

    fn parse(whole: &[u8]) -> Option<Self> {
        let rest = whole.strip_prefix(&MARK)?;
        let (count, rest) = rest.split_first_chunk::<4>()?;
        let (aspect, rest) = rest.split_first_chunk::<8>()?;
        let aspect = f64::from_le_bytes(*aspect);
        let (entries, extra) = rest.as_chunks::<ENTRY>();
        let is_whole = extra.is_empty() && entries.len() == u32::from_le_bytes(*count) as usize;
        if !is_whole || !aspect.is_finite() || aspect <= 0.0 {
            return None;
        }
        Some(Self {
            aspect,
            poses: entries.iter().map(read_pose).collect::<Option<_>>()?,
        })
    }
}

fn read_pose(entry: &[u8; ENTRY]) -> Option<Pose> {
    let (from, rest) = entry.split_first_chunk::<8>()?;
    let (scene, rest) = rest.split_first_chunk::<4>()?;
    let (is_sure, rest) = rest.split_first_chunk::<4>()?;
    let (motion, bends) = rest.split_first_chunk::<32>()?;
    let motion: Vec<f64> = motion
        .as_chunks::<8>()
        .0
        .iter()
        .map(|number| f64::from_le_bytes(*number))
        .collect();
    let bends = bends.as_chunks::<8>().0;
    let nodes = bends.iter().map(|node| {
        let (numbers, _) = node.as_chunks::<4>();
        [0, 1].map(|axis| f32::from_le_bytes(numbers[axis]))
    });
    let nodes: Vec<[f32; 2]> = nodes.collect();
    let is_sound = motion.iter().all(|it| it.is_finite())
        && nodes.as_flattened().iter().all(|it| it.is_finite());
    is_sound.then_some(Pose {
        from: MediaTime::from_ticks(i64::from_le_bytes(*from)),
        scene: u32::from_le_bytes(*scene),
        is_sure: u32::from_le_bytes(*is_sure) != 0,
        motion: Motion::from_numbers(motion.try_into().ok()?),
        bends: nodes.try_into().ok()?,
    })
}
