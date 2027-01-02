//! Незаконченные записи: программа упала, систему выключили или окно закрылось раньше, чем дописался файл.
//!
//! Весь подтверждённый звук в таком файле есть, а размеры в заголовке отстали. Их берут из длины самого файла, и запись становится обычной.
use super::{
    draft,
    shelf::{give_name, is_named_by_us, is_working, take_name_away},
    wav::{HEADER_BYTES, LARGEST_SAMPLES, SAMPLE_BYTES, header, is_marked, rate_in},
};
use crate::{
    error::{EngineError, Result},
    time::MediaTime,
};
use free_place::FileIdentity;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Там, где замка нет, живой считают запись, которую правили недавно. Заголовок меняют каждые несколько секунд, поэтому минуты хватает с запасом. Не настройка: ошибка здесь стоит чужой записи.
const RECENTLY: Duration = Duration::from_secs(60);

/// Занятый замок спрашивают ещё раз через столько. На миг он бывает и не у того, кто пишет: соседнее окно ищет то же самое, а запускаемой программе он достаётся вместе со всеми открытыми
/// файлами. Поверить первому ответу — спрятать брошенную запись до следующего запуска. Не настройка: пишущий держит замок всё время, и ждать дольше незачем.
const ASKED_AGAIN_AFTER: Duration = Duration::from_millis(25);

/// Сколько от начала файла входит в примету. Не настройка: в мегабайт помещается первая пятёрка секунд речи, а двух одинаковых пятёрок микрофон не слышит.
const SIGN_BYTES: u64 = 1024 * 1024;

/// Примета записи: который это файл, какого размера и с чего начинается. Имя для этого не годится: под него к ответу человека может лечь и другая запись. Снаружи это строка, которую
/// незачем разбирать: её только возвращают.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordingSign(String);

impl RecordingSign {
    fn of(file: &mut File) -> io::Result<Self> {
        let mut print = Sha256::new();
        let identity = serde_json::to_vec(&FileIdentity::of(file));
        print.update(identity.map_err(io::Error::other)?);
        print.update(file.metadata()?.len().to_le_bytes());
        file.seek(SeekFrom::Start(0))?;
        let mut start = Vec::new();
        file.take(SIGN_BYTES).read_to_end(&mut start)?;
        print.update(&start);
        let bytes = print.finalize();
        Ok(Self(
            bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        ))
    }
}

/// Чем кончилась просьба о показанной записи.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfShown<T> {
    Done(T),
    /// Под этим именем лежит уже другая запись. Её не тронули.
    AnotherIsThere,
    /// Запись держит открытый проект. Её не тронули.
    InUse,
}

/// Чем кончилась просьба отложить возвращённую запись.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetAside {
    /// Теперь она лежит здесь.
    At(PathBuf),
    /// Её держит открытый проект, и имя у неё прежнее.
    InUse,
}

/// Держит ли запись открытый проект. Спрашивают вплотную к шагу, который уводит файл с места: пока чинили, сверяли и ждали диска, её могли и положить на монтаж.
pub type IsHeld<'a> = &'a dyn Fn(&Path) -> bool;

/// Запись, которую никто не дописал.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub path: PathBuf,
    /// По ней узнают, эту ли запись показывали, когда просят её вернуть или убрать.
    pub sign: RecordingSign,
    pub length: MediaTime,
    /// Когда в неё писали последний раз.
    pub written_at: SystemTime,
}

/// Файл, какой остаётся после упавшей программы: звук есть, а заголовок обещает меньше.
#[cfg(any(test, feature = "test-support"))]
pub fn leave_unfinished(folder: &Path, seconds: u32) -> PathBuf {
    const RATE: u32 = 8000;
    let path = folder.join("Voice 1 (unfinished).wav");
    let sound = 0.25f32.to_le_bytes().repeat((RATE * seconds) as usize);
    let written = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&path, [header(RATE, 0), sound].concat()));
    assert!(written.is_ok(), "{written:?}");
    path
}

/// Примета того, что лежит под этим именем прямо сейчас.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub fn sign_of(path: &Path) -> RecordingSign {
    let sign = File::open(path).and_then(|mut file| RecordingSign::of(&mut file));
    sign.unwrap()
}

/// Чем кончился поиск.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    /// Последняя первой.
    pub found: Vec<Unfinished>,
    /// Через сколько поискать ещё раз. Диск замков не умеет, а в какой-то файл писали недавно: идёт эта запись или брошена, скажет только время.
    pub look_again_in: Option<Duration>,
}

/// Незаконченные записи этой папки, последняя первой.
pub fn unfinished_in(folder: &Path) -> Result<Vec<Unfinished>> {
    look_for_unfinished(folder).map(|search| search.found)
}

/// Ищет в этой папке незаконченные записи. Папки нет — нет и записей. Идущую прямо сейчас, в этом окне или в соседнем, не называют.
pub fn look_for_unfinished(folder: &Path) -> Result<Search> {
    search(folder, Locks::of_this_system())
}

pub(super) fn search(folder: &Path, locks: Locks) -> Result<Search> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Search::default()),
        entries => entries.map_err(|error| EngineError::open(folder, error))?,
    };
    let (mut found, mut look_again_in) = (Vec::new(), None::<Duration>);
    for entry in entries {
        let path = entry
            .map_err(|error| EngineError::open(folder, error))?
            .path();
        if !is_working(&path) {
            continue;
        }
        // Один нечитаемый файл не прячет остальных.
        match look(&path, locks) {
            Ok(Seen::Unfinished(own)) => found.push(own),
            Ok(Seen::Nothing) => {}
            Ok(Seen::TooEarly(wait)) => {
                // Ждут самого свежего: к тому мигу ясно будет обо всех.
                look_again_in = Some(look_again_in.map_or(wait, |known| known.max(wait)));
            }
            Err(error) => eprintln!(
                "Незаконченную запись не прочесть: {}: {error}",
                path.display()
            ),
        }
    }
    found.sort_by_key(|own| std::cmp::Reverse(own.written_at));
    Ok(Search {
        found,
        look_again_in,
    })
}

/// Что под этим именем.
enum Seen {
    Unfinished(Unfinished),
    /// Возвращать нечего: запись идёт, пуста или писали её не мы.
    Nothing,
    /// Может быть, её ещё пишут. Ясно будет через столько.
    TooEarly(Duration),
}

fn look(path: &Path, locks: Locks) -> io::Result<Seen> {
    let mut file = File::open(path)?;
    match life_of(&file, locks)? {
        Life::Over => {}
        Life::Goes => return Ok(Seen::Nothing),
        Life::Unclear(wait) => return Ok(Seen::TooEarly(wait)),
    }
    let about = file.metadata()?;
    let written_at = about.modified()?;
    if about.len() <= u64::from(HEADER_BYTES) {
        // Сказать в неё не успели ничего. Только что заведённую ещё не заперли, поэтому свежую не трогают. Имя здесь не доказательство: стирают только файл со своей приметой.
        let is_old = written_at.elapsed().is_ok_and(|passed| passed > RECENTLY);
        let mut found = Vec::new();
        file.read_to_end(&mut found)?;
        if is_old && is_marked(&found) {
            draft::remove(path);
        }
        return Ok(Seen::Nothing);
    }
    let Some((rate, samples)) = sound_of(&mut file, about.len())? else {
        return Ok(Seen::Nothing);
    };
    Ok(Seen::Unfinished(Unfinished {
        path: path.to_owned(),
        sign: RecordingSign::of(&mut file)?,
        length: MediaTime::from_samples(samples as i64, rate),
        written_at,
    }))
}

/// Частота и число отсчётов. `None` — файл писали не мы.
fn sound_of(file: &mut File, bytes: u64) -> io::Result<Option<(u32, u64)>> {
    let mut found = [0; HEADER_BYTES as usize];
    file.read_exact(&mut found)?;
    let samples = (bytes - u64::from(HEADER_BYTES)) / u64::from(SAMPLE_BYTES);
    Ok(rate_in(&found).map(|rate| (rate, samples.min(LARGEST_SAMPLES))))
}

/// Бывает ли у живой записи замок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Locks {
    Kept,
    /// Судят по времени правки.
    Absent,
}

impl Locks {
    const fn of_this_system() -> Self {
        if cfg!(unix) { Self::Kept } else { Self::Absent }
    }
}

/// Пишут ли в файл прямо сейчас.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Life {
    Over,
    Goes,
    /// Замка здесь не бывает, а писали недавно. Ясно будет через столько: живую правят чаще.
    Unclear(Duration),
}

/// Замок при этом берём мы: пока файл открыт, второй такой же вопрос получит ответ «занят».
pub(super) fn life_of(file: &File, locks: Locks) -> io::Result<Life> {
    if locks == Locks::Kept {
        for is_last in [false, false, true] {
            match file.try_lock() {
                Ok(()) => return Ok(Life::Over),
                Err(TryLockError::WouldBlock) if is_last => return Ok(Life::Goes),
                Err(TryLockError::WouldBlock) => std::thread::sleep(ASKED_AGAIN_AFTER),
                // Диск замков не умеет.
                Err(TryLockError::Error(_)) => break,
            }
        }
    }
    let written_at = file.metadata()?.modified()?;
    // Часы диска могли и уйти вперёд: тогда файл правили только что.
    let passed = written_at.elapsed().unwrap_or_default();
    let left = RECENTLY.saturating_sub(passed);
    Ok(if left.is_zero() {
        Life::Over
    } else {
        Life::Unclear(left)
    })
}

/// Делает незаконченную запись обычной: размеры в заголовке — по настоящей длине, имя — постоянное. Отдаёт её место. У той, что стоит в проекте, имя прежнее: под новым проект бы её не нашёл. Берётся только за
/// ту, которую показывали.
pub fn restore(
    path: &Path,
    shown: &RecordingSign,
    is_held: IsHeld<'_>,
) -> Result<OfShown<PathBuf>> {
    with_dead_recording(path, |file| {
        if !is_shown(path, shown, file)? {
            return Ok(OfShown::AnotherIsThere);
        }
        file.seek(SeekFrom::Start(0))?;
        mend(file)?;
        // Чинили не мгновенно, а имя сейчас сменят у того, кто под ним лежит.
        if FileIdentity::at(path) != FileIdentity::of(file) {
            return Ok(OfShown::AnotherIsThere);
        }
        if is_held(path) {
            return Ok(OfShown::Done(path.to_owned()));
        }
        give_name(path).map(OfShown::Done)
    })
}

/// Снова считает возвращённую запись незаконченной: ни один проект её так и не взял. Меняется одно имя, по нему её и найдут: [`look_for_unfinished`]. Звук и так целый. Чужого файла не трогает.
pub fn set_aside(path: &Path, is_held: IsHeld<'_>) -> Result<SetAside> {
    if is_working(path) {
        // Имени ей и не меняли.
        return Ok(SetAside::At(path.to_owned()));
    }
    let mut file = File::open(path).map_err(|error| EngineError::open(path, error))?;
    let mut found = Vec::new();
    let read = (&mut file)
        .take(u64::from(HEADER_BYTES))
        .read_to_end(&mut found);
    let named = read.and_then(|_| {
        if !is_named_by_us(path) || !is_marked(&found) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not ours"));
        }
        if is_held(path) {
            return Ok(SetAside::InUse);
        }
        take_name_away(path).map(SetAside::At)
    });
    named.map_err(|error| EngineError::Output {
        path: path.to_owned(),
        reason: error.to_string(),
    })
}

/// Отдаёт незаконченную запись `away`, который её убирает. Свою, никем не записываемую и ту самую, которую показывали: остального эта дорога не трогает.
pub fn discard(
    path: &Path,
    shown: &RecordingSign,
    is_held: IsHeld<'_>,
    away: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<OfShown<()>> {
    with_dead_recording(path, |file| {
        let is_shown = is_shown(path, shown, file)?;
        // Починенную на месте уже не узнать, но важнее то, что её держит проект: об этом и говорят.
        if is_held(path) {
            return Ok(OfShown::InUse);
        }
        if !is_shown {
            return Ok(OfShown::AnotherIsThere);
        }
        away(path).map(OfShown::Done)
    })
}

/// Лежит ли под этим именем та самая запись, которую показывали: пока человек думал, лечь туда могла и другая. Чужой файл — отказ.
fn is_shown(path: &Path, shown: &RecordingSign, file: &mut File) -> io::Result<bool> {
    let mut found = Vec::new();
    file.take(u64::from(HEADER_BYTES)).read_to_end(&mut found)?;
    if !is_marked(&found) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not ours"));
    }
    // Дальше к нему обращаются по имени, а сверяли открытый файл: под именем он и должен лежать.
    Ok(RecordingSign::of(file)? == *shown && FileIdentity::at(path) == FileIdentity::of(file))
}

/// Берётся за запись, которую никто не пишет, и держит её замок, пока с ней не кончат.
fn with_dead_recording<T>(path: &Path, deed: impl FnOnce(&mut File) -> io::Result<T>) -> Result<T> {
    let failure = |reason: String| EngineError::Output {
        path: path.to_owned(),
        reason,
    };
    if !is_working(path) {
        return Err(failure("not an unfinished recording".to_owned()));
    }
    let opened = OpenOptions::new().read(true).write(true).open(path);
    let mut file = opened.map_err(|error| EngineError::open(path, error))?;
    let done = life_of(&file, Locks::of_this_system()).and_then(|life| {
        if life != Life::Over {
            let busy = io::ErrorKind::ResourceBusy;
            return Err(io::Error::new(busy, "still being recorded"));
        }
        deed(&mut file)
    });
    done.map_err(|error| failure(error.to_string()))
}

/// Пишет в заголовок настоящие размеры.
fn mend(file: &mut File) -> io::Result<()> {
    let bytes = file.metadata()?.len();
    let sound = if bytes > u64::from(HEADER_BYTES) {
        sound_of(file, bytes)?
    } else {
        None
    };
    let Some((rate, samples)) = sound else {
        let why = io::ErrorKind::InvalidData;
        return Err(io::Error::new(why, "no sound inside"));
    };
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&header(rate, samples))?;
    file.sync_all()
}
