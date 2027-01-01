//! Края кадра кусками файла по десять секунд. Кусок зависит только от самого файла: клип можно
//! подрезать, а силу стабилизации менять, и считать заново ничего не придётся.
//!
//! Кусок — это папка: ролик с краями и надёжность каждого кадра. Появляется она только целиком.
use super::{
    Filmed,
    path::Edge,
    reach::{RAYS, Reach},
    rim::{Donor, RimPainter, Seen},
    watch::{Pose, Watcher},
};
use crate::{
    error::{EngineError, Result},
    films::{Film, FilmStyle, FilmWriter, OpenFilm, STEADY_RATE, film_moment},
    fingerprint::SeenFile,
    render::{
        rim::Ladder,
        study::{StudyDirection, StudyFit, StudyReader},
    },
    time::{MediaRange, MediaTime, TICKS_PER_SECOND},
    timeline::PixelSize,
    used_mark::mark_as_used,
};
use color::Profile;
use gpu::{Gpu, Size, Texture};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Растёт, когда тот же файл должен дать другие края.
const VERSION: u32 = 3;
const PART: MediaTime = MediaTime::from_ticks(10 * TICKS_PER_SECOND);
/// Дальше этого, в секундах, соседей не ищем: предметы успевают разойтись.
const FARTHEST: f64 = 1.2;
/// Через сколько секунд стоят ближние соседи и до какого расстояния они нужны. Дальних берём
/// вчетверо реже.
const NEAR_STEP: f64 = 0.1;
const NEAR: f64 = 0.4;
const FAR_EVERY: usize = 4;
/// На сколько секунд сосед теряет в весе в `e` раз.
const FADE: f64 = 0.2;
/// Длинная сторона картинки для замера и для самих краёв.
const MEASURED_SIDE: u32 = 1280;
const LONGEST_SIDE: u32 = 1920;
/// Какая доля работы уходит на замер движения.
const MEASURING: f32 = 0.25;

const FILM: &str = "film";
const TRUST: &str = "trust";
const MARK: [u8; 4] = *b"FCE1";
/// Начало описания: метка, число кадров и кривая света.
const HEAD: usize = 4 + 4 + 16;
/// Время кадра и длина каждого луча.
const ENTRY: usize = 8 + RAYS * 4;

/// Какой кусок краёв нужен.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EdgePart {
    pub source: PathBuf,
    #[serde(with = "profile_by_key")]
    pub profile: Option<Profile>,
    /// Номер десятисекундного куска файла.
    pub number: u32,
}

/// Профиль между процессами называют ключом, как и в файле проекта.
mod profile_by_key {
    use color::Profile;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<S: Serializer>(profile: &Option<Profile>, to: S) -> Result<S::Ok, S::Error> {
        profile.map(Profile::key).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Profile>, D::Error> {
        let key = Option::<String>::deserialize(from)?;
        let known = key.map(|key| {
            let unknown = || D::Error::custom(format!("Unknown color profile {key}"));
            Profile::from_key(&key).ok_or_else(unknown)
        });
        known.transpose()
    }
}

impl EdgePart {
    /// Куски, которые покрывают отрезок файла.
    pub fn covering(filmed: &Filmed) -> Vec<Self> {
        let span = filmed.span;
        let number = |at: MediaTime| (at.ticks().max(0) / PART.ticks()) as u32;
        let last = MediaTime::from_ticks((span.end.ticks() - 1).max(span.start.ticks()));
        (number(span.start)..=number(last))
            .map(|number| Self {
                source: filmed.source.clone(),
                profile: filmed.profile,
                number,
            })
            .collect()
    }

    /// Лежит ли этот кусок на полке целым, посчитанный по тому файлу, что на месте сейчас. Ходит на диск.
    pub fn is_on(&self, shelf: &Path) -> bool {
        let folder = self.folder(shelf);
        folder.is_ok_and(|folder| Edges::read_in(&folder, self).is_some())
    }

    fn span(&self) -> MediaRange {
        let edge = |number: u32| MediaTime::from_ticks(i64::from(number) * PART.ticks());
        MediaRange::new(edge(self.number), edge(self.number + 1))
    }

    /// Папка куска по тому файлу, что на месте сейчас. Ходит на диск.
    fn folder(&self, shelf: &Path) -> Result<PathBuf> {
        Ok(self.folder_by(&SeenFile::of(&self.source)?, shelf))
    }

    /// Папка куска по файлу, каким его видели раньше.
    fn folder_by(&self, file: &SeenFile, shelf: &Path) -> PathBuf {
        let mut name = file.print();
        name.add(&VERSION.to_le_bytes());
        name.add(format!("{:?}", self.profile).as_bytes());
        name.add(&self.number.to_le_bytes());
        shelf.join(name.name())
    }
}

/// Где взять края одного кадра.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RimFrame {
    pub(crate) film: Arc<Path>,
    /// Номер куска файла: соседние куски читаются разными читателями.
    pub(crate) part: u32,
    pub(crate) ladder: Ladder,
    /// Момент ролика с краями.
    pub(crate) moment: MediaTime,
}

/// Кадр куска и то, насколько его краям можно верить.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    from: MediaTime,
    reach: Reach,
}

/// Готовый кусок.
#[derive(Clone, Debug)]
pub(super) struct Edges {
    film: Arc<Path>,
    part: u32,
    ladder: Ladder,
    frames: Vec<Entry>,
}

impl Edges {
    /// `None` — такого куска ещё нет.
    pub(super) fn read(shelf: &Path, part: &EdgePart) -> Option<Self> {
        Self::read_in(&part.folder(shelf).ok()?, part)
    }

    /// То же, когда папка уже названа.
    fn read_in(folder: &Path, part: &EdgePart) -> Option<Self> {
        let film = folder.join(FILM);
        let about = fs::read(folder.join(TRUST)).ok()?;
        let has_film = fs::metadata(&film).is_ok_and(|film| film.is_file() && film.len() > 0);
        has_film.then(|| Self::parse(&about, film.into(), part.number))?
    }

    /// Края кадра, который начался в момент `from`. `None` — такого кадра в куске нет.
    pub(super) fn at(&self, from: MediaTime) -> Option<Edge> {
        let place = self
            .frames
            .binary_search_by_key(&from, |edge| edge.from)
            .ok()?;
        let rim = RimFrame {
            film: self.film.clone(),
            part: self.part,
            ladder: self.ladder,
            moment: film_moment(place),
        };
        Some(Edge {
            rim,
            reach: self.frames[place].reach.clone(),
        })
    }

    /// Уборка кеша первым выбрасывает то, чем дольше не пользовались.
    fn mark_as_used(&self) {
        mark_as_used(&self.film.with_file_name(TRUST));
    }

    fn bytes(ladder: Ladder, frames: &[Entry]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEAD + frames.len() * ENTRY);
        bytes.extend(MARK);
        bytes.extend((frames.len() as u32).to_le_bytes());
        for number in [ladder.white, ladder.bend] {
            bytes.extend(number.to_le_bytes());
        }
        for edge in frames {
            bytes.extend(edge.from.ticks().to_le_bytes());
            for ray in edge.reach.0.iter() {
                bytes.extend(ray.to_le_bytes());
            }
        }
        bytes
    }

    fn parse(bytes: &[u8], film: Arc<Path>, part: u32) -> Option<Self> {
        let (head, entries) = bytes.split_at_checked(HEAD)?;
        let number = |bytes: &[u8]| bytes.try_into().ok().map(f64::from_le_bytes);
        let count = u32::from_le_bytes(head[4..8].try_into().ok()?) as usize;
        if head[..4] != MARK || entries.len() != count * ENTRY {
            return None;
        }
        let ladder = Ladder {
            white: number(&head[8..16])?,
            bend: number(&head[16..24])?,
        };
        let frames = entries.as_chunks::<ENTRY>().0.iter().map(|entry| {
            let from = i64::from_le_bytes(entry[..8].try_into().ok()?);
            let rays = entry[8..].as_chunks::<4>().0;
            let reach = Reach(Arc::new(std::array::from_fn(|ray| {
                f32::from_le_bytes(rays[ray])
            })));
            Some(Entry {
                from: MediaTime::from_ticks(from),
                reach,
            })
        });
        Some(Self {
            film,
            part,
            ladder,
            frames: frames.collect::<Option<Vec<_>>>()?,
        })
    }
}

/// Края отрезка.
pub(super) enum Rims {
    /// По одному на кадр.
    Ready(Vec<Option<Edge>>),
    /// Кусков, которых для этого ещё нет. Пока готово не всё, картинку приближают как раньше, иначе приближение менялось бы с каждым новым куском.
    Lacking(Vec<EdgePart>),
}

/// Края всех кадров `poses`.
pub(super) fn edges_of(
    shelf: &Path,
    filmed: &Filmed,
    poses: &[Pose],
    is_wanted: &mut dyn FnMut() -> bool,
) -> Result<Rims> {
    let parts = EdgePart::covering(filmed);
    let mut ready: Vec<Option<Edges>> = Vec::with_capacity(parts.len());
    for part in &parts {
        if !is_wanted() {
            return Err(EngineError::Cancelled);
        }
        ready.push(Edges::read(shelf, part));
    }
    if ready.iter().any(Option::is_none) {
        let numbered = parts.into_iter().zip(&ready);
        let missing = numbered.filter(|(_, edges)| edges.is_none());
        return Ok(Rims::Lacking(missing.map(|(part, _)| part).collect()));
    }
    for edges in ready.iter().flatten() {
        edges.mark_as_used();
    }
    let edge_at = |pose: &Pose| ready.iter().flatten().find_map(|part| part.at(pose.from));
    Ok(Rims::Ready(poses.iter().map(edge_at).collect()))
}

/// Кладёт кусок с готовым роликом `film`: для проверок, где кодировать нельзя.
#[cfg(test)]
pub(super) fn keep_ready(shelf: &Path, part: &EdgePart, film: &Path, moments: &[MediaTime]) {
    let folder = part.folder(shelf).expect("файл на месте");
    let probes = [[1.0 + 2.0 * super::rim::MARGIN as f32, 0.0]; super::reach::PROBES];
    let ladder = Ladder {
        white: 1.0,
        bend: 1.0,
    };
    let entries: Vec<Entry> = moments
        .iter()
        .map(|from| Entry {
            from: *from,
            reach: Reach::trusted(&probes),
        })
        .collect();
    fs::create_dir_all(&folder).expect("папка создана");
    fs::copy(film, folder.join(FILM)).expect("ролик скопирован");
    fs::write(folder.join(TRUST), Edges::bytes(ladder, &entries)).expect("описание записано");
}

/// Папка, которую удалят, если её не довели до конца.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        // После успешного переименования папки уже нет.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Считает один кусок и кладёт его в папку `shelf`.
///
/// ВНИМАНИЕ: только в отдельном свежем процессе, и один кусок на процесс: здесь работает кодер
/// видеокарты, см. [`crate::export`].
pub fn make_edges(
    gpu: &Gpu,
    shelf: &Path,
    part: &EdgePart,
    style: FilmStyle,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let open = |path: &Path, size, rate| -> Result<Box<dyn Film>> {
        let writer = FilmWriter::create_by(gpu.clone(), path, size, &style.into(), rate)?;
        Ok(Box::new(writer))
    };
    edge_part(gpu, (shelf, part), &open, cancel, progress)
}

/// То же, но чем писать ролик, решает `open`: проверкам кодер видеокарты недоступен.
pub(crate) fn edge_part(
    gpu: &Gpu,
    (shelf, part): (&Path, &EdgePart),
    open: OpenFilm<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let file = SeenFile::of(&part.source)?;
    let target = part.folder_by(&file, shelf);
    // Папка могла остаться и от испорченного куска. Назови его готовым — и ждали бы его вечно: читатель такому не верит.
    if Edges::read_in(&target, part).is_some() {
        return Ok(());
    }
    let failure = |error: std::io::Error| EngineError::Output {
        path: target.clone(),
        reason: error.to_string(),
    };
    let unfinished = Unfinished(target.with_extension(format!("{}.part", std::process::id())));
    fs::create_dir_all(&unfinished.0).map_err(failure)?;
    let mut watch = |share: f32| {
        progress(share);
        if cancel.load(Ordering::Relaxed) {
            Err(EngineError::Cancelled)
        } else {
            Ok(())
        }
    };
    let film = unfinished.0.join(FILM);
    let (ladder, frames) = film_edges(gpu, part, &film, open, &mut watch)?;
    fs::write(unfinished.0.join(TRUST), Edges::bytes(ladder, &frames)).map_err(failure)?;
    settle(&unfinished.0, &target, (part, &file))
}

/// Ставит дописанный кусок на место. Файл с тех пор заменили — не ставит: края в нём о прежнем.
fn settle(written: &Path, target: &Path, (part, file): (&EdgePart, &SeenFile)) -> Result<()> {
    file.check()?;
    if Edges::read_in(target, part).is_some() {
        // Пока считали, тот же кусок достроил другой процесс.
        return Ok(());
    }
    let failure = |error: std::io::Error| EngineError::Output {
        path: target.to_owned(),
        reason: error.to_string(),
    };
    if target.is_dir() {
        fs::remove_dir_all(target).map_err(failure)?;
    }
    fs::rename(written, target).map_err(failure)?;
    // Готовым называют то, что прочтёт и читатель.
    let is_whole = Edges::read_in(target, part).is_some();
    is_whole
        .then_some(())
        .ok_or_else(|| failure(std::io::Error::other("the part is not whole")))
}

type Watch<'a> = &'a mut dyn FnMut(f32) -> Result<()>;

fn film_edges(
    gpu: &Gpu,
    part: &EdgePart,
    film: &Path,
    open: OpenFilm<'_>,
    watch: Watch<'_>,
) -> Result<(Ladder, Vec<Entry>)> {
    let own = part.span();
    let around = MediaTime::from_secs_f64(FARTHEST);
    let span = MediaRange::new(
        own.start.saturating_sub(around).max(MediaTime::ZERO),
        own.end.saturating_add(around),
    );
    // Один и тот же читатель проходит отрезок дважды и закрывается последним: после закрытого декодера кодер не открыть (`ff::video_block`).
    let opened = StudyReader::open(
        gpu.clone(),
        part.source.clone(),
        part.profile,
        StudyDirection::Later,
        span.start,
        StudyFit::Longest(MEASURED_SIDE),
    )?;
    let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
    let poses = poses(gpu, &mut reader, span, &mut |share| {
        watch(share * MEASURING)
    })?;
    let is_own = |pose: &Pose| own.start <= pose.from && pose.from < own.end;
    if !poses.iter().any(is_own) {
        return Err(EngineError::NothingToTrack);
    }
    let size = even_size(reader.native_size(LONGEST_SIDE));
    let painter = RimPainter::new(gpu.clone(), Size::new(size.width, size.height))?;
    let canvas = painter.canvas_size();
    let canvas = PixelSize {
        width: canvas.width,
        height: canvas.height,
    };
    let mut writer = open(film, canvas, STEADY_RATE)?;
    let mut line = Line::new(&poses);
    let mut edges = Vec::new();
    let mut ladder = None;
    for now in (0..poses.len()).filter(|now| is_own(&poses[*now])) {
        watch(MEASURING + (1.0 - MEASURING) * now as f32 / poses.len() as f32)?;
        line.fill(now, &painter, &mut |pose| {
            let coded = reader.coded(pose.from, size)?;
            let (picture, own) = coded.ok_or(EngineError::NothingToTrack)?;
            ladder = Some(own);
            Ok(picture)
        })?;
        let rim = painter.paint(line.seen(now)?, &line.donors(now))?;
        writer.add(&rim.canvas)?;
        edges.push(Entry {
            from: poses[now].from,
            reach: rim.reach,
        });
    }
    writer.finish()?;
    drop(reader);
    Ok((ladder.ok_or(EngineError::NothingToTrack)?, edges))
}

/// Кодер принимает только чётные стороны.
fn even_size(size: PixelSize) -> PixelSize {
    let even = |side: u32| (side / 2 * 2).max(2);
    PixelSize {
        width: even(size.width),
        height: even(size.height),
    }
}

/// Движение камеры по отрезку, где файл кончается раньше, — до его конца.
fn poses(
    gpu: &Gpu,
    reader: &mut StudyReader,
    span: MediaRange,
    watch: Watch<'_>,
) -> Result<Vec<Pose>> {
    let mut watcher = Watcher::new(gpu.clone(), reader.size())?;
    let whole = span.duration().as_secs_f64();
    reader.walk(span, |frame| {
        watcher.see(frame.from, &frame.picture)?;
        let passed = frame.from.saturating_sub(span.start).as_secs_f64();
        watch((passed / whole).clamp(0.0, 1.0) as f32)
    })?;
    watcher.finish()
}

/// Кадр, который прошёл мимо читателя.
struct Passed {
    seen: Seen,
    /// Есть только у тех, кто сам служит соседом: картинки занимают почти всю память.
    picture: Option<Texture>,
}

/// Кадры вокруг нынешнего: читатель идёт вперёд, а соседи нужны с обеих сторон.
struct Line<'a> {
    poses: &'a [Pose],
    /// Через сколько кадров стоят ближние соседи.
    step: usize,
    passed: VecDeque<Passed>,
    /// Номер первого из них.
    first: usize,
}

impl<'a> Line<'a> {
    fn new(poses: &'a [Pose]) -> Self {
        let seconds = |pose: &Pose| pose.from.as_secs_f64();
        let whole = seconds(&poses[poses.len() - 1]) - seconds(&poses[0]);
        let pace = whole / (poses.len() - 1).max(1) as f64;
        let step = (NEAR_STEP / pace.max(1e-3)).round().max(1.0) as usize;
        Self {
            poses,
            step,
            passed: VecDeque::new(),
            first: 0,
        }
    }

    fn away(&self, one: usize, other: usize) -> f64 {
        (self.poses[one].from.as_secs_f64() - self.poses[other].from.as_secs_f64()).abs()
    }

    /// Соседи стоят на общей для всех кадров решётке: тогда у соседних кадров края собраны из
    /// одних и тех же картинок и не мерцают.
    fn is_on_grid(&self, frame: usize) -> bool {
        frame.is_multiple_of(self.step)
    }

    fn is_donor(&self, now: usize, other: usize) -> bool {
        let (pose, own) = (&self.poses[other], &self.poses[now]);
        let is_far = other.is_multiple_of(self.step * FAR_EVERY);
        let reach = if is_far { FARTHEST } else { NEAR };
        now != other
            && self.is_on_grid(other)
            && self.away(now, other) <= reach
            && pose.is_sure
            && pose.scene == own.scene
    }

    /// Читает вперёд до последнего соседа кадра `now` и забывает тех, кто больше не нужен.
    fn fill(
        &mut self,
        now: usize,
        painter: &RimPainter,
        read: &mut dyn FnMut(&Pose) -> Result<Texture>,
    ) -> Result<()> {
        while self.first < now && self.away(self.first, now) > FARTHEST {
            // Кадры до первого соседа вовсе не читались: тогда забывать нечего.
            self.passed.pop_front();
            self.first += 1;
        }
        loop {
            let next = self.first + self.passed.len();
            if next >= self.poses.len() || (next > now && self.away(next, now) > FARTHEST) {
                return Ok(());
            }
            let pose = &self.poses[next];
            let picture = read(pose)?;
            let seen = painter.see(&picture, pose.clone())?;
            self.passed.push_back(Passed {
                seen,
                picture: self.is_on_grid(next).then_some(picture),
            });
        }
    }

    fn seen(&self, now: usize) -> Result<&Seen> {
        let passed = now
            .checked_sub(self.first)
            .and_then(|place| self.passed.get(place));
        passed
            .map(|passed| &passed.seen)
            .ok_or(EngineError::NothingToTrack)
    }

    fn donors(&self, now: usize) -> Vec<Donor<'_>> {
        let numbered = (self.first..).zip(&self.passed);
        numbered
            .filter(|(other, _)| self.is_donor(now, *other))
            .filter_map(|(other, passed)| {
                Some(Donor {
                    seen: &passed.seen,
                    picture: passed.picture.as_ref()?,
                    weight: (-self.away(now, other) / FADE).exp(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{replace_file, seconds};

    /// Кусок дописан, а ролик с тех пор заменили: на полку он не ложится. Ролик прежний — встаёт и на место испорченного.
    #[test]
    fn edges_of_a_replaced_file_do_not_reach_the_shelf() {
        let home = std::env::temp_dir().join(format!("fasticreator-settle-{}", std::process::id()));
        fs::create_dir_all(&home).expect("папка создана");
        let (source, other) = (home.join("street.mp4"), home.join("other.mp4"));
        fs::write(&source, "video").expect("ролик записан");
        fs::write(&other, "another video").expect("ролик записан");
        let part = EdgePart {
            source: source.clone(),
            profile: None,
            number: 0,
        };
        let shelf = home.join("edges");
        // Готовый кусок делает помощник проверок, а мы уносим его, будто он только что дописан.
        let written = || {
            keep_ready(&home.join("other shelf"), &part, &other, &[seconds(0.0)]);
            part.folder(&home.join("other shelf"))
                .expect("файл на месте")
        };
        let ready = written();
        let file = SeenFile::of(&source).expect("файл на месте");
        let target = part.folder_by(&file, &shelf);
        fs::create_dir_all(&target).expect("папка создана");
        fs::write(target.join(TRUST), "rubbish").expect("описание испорчено");
        assert_eq!(settle(&ready, &target, (&part, &file)), Ok(()));
        assert!(Edges::read(&shelf, &part).is_some());

        fs::remove_dir_all(&target).expect("кусок убран");
        let ready = written();
        replace_file(&source, &other);
        assert_eq!(
            settle(&ready, &target, (&part, &file)),
            Err(EngineError::SourceChanged(source.clone()))
        );
        assert!(!target.exists() && Edges::read(&shelf, &part).is_none());
        fs::remove_dir_all(home).expect("папка убрана");
    }
}
