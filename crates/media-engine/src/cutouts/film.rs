//! Плёнка с маской: кадры дописываются в конец файла, и готовые видны сразу, хотя работа ещё идёт.
//!
//! Маска почти вся из одинаковых мест, поэтому кадр поделён на клетки 8 × 8: пустая и сплошная клетка
//! занимают два бита, остальные лежат как есть, без потерь.
use super::{beside::Beside, scouts::IsWanted};
use crate::{
    error::{EngineError, Result},
    time::{MediaRange, MediaTime},
    used_mark::mark_as_used,
};
use std::{
    collections::BTreeMap,
    fs::{File, TryLockError},
    io::{self, Seek, SeekFrom, Write},
    ops::Bound,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Сколько ждать того, кто пишет в плёнку сейчас. Не настройка: свои отпускают её между двумя кадрами, и дольше всего при этом загружается сеть. Не отпустили
/// и за минуту — там не заминка, а чужая работа или забытый замок, и ждать его можно вечно.
const LETS_GO_WITHIN: Duration = Duration::from_secs(60);
/// Как часто смотреть, не отпустили ли. О чужом замке никто не звонит.
const LOOKS_EVERY: Duration = Duration::from_millis(20);

/// Кто так не начинается, для того плёнки нет: её пишут заново.
pub(super) const MARK: [u8; 8] = *b"FCCUT002";
const TILE: usize = 8;
const TILE_POINTS: usize = TILE * TILE;
/// Перед кадром: начало и конец, стороны, длина, сумма сложенных точек и сумма всего этого.
pub(super) const HEADER: usize = 32;
/// Где в заголовке его собственная сумма: под нею всё, что перед ней.
const HEADER_SUM_AT: usize = 28;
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
    /// Дальше `end` файл не разобрать: заголовок кадра испорчен, а с ним потеряно и место следующего. Всё, что за ним, посчитают заново.
    is_broken: bool,
    /// Последний кадр лежит не весь. Его, может быть, как раз пишут, а может быть, плёнку обрезали: сама она этого не знает.
    is_unfinished: bool,
    /// Докуда файл читался, пока его не обрезали.
    longest: u64,
    /// Каким был файл, когда его дочитывали.
    read_at: Option<(u64, SystemTime)>,
}

impl Index {
    /// Дочитывает заголовки новых кадров. Недописанный кадр в конце не считается.
    fn catch_up(&mut self, file: &File) -> io::Result<()> {
        let about = file.metadata()?;
        let whole = about.len();
        if whole < self.end {
            // Плёнку обрезали или начали заново: прежние места в ней уже чужие.
            *self = Self {
                longest: self.longest,
                ..Self::default()
            };
        }
        self.read_at = Some((whole, about.modified()?));
        self.is_broken = false;
        self.is_unfinished = false;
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
            let Some((from, entry)) = Entry::read(&header, self.end + HEADER as u64) else {
                self.is_broken = true;
                break;
            };
            let next = entry.start + u64::from(entry.length);
            if next > whole {
                break;
            }
            self.entries.insert(from.ticks(), entry);
            self.end = next;
        }
        self.is_unfinished = !self.is_broken && self.end < whole;
        self.longest = self.longest.max(self.end);
        Ok(())
    }

    /// Было ли на плёнке больше, чем на ней видно: тогда кадр, которого нет, мог на ней и стоять.
    const fn has_lost_frames(&self) -> bool {
        self.is_broken || self.is_unfinished || self.end < self.longest
    }

    /// Перечитывает всё с начала, если файл с прошлого раза менялся: после починки прежние места кадров могут быть уже чужими. `false` — он всё тот же.
    fn read_again(&mut self, file: &File) -> io::Result<bool> {
        let about = file.metadata()?;
        if self.read_at == Some((about.len(), about.modified()?)) {
            return Ok(false);
        }
        *self = Self {
            longest: self.longest,
            ..Self::default()
        };
        self.catch_up(file)?;
        Ok(true)
    }

    /// Кадр, который стоит на экране в этот момент, и когда он там стоит. Два кадра разом не видны: следующий сменяет прежний, как бы долго тот ни просился.
    fn at(&self, moment: MediaTime) -> Option<(MediaRange, &Entry)> {
        let (from, entry) = self.entries.range(..=moment.ticks()).next_back()?;
        let later = (Bound::Excluded(*from), Bound::Unbounded);
        let next = self.entries.range(later).next();
        let next = next.map_or(AFTER_ALL, |(next, _)| MediaTime::from_ticks(*next));
        let seen = MediaRange::new(MediaTime::from_ticks(*from), entry.until.min(next));
        (moment < seen.end).then_some((seen, entry))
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

    /// Отрезок вместе с соседними кадрами файла. `None` — чего-то из этого ещё нет. Файл кончился — соседей там не бывает: его крайний кадр виден до конца времени.
    fn reach(&self, span: MediaRange, beside: Beside) -> Option<MediaRange> {
        const TICK: MediaTime = MediaTime::from_ticks(1);
        if self.first_gap(span).is_some() {
            return None;
        }
        let (mut last, _) = self.at(span.end.saturating_sub(TICK).max(span.start))?;
        for _ in 0..beside.after {
            if last.end >= AFTER_ALL {
                break;
            }
            (last, _) = self.at(last.end)?;
        }
        let (mut first, _) = self.at(span.start)?;
        for _ in 0..beside.before {
            if first.start <= MediaTime::ZERO {
                break;
            }
            (first, _) = self.at(first.start.saturating_sub(TICK))?;
        }
        // Крайний кадр тянется до конца времени, а нужен от него один миг.
        let end = if last.end >= AFTER_ALL {
            last.start.max(MediaTime::ZERO).saturating_add(TICK)
        } else {
            last.end
        };
        let start = first.start.max(MediaTime::ZERO);
        Some(MediaRange::new(start.min(span.start), end.max(span.end)))
    }

    /// Первый момент отрезка, для которого кадра нет.
    fn first_gap(&self, span: MediaRange) -> Option<MediaTime> {
        let mut moment = span.start;
        while moment < span.end {
            match self.at(moment) {
                Some((seen, _)) => moment = seen.end,
                None => return Some(moment),
            }
        }
        None
    }
}

impl Entry {
    /// `None` — заголовок испорчен.
    fn read(header: &[u8; HEADER], start: u64) -> Option<(MediaTime, Self)> {
        let (own, last) = header.split_at(HEADER_SUM_AT);
        if *last != sum(own).to_le_bytes() {
            return None;
        }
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

/// Сумма для проверки: ловит то, что записалось не до конца или испортилось на диске.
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

    /// После неудачи: не переписали ли плёнку с прошлого раза. `true` — переписали, и спросить стоит ещё раз.
    pub(crate) fn look_again(&mut self) -> bool {
        let looked = self.index.read_again(&self.file);
        looked.unwrap_or_else(|error| {
            self.tell(&error);
            false
        })
    }

    /// Когда виден кадр, который стоит на экране в этот момент файла.
    pub(crate) fn seen_at(&self, moment: MediaTime) -> Option<MediaRange> {
        self.index.at(moment).map(|(seen, _)| seen)
    }

    /// Маска кадра, который виден в этот момент файла. `None` — её ещё нет, а [`EngineError::FilmDamaged`] — была, но не прочесть.
    ///
    /// Кадр в хвосте, лежащем не целиком, тоже зовут испорченным, хотя его могут и дописывать. Различить их здесь нечем, а путаницы не выйдет: о маске, которую ещё считают, готовой никто
    /// не говорил, и чинить у неё нечего.
    pub(crate) fn cover_at(&self, moment: MediaTime) -> Result<Option<Cover>> {
        let entry = self.index.at(moment).map(|(_, entry)| entry);
        if entry.is_none() && self.index.has_lost_frames() {
            return Err(EngineError::FilmDamaged(self.path.clone()));
        }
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

    /// То же вместе с соседними кадрами. Отвечает, докуда они тянутся. `None` — готово не всё.
    pub(super) fn reach(&self, span: MediaRange, beside: Beside) -> Option<MediaRange> {
        self.index.reach(span, beside)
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

    /// Убирает недописанный хвост и всё, что стоит за испорченным заголовком. Файл, который начинается не так, пишет с нуля.
    fn restore(&mut self) -> io::Result<()> {
        if let Err(error) = self.index.catch_up(&self.file) {
            if error.kind() != io::ErrorKind::InvalidData {
                return Err(error);
            }
            self.index = Index::default();
        }
        if self.index.is_broken {
            let (path, end) = (self.path.display(), self.index.end);
            eprintln!("Плёнка маски {path} испорчена с байта {end}: дальше считают заново");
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
        let Some((from, entry)) = self.index.at(moment) else {
            return Ok(());
        };
        let (from, entry) = (from.start, *entry);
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
        // Время кадра — под суммой, как и точки: с чужим концом одна маска стояла бы весь ролик.
        record.extend(sum(&record).to_le_bytes());
        debug_assert_eq!(record.len(), HEADER);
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
#[path = "film_tests.rs"]
mod tests;
