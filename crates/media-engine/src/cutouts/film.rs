//! Плёнка с маской: кадры дописываются в конец файла, и готовые видны сразу, хотя работа ещё идёт.
//!
//! Маска почти вся из одинаковых мест, поэтому кадр поделён на клетки 8 × 8: пустая и сплошная клетка
//! занимают два бита, остальные лежат как есть, без потерь.
use super::scouts::IsWanted;
use crate::{
    error::{EngineError, Result},
    time::{MediaRange, MediaTime},
    used_mark::mark_as_used,
};
use std::{
    collections::BTreeMap,
    fs::{File, TryLockError},
    io::{self, Seek, SeekFrom, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Сколько ждать того, кто пишет в плёнку сейчас. Не настройка: свои отпускают её между двумя кадрами, и дольше всего при этом загружается сеть. Не отпустили
/// и за минуту — там не заминка, а чужая работа или забытый замок, и ждать его можно вечно.
const LETS_GO_WITHIN: Duration = Duration::from_secs(60);
/// Как часто смотреть, не отпустили ли. О чужом замке никто не звонит.
const LOOKS_EVERY: Duration = Duration::from_millis(20);

pub(super) const MARK: [u8; 8] = *b"FCCUT001";
const TILE: usize = 8;
const TILE_POINTS: usize = TILE * TILE;
/// Перед кадром: начало и конец, стороны, длина и сумма для проверки.
pub(super) const HEADER: usize = 32;
/// Больше стороны у кадра не бывает: испорченный заголовок не должен занять всю память.
const LONGEST_SIDE: u32 = 16_384;

/// Начало и конец времени у первого и последнего кадра файла.
pub(super) const BEFORE_ALL: MediaTime = MediaTime::from_ticks(i64::MIN);
pub(super) const AFTER_ALL: MediaTime = MediaTime::from_ticks(i64::MAX);

/// Маска одного кадра: байт на точку, 255 — предмет.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cover {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) points: Vec<u8>,
}

impl Cover {
    /// Та же форма мельче: длинная сторона — не меньше `longest`. Точка — среднее по своему квадрату.
    pub(crate) fn shrunk(self, longest: u32) -> Self {
        let factor = self.width.max(self.height) / longest.max(1);
        if factor < 2 {
            return self;
        }
        let (width, height) = (self.width.div_ceil(factor), self.height.div_ceil(factor));
        let (step, own) = (factor as usize, self.width as usize);
        let mut points = Vec::with_capacity((width * height) as usize);
        for rows in self.points.chunks(own * step) {
            let mut sums = vec![[0_u32; 2]; width as usize];
            for row in rows.chunks(own) {
                for (sum, part) in sums.iter_mut().zip(row.chunks(step)) {
                    sum[0] += part.iter().map(|point| u32::from(*point)).sum::<u32>();
                    sum[1] += part.len() as u32;
                }
            }
            points.extend(
                sums.iter()
                    .map(|[sum, count]| (sum / (*count).max(1)) as u8),
            );
        }
        Self {
            width,
            height,
            points,
        }
    }

    /// Квадрат, в котором предмета нет.
    pub(crate) fn empty(side: u32) -> Self {
        Self {
            width: side,
            height: side,
            points: vec![0; (side * side) as usize],
        }
    }

    /// Та же форма квадратом с другой стороной: у сетей она бывает разная.
    pub(super) fn resized(self, side: u32) -> Self {
        if [self.width, self.height] == [side; 2] {
            return self;
        }
        let from = |place: u32, whole: u32| (2 * place + 1) * whole / (2 * side);
        let points = (0..side * side).map(|place| {
            let (column, row) = (
                from(place % side, self.width),
                from(place / side, self.height),
            );
            self.points[(row * self.width + column) as usize]
        });
        Self {
            width: side,
            height: side,
            points: points.collect(),
        }
    }

    /// Клеток в строке и в столбце; крайние бывают неполными.
    const fn tiles(width: u32, height: u32) -> [usize; 2] {
        [
            (width as usize).div_ceil(TILE),
            (height as usize).div_ceil(TILE),
        ]
    }

    pub(super) fn pack(&self) -> Vec<u8> {
        let [across, down] = Self::tiles(self.width, self.height);
        let mut kinds = vec![0_u8; (across * down).div_ceil(4)];
        let mut soft = Vec::new();
        for number in 0..across * down {
            let tile = self.tile(number % across, number / across);
            let kind = match tile[0] {
                0 if tile == [0; TILE_POINTS] => EMPTY,
                255 if tile == [255; TILE_POINTS] => FULL,
                _ => {
                    soft.extend(tile);
                    SOFT
                }
            };
            kinds[number / 4] |= kind << (number % 4 * 2);
        }
        kinds.extend(soft);
        kinds
    }

    /// За краем кадра повторяется крайняя точка, чтобы сплошная клетка осталась сплошной.
    fn tile(&self, column: usize, row: usize) -> [u8; TILE_POINTS] {
        let (width, height) = (self.width as usize, self.height as usize);
        std::array::from_fn(|place| {
            let x = (column * TILE + place % TILE).min(width - 1);
            let y = (row * TILE + place / TILE).min(height - 1);
            self.points[y * width + x]
        })
    }

    /// `None` — данные не сходятся с размером.
    pub(super) fn unpack(width: u32, height: u32, packed: &[u8]) -> Option<Self> {
        let [across, down] = Self::tiles(width, height);
        let (kinds, soft) = packed.split_at_checked((across * down).div_ceil(4))?;
        let mut soft = soft.as_chunks::<TILE_POINTS>().0.iter();
        let mut points = vec![0; width as usize * height as usize];
        for number in 0..across * down {
            let kind = kinds[number / 4] >> (number % 4 * 2) & 3;
            let tile = match kind {
                EMPTY => continue,
                FULL => &[255; TILE_POINTS],
                _ => soft.next()?,
            };
            let (left, top) = (number % across * TILE, number / across * TILE);
            let seen = TILE.min(width as usize - left);
            for line in 0..TILE.min(height as usize - top) {
                let start = (top + line) * width as usize + left;
                points[start..start + seen].copy_from_slice(&tile[line * TILE..][..seen]);
            }
        }
        Some(Self {
            width,
            height,
            points,
        })
    }
}

const EMPTY: u8 = 0;
const FULL: u8 = 1;
const SOFT: u8 = 2;

/// Где в файле лежит кадр.
#[derive(Clone, Copy, Debug)]
struct Entry {
    until: MediaTime,
    width: u32,
    height: u32,
    /// Начало самих точек.
    start: u64,
    length: u32,
    sum: u32,
}

/// Кадр, который не прочесть. По месту в файле его отличают от нового с тем же началом.
#[derive(Clone, Copy, Debug)]
pub(super) struct Damaged {
    from: i64,
    start: u64,
}

/// Оглавление: по нему видно, какие кадры уже готовы.
#[derive(Debug, Default)]
struct Index {
    entries: BTreeMap<i64, Entry>,
    /// Докуда файл прочитан.
    end: u64,
}

impl Index {
    /// Дочитывает заголовки новых кадров. Недописанный кадр в конце не считается.
    fn catch_up(&mut self, file: &File) -> io::Result<()> {
        let whole = file.metadata()?.len();
        if self.end == 0 {
            let mut mark = [0; MARK.len()];
            if whole < MARK.len() as u64 {
                return Ok(());
            }
            file.read_exact_at(&mut mark, 0)?;
            if mark != MARK {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.end = MARK.len() as u64;
        }
        while self.end + HEADER as u64 <= whole {
            let mut header = [0; HEADER];
            file.read_exact_at(&mut header, self.end)?;
            let (from, entry) =
                Entry::read(&header, self.end + HEADER as u64).ok_or(io::ErrorKind::InvalidData)?;
            let next = entry.start + u64::from(entry.length);
            if next > whole {
                break;
            }
            self.entries.insert(from.ticks(), entry);
            self.end = next;
        }
        Ok(())
    }

    fn at(&self, moment: MediaTime) -> Option<(MediaTime, &Entry)> {
        let (from, entry) = self.entries.range(..=moment.ticks()).next_back()?;
        (moment < entry.until).then_some((MediaTime::from_ticks(*from), entry))
    }

    /// Забывает кадры отрезка, которые не прочесть, и отвечает, какие. На диске они остаются: новый с тем же началом допишут в конец, и виден будет он.
    fn forget_damaged(
        &mut self,
        file: &File,
        span: MediaRange,
        is_wanted: IsWanted<'_>,
    ) -> Result<Vec<Damaged>> {
        let ahead = self.entries.range(..span.end.ticks());
        let own = ahead.filter(|(_, entry)| entry.until > span.start);
        let mut packed = Vec::new();
        let mut damaged = Vec::new();
        for (from, entry) in own {
            if !is_wanted() {
                return Err(EngineError::Cancelled);
            }
            if entry.read_into(&mut packed, file).is_err() {
                damaged.push(Damaged {
                    from: *from,
                    start: entry.start,
                });
            }
        }
        self.forget(&damaged);
        Ok(damaged)
    }

    /// Забывает эти кадры, если их ещё не переписали.
    fn forget(&mut self, damaged: &[Damaged]) {
        for own in damaged {
            let known = self.entries.get(&own.from);
            if known.is_some_and(|known| known.start == own.start) {
                self.entries.remove(&own.from);
            }
        }
    }

    /// Первый момент отрезка, для которого кадра нет.
    fn first_gap(&self, span: MediaRange) -> Option<MediaTime> {
        let mut moment = span.start;
        while moment < span.end {
            match self.at(moment) {
                Some((_, entry)) => moment = entry.until,
                None => return Some(moment),
            }
        }
        None
    }
}

impl Entry {
    fn read(header: &[u8; HEADER], start: u64) -> Option<(MediaTime, Self)> {
        let long = |at: usize| Some(i64::from_le_bytes(*header[at..].first_chunk::<8>()?));
        let short = |at: usize| Some(u32::from_le_bytes(*header[at..].first_chunk::<4>()?));
        let half = |at: usize| Some(u16::from_le_bytes(*header[at..].first_chunk::<2>()?));
        let (from, until) = (long(0)?, long(8)?);
        let (width, height) = (u32::from(half(16)?), u32::from(half(18)?));
        let is_sound = from < until
            && [width, height]
                .iter()
                .all(|side| (1..=LONGEST_SIDE).contains(side));
        is_sound.then_some((
            MediaTime::from_ticks(from),
            Self {
                until: MediaTime::from_ticks(until),
                width,
                height,
                start,
                length: short(20)?,
                sum: short(24)?,
            },
        ))
    }

    /// Читает сложенный кадр и сверяет сумму.
    fn read_into(&self, packed: &mut Vec<u8>, file: &File) -> io::Result<()> {
        packed.resize(self.length as usize, 0);
        file.read_exact_at(packed, self.start)?;
        if sum(packed) == self.sum {
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    fn load(&self, file: &File) -> io::Result<Cover> {
        let mut packed = Vec::new();
        self.read_into(&mut packed, file)?;
        let cover = Cover::unpack(self.width, self.height, &packed);
        cover.ok_or_else(|| io::ErrorKind::InvalidData.into())
    }
}

/// Сумма для проверки: ловит кадр, который записался не до конца.
fn sum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |sum: u32, byte| {
        (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}

/// Плёнка для чтения. Новые кадры появляются в ней после [`Self::catch_up`].
///
/// Испорченное она не чинит и не убирает: в этот миг плёнку может дописывать кто-то другой, и убранной оказалась бы и его работа.
pub(crate) struct OpenFilm {
    path: PathBuf,
    file: File,
    index: Index,
}

impl OpenFilm {
    /// `None` — её ещё нет или она испорчена вся. Такую начнёт заново тот, кто возьмётся писать.
    pub(crate) fn open(path: &Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let mut film = Self {
            path: path.to_owned(),
            file,
            index: Index::default(),
        };
        mark_as_used(path);
        film.catch_up().then_some(film)
    }

    /// Замечает кадры, которые дописали с прошлого раза. `false` — плёнка испорчена.
    pub(crate) fn catch_up(&mut self) -> bool {
        match self.index.catch_up(&self.file) {
            Ok(()) => true,
            Err(error) => {
                self.tell(&error);
                false
            }
        }
    }

    /// Когда виден кадр, который стоит на экране в этот момент файла.
    pub(crate) fn seen_at(&self, moment: MediaTime) -> Option<MediaRange> {
        let (from, entry) = self.index.at(moment)?;
        Some(MediaRange::new(from, entry.until))
    }

    /// Маска кадра, который виден в этот момент файла. `None` — её ещё нет, а [`EngineError::FilmDamaged`] — есть, но не прочесть.
    pub(crate) fn cover_at(&self, moment: MediaTime) -> Result<Option<Cover>> {
        let entry = self.index.at(moment).map(|(_, entry)| entry);
        let cover = entry.map(|entry| entry.load(&self.file)).transpose();
        cover.map_err(|error| {
            self.tell(&error);
            EngineError::FilmDamaged(self.path.clone())
        })
    }

    /// Готов ли весь отрезок. Верит оглавлению: сами кадры сверяет [`forget_damaged`](Self::forget_damaged).
    pub(crate) fn covers(&self, span: MediaRange) -> bool {
        self.index.first_gap(span).is_none()
    }

    /// Сверяет кадры отрезка и забывает те, что не прочесть: их нет всё равно что не было. Отвечает, какие.
    pub(super) fn forget_damaged(
        &mut self,
        span: MediaRange,
        is_wanted: IsWanted<'_>,
    ) -> Result<Vec<Damaged>> {
        self.index.forget_damaged(&self.file, span, is_wanted)
    }

    fn tell(&self, error: &io::Error) {
        eprintln!("Плёнка маски {} испорчена: {error}", self.path.display());
    }
}

/// Плёнка, которую дописывают. Пишет в неё кто-то один.
pub(super) struct FilmWriter {
    path: PathBuf,
    file: File,
    index: Index,
}

impl FilmWriter {
    /// Открывает плёнку вместе со всем, что в ней уже есть. Пишет в неё кто-то другой — ждёт его, пока она нужна, но не вечно: тогда [`EngineError::FilmBusy`].
    pub(super) fn open(path: &Path, is_wanted: IsWanted<'_>) -> Result<Self> {
        Self::open_within(path, is_wanted, LETS_GO_WITHIN)
    }

    fn open_within(path: &Path, is_wanted: IsWanted<'_>, patience: Duration) -> Result<Self> {
        let failure = |error: io::Error| output_error(path, &error);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(failure)?;
        }
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(failure)?;
        let mut deadline = Instant::now() + patience;
        while let Err(error) = file.try_lock() {
            if let TryLockError::Error(error) = error {
                return Err(failure(error));
            }
            let asked = Instant::now();
            if !is_wanted() {
                return Err(EngineError::Cancelled);
            }
            // Пока отвечали, работа могла стоять на паузе: тому, кто держит плёнку, это не в вину.
            deadline += asked.elapsed();
            if Instant::now() >= deadline {
                return Err(EngineError::FilmBusy(path.to_owned()));
            }
            std::thread::sleep(LOOKS_EVERY);
        }
        let mut writer = Self {
            path: path.to_owned(),
            file,
            index: Index::default(),
        };
        writer.restore().map_err(failure)?;
        Ok(writer)
    }

    /// Убирает недописанный хвост, а испорченную плёнку начинает заново.
    fn restore(&mut self) -> io::Result<()> {
        if let Err(error) = self.index.catch_up(&self.file) {
            if error.kind() != io::ErrorKind::InvalidData {
                return Err(error);
            }
            eprintln!(
                "Плёнка маски {} начата заново: {error}",
                self.path.display()
            );
            self.index = Index::default();
        }
        self.file.set_len(self.index.end)?;
        self.file.seek(SeekFrom::End(0))?;
        if self.index.end == 0 {
            self.file.write_all(&MARK)?;
            self.index.end = MARK.len() as u64;
        }
        Ok(())
    }

    pub(super) fn has(&self, moment: MediaTime) -> bool {
        self.index.at(moment).is_some()
    }

    #[cfg(test)]
    pub(super) fn covers(&self, span: MediaRange) -> bool {
        self.index.first_gap(span).is_none()
    }

    /// Этих кадров всё равно что нет: их напишут снова.
    pub(super) fn forget(&mut self, damaged: &[Damaged]) {
        self.index.forget(damaged);
    }

    /// `None` — кадра ещё нет, а [`EngineError::FilmDamaged`] — есть, но не прочесть.
    pub(super) fn cover_at(&self, moment: MediaTime) -> Result<Option<Cover>> {
        let entry = self.index.at(moment).map(|(_, entry)| entry);
        let cover = entry.map(|entry| entry.load(&self.file)).transpose();
        cover.map_err(|error| {
            eprintln!("Плёнка маски {} испорчена: {error}", self.path.display());
            EngineError::FilmDamaged(self.path.clone())
        })
    }

    /// Дописывает кадр. Прежний кадр с тем же началом больше не виден.
    pub(super) fn add(&mut self, seen: MediaRange, cover: &Cover) -> Result<()> {
        let packed = cover.pack();
        self.append(seen, [cover.width, cover.height], &packed)
            .map_err(|error| output_error(&self.path, &error))
    }

    /// Растягивает готовый кадр до края времени: дальше в файле кадров нет.
    pub(super) fn stretch(&mut self, moment: MediaTime, to: MediaTime) -> Result<()> {
        let Some((from, entry)) = self.index.at(moment).map(|(from, entry)| (from, *entry)) else {
            return Ok(());
        };
        let seen = if to < from {
            MediaRange::new(to, from)
        } else {
            MediaRange::new(from, to)
        };
        let again = || {
            let mut packed = vec![0; entry.length as usize];
            self.file.read_exact_at(&mut packed, entry.start)?;
            self.append(seen, [entry.width, entry.height], &packed)
        };
        let outcome: io::Result<()> = { again }();
        outcome.map_err(|error| output_error(&self.path, &error))
    }

    fn append(&mut self, seen: MediaRange, size: [u32; 2], packed: &[u8]) -> io::Result<()> {
        let mut record = Vec::with_capacity(HEADER + packed.len());
        record.extend(seen.start.ticks().to_le_bytes());
        record.extend(seen.end.ticks().to_le_bytes());
        for side in size {
            let side = u16::try_from(side).map_err(|_| io::ErrorKind::InvalidInput)?;
            record.extend(side.to_le_bytes());
        }
        let length = u32::try_from(packed.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        record.extend(length.to_le_bytes());
        record.extend(sum(packed).to_le_bytes());
        record.resize(HEADER, 0);
        record.extend(packed);
        self.file.write_all(&record)?;
        self.index.catch_up(&self.file)
    }
}

fn output_error(path: &Path, error: &io::Error) -> EngineError {
    EngineError::Output {
        path: path.to_owned(),
        reason: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::range;
    use std::cell::{Cell, RefCell};

    fn path(name: &str) -> PathBuf {
        let own = format!("fasticreator-cutout-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(own);
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Круг с мягким краем; размер на восемь не делится.
    fn circle(middle: f64) -> Cover {
        let (width, height) = (45, 27);
        let points = (0..width * height).map(|place| {
            let (x, y) = (f64::from(place % width), f64::from(place / width));
            let far = (x - middle).hypot(y - 13.0);
            ((9.0 - far) * 80.0).clamp(0.0, 255.0) as u8
        });
        Cover {
            width,
            height,
            points: points.collect(),
        }
    }

    #[test]
    fn a_cover_survives_packing_to_the_last_point() {
        for cover in [circle(4.0), circle(22.0), circle(44.0), circle(500.0)] {
            let packed = cover.pack();
            assert_eq!(Cover::unpack(45, 27, &packed), Some(cover));
        }
        let packed = circle(22.0).pack();
        assert!(packed.len() < 45 * 27);
        assert_eq!(Cover::unpack(45, 27, &packed[..packed.len() - 1]), None);
        assert_eq!(Cover::unpack(45, 27, &[]), None);
    }

    #[test]
    fn frames_are_seen_while_the_film_is_still_written() {
        let path = path("live");
        assert!(OpenFilm::open(&path).is_none());
        let mut writer = FilmWriter::open(&path, &|| true).unwrap();
        let mut film = OpenFilm::open(&path).unwrap();
        let moment = |seconds| range(seconds, 9.0).start;
        assert_eq!(film.cover_at(moment(1.0)), Ok(None));
        // Кадры приходят от середины в обе стороны.
        writer.add(range(1.0, 1.5), &circle(10.0)).unwrap();
        writer.add(range(0.5, 1.0), &circle(5.0)).unwrap();
        assert!(film.catch_up());
        assert_eq!(film.cover_at(moment(1.2)), Ok(Some(circle(10.0))));
        assert_eq!(film.seen_at(moment(0.7)), Some(range(0.5, 1.0)));
        // Дырка — это «ещё не готово», а не соседний кадр.
        assert_eq!(film.cover_at(moment(1.5)), Ok(None));
        assert_eq!(film.cover_at(moment(0.2)), Ok(None));
        assert!(film.covers(range(0.6, 1.5)) && !film.covers(range(0.6, 1.6)));
        // Второй раз тот же кадр: виден новый.
        writer.add(range(1.0, 1.5), &circle(30.0)).unwrap();
        assert!(film.catch_up());
        assert_eq!(film.cover_at(moment(1.0)), Ok(Some(circle(30.0))));
        // Файл кончился с обеих сторон.
        writer.stretch(moment(1.0), AFTER_ALL).unwrap();
        writer.stretch(moment(0.5), BEFORE_ALL).unwrap();
        assert!(film.catch_up());
        assert!(film.covers(range(0.0, 1000.0)));
        assert_eq!(film.cover_at(moment(0.0)), Ok(Some(circle(5.0))));
        assert_eq!(film.cover_at(moment(0.6)), Ok(Some(circle(5.0))));
        std::fs::remove_file(path).unwrap();
    }

    /// Пишет кто-то один, и остальные его ждут: отпустил — берутся сами. Не отпускает — ждут не вечно, а кому плёнка больше не нужна, уходит сразу.
    #[test]
    fn a_film_is_waited_for_but_not_forever() {
        let path = path("busy");
        let busy = || Some(EngineError::FilmBusy(path.clone()));
        let within = |patience, is_wanted: IsWanted<'_>| {
            FilmWriter::open_within(&path, is_wanted, Duration::from_millis(patience))
        };
        let mut writer = FilmWriter::open(&path, &|| true).unwrap();
        writer.add(range(0.0, 1.0), &circle(10.0)).unwrap();
        assert_eq!(within(0, &|| true).err(), busy());
        assert_eq!(within(50, &|| true).err(), busy());
        let left = within(60_000, &|| false).err();
        assert_eq!(left, Some(EngineError::Cancelled));
        // Работу отложили надолго, а срок у того, кто держит, свой: паузу в него не считают.
        let asked = Cell::new(0);
        let slow = || {
            asked.set(asked.get() + 1);
            std::thread::sleep(Duration::from_millis(60));
            true
        };
        assert_eq!(within(50, &slow).err(), busy());
        assert!(asked.get() > 1, "пауза съела весь срок");

        let mut held = Some(writer);
        let asked = Cell::new(0);
        let lets_go = || {
            asked.set(asked.get() + 1);
            if asked.get() == 3 {
                held.take();
            }
            true
        };
        let lets_go = RefCell::new(lets_go);
        let next = within(60_000, &|| (lets_go.borrow_mut())()).unwrap();
        assert!(next.covers(range(0.0, 1.0)), "готовое осталось");
        std::fs::remove_file(path).unwrap();
    }

    /// Испортился один кадр: читателю он ошибка, а не дырка, соседние целы, и файл никто не трогает. Кто сверил плёнку, тот о нём забыл, а переписанный снова виден.
    #[test]
    fn a_spoiled_frame_is_told_from_a_missing_one_and_written_again() {
        let path = path("spoiled");
        let mut writer = FilmWriter::open(&path, &|| true).unwrap();
        for second in 0..3 {
            let seen = range(f64::from(second), f64::from(second + 1));
            writer.add(seen, &circle(10.0)).unwrap();
        }
        let length = circle(10.0).pack().len() + HEADER;
        let spoiled = MARK.len() + length + HEADER + 5;
        writer.file.write_all_at(&[77, 78], spoiled as u64).unwrap();
        let moment = |second: f64| range(second, 9.0).start;
        let mut film = OpenFilm::open(&path).unwrap();
        let damaged = Err(EngineError::FilmDamaged(path.clone()));
        assert_eq!(film.cover_at(moment(1.5)), damaged);
        assert_eq!(film.cover_at(moment(0.5)), Ok(Some(circle(10.0))));
        assert!(path.exists());
        // Оглавлению порча не видна.
        assert!(film.covers(range(0.0, 3.0)));
        let left = film.forget_damaged(range(0.0, 3.0), &|| false).err();
        assert_eq!(left, Some(EngineError::Cancelled));
        assert_eq!(
            film.forget_damaged(range(2.1, 3.0), &|| true)
                .unwrap()
                .len(),
            0
        );
        let found = film.forget_damaged(range(0.0, 3.0), &|| true).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(film.cover_at(moment(1.5)), Ok(None));
        assert!(!film.covers(range(0.0, 3.0)) && film.covers(range(2.0, 3.0)));

        writer.forget(&found);
        assert!(!writer.has(moment(1.5)));
        writer.add(range(1.0, 2.0), &circle(20.0)).unwrap();
        writer.forget(&found);
        assert!(writer.has(moment(1.5)), "переписанный — уже другой");
        assert!(film.catch_up());
        assert_eq!(film.cover_at(moment(1.5)), Ok(Some(circle(20.0))));
        let mut fresh = OpenFilm::open(&path).unwrap();
        let found = fresh.forget_damaged(range(0.0, 3.0), &|| true).unwrap();
        assert!(found.is_empty(), "прежний больше не виден");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn work_goes_on_after_a_crash_in_the_middle_of_a_frame() {
        let path = path("crash");
        let mut writer = FilmWriter::open(&path, &|| true).unwrap();
        writer.add(range(0.0, 1.0), &circle(10.0)).unwrap();
        writer.add(range(1.0, 2.0), &circle(20.0)).unwrap();
        drop(writer);
        let whole = std::fs::metadata(&path).unwrap().len();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_len(whole - 5).unwrap();
        let film = OpenFilm::open(&path).unwrap();
        assert!(film.covers(range(0.0, 1.0)) && !film.covers(range(0.0, 1.1)));
        let mut writer = FilmWriter::open(&path, &|| true).unwrap();
        assert!(writer.has(range(0.5, 1.0).start) && !writer.has(range(1.5, 2.0).start));
        writer.add(range(1.0, 2.0), &circle(20.0)).unwrap();
        assert!(writer.covers(range(0.0, 2.0)));
        drop(writer);
        // Чужой или испорченный файл: читать нечего, писать начинаем заново.
        std::fs::write(&path, b"something else entirely").unwrap();
        assert!(OpenFilm::open(&path).is_none());
        assert!(path.exists(), "убирает её только тот, кто пишет");
        let writer = FilmWriter::open(&path, &|| true).unwrap();
        assert!(!writer.has(range(0.5, 1.0).start));
        std::fs::remove_file(path).unwrap();
    }
}
