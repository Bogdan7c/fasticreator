//! Незаконченные записи: программа упала, систему выключили или окно закрылось раньше, чем дописался файл. Или файл дописан и назван, а в сохранённый проект дубль так и не попал: о нём говорит
//! отметка рядом ([`unplaced`]).
//!
//! Весь подтверждённый звук в таком файле есть, а размеры в заголовке отстали. Их берут из длины самого файла, и запись становится обычной.
use super::{
    draft, shelf,
    shelf::{Moved, give_name, is_named_by_us, is_working, take_name_away},
    unplaced,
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
pub(super) const RECENTLY: Duration = Duration::from_secs(60);

/// Занятый замок спрашивают ещё раз через столько. На миг он бывает и не у того, кто пишет: соседнее окно ищет то же самое, а запускаемой программе он достаётся вместе со всеми открытыми
/// файлами. Поверить первому ответу — спрятать брошенную запись до следующего запуска. Не настройка: пишущий держит замок всё время, и ждать дольше незачем.
const ASKED_AGAIN_AFTER: Duration = Duration::from_millis(25);

/// Сколько от начала файла входит в примету. Не настройка: в мегабайт помещается первая пятёрка секунд речи, а двух одинаковых пятёрок микрофон не слышит.
const SIGN_BYTES: u64 = 1024 * 1024;

/// По столько же из середины и с конца. Не настройка: весь файл не читают, он бывает и в гигабайт, а переписанное между этими кусками выдаёт время правки.
const SIGN_PIECE_BYTES: u64 = 64 * 1024;

/// Примета записи: который это файл, какого размера, когда его правили и что в нём в начале, посередине и в конце. Имя для этого не годится: под него к ответу человека может лечь и другая
/// запись. Снаружи это строка, которую незачем разбирать: её только возвращают.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecordingSign(String);

impl RecordingSign {
    fn of(file: &mut File) -> io::Result<Self> {
        let mut print = Sha256::new();
        let identity = serde_json::to_vec(&FileIdentity::of(file));
        print.update(identity.map_err(io::Error::other)?);
        let about = file.metadata()?;
        let length = about.len();
        print.update(length.to_le_bytes());
        let written_at = serde_json::to_vec(&about.modified()?);
        print.update(written_at.map_err(io::Error::other)?);
        let pieces = [
            (0, SIGN_BYTES),
            (length / 2, SIGN_PIECE_BYTES),
            (length.saturating_sub(SIGN_PIECE_BYTES), SIGN_PIECE_BYTES),
        ];
        for (from, bytes) in pieces {
            file.seek(SeekFrom::Start(from))?;
            let mut piece = Vec::new();
            (&mut *file).take(bytes).read_to_end(&mut piece)?;
            print.update(&piece);
        }
        let bytes = print.finalize();
        Ok(Self(
            bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        ))
    }
}

/// Чем кончилась просьба убрать запись.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discarded {
    Away,
    /// Под этим именем лежит уже другая запись. Её не тронули.
    AnotherIsThere,
    /// Запись держит открытый проект. Её не тронули.
    InUse,
    /// Просьбу сняли раньше, чем дошло до дела. Запись не тронули.
    CalledOff,
}

/// Запись, которую видели: где она лежит и какая она. Дальше её узнают по примете, а не по имени.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownRecording {
    pub path: PathBuf,
    pub sign: RecordingSign,
}

/// Чем кончилась просьба дать записи другое имя.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Renamed {
    /// Теперь она лежит здесь, и примета у неё такая: прежняя была у той, которую ещё не починили.
    At(KnownRecording),
    /// Под этим именем лежит уже не та запись, которую показывали. Её не тронули.
    AnotherIsThere,
    /// Её держит открытый проект, и имя у неё прежнее.
    InUse,
    /// Просьбу сняли раньше, чем дошло до имени: оно прежнее.
    CalledOff,
}

/// Можно ли сделать шаг, который уводит файл с места.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastWord {
    Go,
    /// Запись держит открытый проект.
    InUse,
    /// Просьбу сняли, или право отозвали.
    CalledOff,
}

/// Последнее слово об этом файле. Спрашивают вплотную к шагу, когда у диска спросили уже всё: пока запись чинили, сверяли и ждали его ответа, её могли положить на монтаж, а просьбу — снять.
pub type AskLast<'a> = &'a dyn Fn(&Path) -> LastWord;

/// Запись, которую никто не дописал или не положил в сохранённый проект.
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

/// Такая же запись, которую уже вернули: [`restore`]. Проекта, который бы её держал, нет, и просьбы никто не снимал.
#[cfg(any(test, feature = "test-support"))]
pub fn leave_restored(folder: &Path, seconds: u32) -> PathBuf {
    let left = leave_unfinished(folder, seconds);
    let restored = restore(&left, &sign_of(&left), &|_| LastWord::Go);
    let place = match &restored {
        Ok(Renamed::At(own)) => Some(own.path.clone()),
        _ => None,
    };
    assert!(place.is_some(), "запись не вернули: {restored:?}");
    place.unwrap_or_default()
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

/// Что в этой папке предложит следующий запуск, если всех, кто сейчас жив, убить в этот миг.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub fn offered_to_the_next_start(folder: &Path) -> Vec<PathBuf> {
    let found = search(folder, Locks::Gone).unwrap().found;
    found.into_iter().map(|own| own.path).collect()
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
        let seen = if is_working(&path) {
            look(&path, locks)
        } else if let Some(recording) = unplaced::recording_of(&path) {
            look_at_mark(&path, &recording, locks)
        } else {
            continue;
        };
        // Один нечитаемый файл не прячет остальных.
        match seen {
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
#[derive(Debug)]
pub(super) enum Seen {
    Unfinished(Unfinished),
    /// Возвращать нечего: запись идёт, пуста или писали её не мы.
    Nothing,
    /// Может быть, её ещё пишут. Ясно будет через столько.
    TooEarly(Duration),
}

/// Имя у записи уже постоянное, а в проект её не положили.
fn look_at_mark(mark: &Path, recording: &Path, locks: Locks) -> io::Result<Seen> {
    let mut file = match File::open(recording) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            unplaced::clear_orphan(mark);
            return Ok(Seen::Nothing);
        }
        file => file?,
    };
    if is_working(recording) {
        // О самой записи скажет её имя.
        return Ok(Seen::Nothing);
    }
    // Живую держит сама отметка: замок записи отпускают вместе с файлом, когда его дописали.
    match unplaced::life_at(mark, locks.of_marks())? {
        Life::Over => look_inside(recording, &mut file),
        Life::Goes => Ok(Seen::Nothing),
        Life::Unclear(wait) => Ok(Seen::TooEarly(wait)),
    }
}

fn look(path: &Path, locks: Locks) -> io::Result<Seen> {
    look_at(path, File::open(path)?, locks)
}

/// То же об уже открытом файле. Пока спрашивали о замке, запись могли дописать, назвать и отпустить: замок свободен, а под рабочим именем её больше нет.
pub(super) fn look_at(path: &Path, mut file: File, locks: Locks) -> io::Result<Seen> {
    match life_of(&file, locks)? {
        // Дописать её дописали, а имени не дали, и стоит она в проекте живой программы.
        Life::Over if unplaced::is_kept_alive(path, locks.of_marks())? => return Ok(Seen::Nothing),
        Life::Over if is_same(path, &file)? => {}
        Life::Over | Life::Goes => return Ok(Seen::Nothing),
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
    look_inside(path, &mut file)
}

fn look_inside(path: &Path, file: &mut File) -> io::Result<Seen> {
    let about = file.metadata()?;
    if about.len() <= u64::from(HEADER_BYTES) {
        return Ok(Seen::Nothing);
    }
    let Some((rate, samples)) = sound_of(file, about.len())? else {
        return Ok(Seen::Nothing);
    };
    Ok(Seen::Unfinished(Unfinished {
        path: path.to_owned(),
        sign: RecordingSign::of(file)?,
        length: MediaTime::from_samples(samples as i64, rate),
        written_at: about.modified()?,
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
    /// Живых нет: так папку увидит следующий запуск, если всех убить прямо сейчас.
    #[cfg(any(test, feature = "test-support"))]
    Gone,
}

impl Locks {
    /// Отметку пишут один раз и запирают везде: писать под своим замком ей не мешает и Windows.
    pub(super) const OF_MARKS: Self = Self::Kept;

    const fn of_this_system() -> Self {
        if cfg!(unix) { Self::Kept } else { Self::Absent }
    }

    const fn of_marks(self) -> Self {
        match self {
            Self::Kept | Self::Absent => Self::OF_MARKS,
            #[cfg(any(test, feature = "test-support"))]
            Self::Gone => Self::Gone,
        }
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
    #[cfg(any(test, feature = "test-support"))]
    if locks == Locks::Gone {
        return Ok(Life::Over);
    }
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

/// Делает незаконченную запись обычной: размеры в заголовке — по настоящей длине, имя — постоянное. Отдаёт её место. У той, что стоит в проекте, имя прежнее: под новым проект бы её не нашёл. Берётся только за ту, которую показывали.
///
/// Отметка «ещё не в проекте» при этом остаётся, и держит её теперь эта программа: не успеют ввезти — следующий запуск предложит запись снова.
///
/// Спрашивают дважды: чинить снятое тоже незачем, а починка пишет на диск, и за это время передумать могли ещё раз.
pub fn restore(path: &Path, shown: &RecordingSign, may_go: AskLast<'_>) -> Result<Renamed> {
    let is_restored = |renamed: &Renamed| matches!(renamed, Renamed::At(_));
    with_dead_recording(path, is_restored, |file| {
        if !is_shown(path, shown, file)? {
            return Ok(Renamed::AnotherIsThere);
        }
        let sound = sound_inside(file)?;
        if may_go(path) == LastWord::CalledOff {
            return Ok(Renamed::CalledOff);
        }
        mend(file, sound)?;
        match may_go(path) {
            // Имя у неё уже постоянное, не хватало ей только проекта.
            LastWord::Go if !is_working(path) => known(path, file),
            LastWord::Go => moves(path, file, |is_own| give_name(path, None, is_own)),
            LastWord::InUse if is_same(path, file)? => known(path, file),
            LastWord::InUse => Ok(Renamed::AnotherIsThere),
            LastWord::CalledOff => Ok(Renamed::CalledOff),
        }
    })
}

/// Снова считает возвращённую запись незаконченной: ни один проект её так и не взял. Меняется одно имя, по нему её и найдут: [`look_for_unfinished`]. Звук и так целый. Чужого файла не трогает, и
/// другую запись под тем же именем — тоже.
pub fn set_aside(path: &Path, shown: &RecordingSign, may_go: AskLast<'_>) -> Result<Renamed> {
    let mut file = File::open(path).map_err(|error| EngineError::open(path, error))?;
    let named = if is_named_by_us(path) {
        is_shown(path, shown, &mut file)
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, "not ours"))
    };
    let named = named.and_then(|is_shown| {
        if !is_shown {
            return Ok(Renamed::AnotherIsThere);
        }
        if is_working(path) {
            // Имени ей и не меняли.
            return known(path, &mut file);
        }
        match may_go(path) {
            LastWord::Go => moves(path, &mut file, |is_own| take_name_away(path, is_own)),
            LastWord::InUse => Ok(Renamed::InUse),
            LastWord::CalledOff => Ok(Renamed::CalledOff),
        }
    });
    named.map_err(|error| EngineError::Output {
        path: path.to_owned(),
        reason: error.to_string(),
    })
}

/// Та ли запись лежит под этим именем, которую видели. Ходит на диск.
pub fn is_recording(path: &Path, seen: &RecordingSign) -> Result<bool> {
    let sign = File::open(path).and_then(|mut file| RecordingSign::of(&mut file));
    let sign = sign.map_err(|error| EngineError::open(path, error))?;
    Ok(sign == *seen)
}

/// Отдаёт незаконченную запись `away`, который её убирает. Свою, никем не записываемую и ту самую, которую показывали: остального эта дорога не трогает.
///
/// Убирает её `away` по имени, а лечь под него может и другая. Поэтому сперва запись берут в сторону, под имя, которого никто ещё не знает, и сверяют уже там.
pub fn discard(
    path: &Path,
    shown: &RecordingSign,
    may_go: AskLast<'_>,
    away: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<Discarded> {
    let never = |_: &Discarded| false;
    with_dead_recording(path, never, |file| {
        let is_shown = is_shown(path, shown, file)?;
        // Починенную на месте уже не узнать, но важнее то, что её держит проект: об этом и говорят.
        match may_go(path) {
            LastWord::CalledOff => return Ok(Discarded::CalledOff),
            LastWord::InUse => return Ok(Discarded::InUse),
            LastWord::Go if !is_shown => return Ok(Discarded::AnotherIsThere),
            LastWord::Go => {}
        }
        let Renamed::At(own) = moves(path, file, |is_own| take_name_away(path, is_own))? else {
            return Ok(Discarded::AnotherIsThere);
        };
        let thrown = away(&own.path).inspect_err(|_| {
            // Не убралась — лежит там, где лежала. Имя за это время заняли — остаётся под новым: оно такое же рабочее, и предложат её снова. А постоянного имени ей не возвращают: отметки рядом
            // с ним больше нет.
            if is_working(path)
                && let Err(stays) = free_place::settle(&own.path, path)
            {
                eprintln!("Запись осталась под именем {}: {stays}", own.path.display());
            }
        });
        thrown.map(|()| Discarded::Away)
    })
}

/// Меняет имя этому самому файлу и отвечает, где он теперь.
fn moves(
    path: &Path,
    file: &mut File,
    rename: impl FnOnce(shelf::IsOwn<'_>) -> io::Result<Moved>,
) -> io::Result<Renamed> {
    let moved = {
        let own = &*file;
        rename(&|path| is_same(path, own))?
    };
    match moved {
        Moved::To(place) => known(&place, file),
        Moved::AnotherIsThere => {
            eprintln!("Под именем {} лежит уже другая запись", path.display());
            Ok(Renamed::AnotherIsThere)
        }
    }
}

fn known(path: &Path, file: &mut File) -> io::Result<Renamed> {
    Ok(Renamed::At(KnownRecording {
        path: path.to_owned(),
        sign: RecordingSign::of(file)?,
    }))
}

/// Он ли это лежит под этим именем. Система о файлах не говорит — сличают приметы.
fn is_same(path: &Path, file: &File) -> io::Result<bool> {
    match (FileIdentity::at(path), FileIdentity::of(file)) {
        (Some(found), Some(own)) => Ok(found == own),
        (None, Some(_)) => Ok(false),
        (_, None) => {
            let own = RecordingSign::of(&mut file.try_clone()?)?;
            Ok(RecordingSign::of(&mut File::open(path)?)? == own)
        }
    }
}

/// Лежит ли под этим именем та самая запись, которую показывали: пока человек думал, лечь туда могла и другая. Чужой файл — отказ.
fn is_shown(path: &Path, shown: &RecordingSign, file: &mut File) -> io::Result<bool> {
    file.seek(SeekFrom::Start(0))?;
    let mut found = Vec::new();
    file.take(u64::from(HEADER_BYTES)).read_to_end(&mut found)?;
    if !is_marked(&found) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not ours"));
    }
    // Дальше к нему обращаются по имени, а сверяли открытый файл: под именем он и должен лежать.
    Ok(RecordingSign::of(file)? == *shown && is_same(path, file)?)
}

/// Берётся за запись, которую никто не пишет, и держит её замок, пока с ней не кончат. У названной, но не положенной в проект жизнь не в ней самой, а в отметке, и держат её,
/// если `stays`: запись осталась у этой программы.
fn with_dead_recording<T>(
    path: &Path,
    stays: impl FnOnce(&T) -> bool,
    deed: impl FnOnce(&mut File) -> io::Result<T>,
) -> Result<T> {
    let failure = |reason: String| EngineError::Output {
        path: path.to_owned(),
        reason,
    };
    let is_unfinished = match is_working(path) {
        true => Ok(true),
        false if is_named_by_us(path) => unplaced::is_marked(path),
        false => Ok(false),
    };
    if !is_unfinished.map_err(|error| failure(error.to_string()))? {
        return Err(failure("not an unfinished recording".to_owned()));
    }
    let opened = OpenOptions::new().read(true).write(true).open(path);
    let mut file = opened.map_err(|error| EngineError::open(path, error))?;
    let is_dead = match is_working(path) {
        // Стоит она в нашем же проекте — о нём спросят последним словом.
        true => life_of(&file, Locks::of_this_system())
            .and_then(|life| Ok(life == Life::Over && !unplaced::is_held_elsewhere(path)?)),
        false => unplaced::adopt(path),
    };
    if !is_dead.map_err(|error| failure(error.to_string()))? {
        return Err(failure("still being recorded".to_owned()));
    }
    let done = deed(&mut file);
    // Отпускают только взятое здесь: отметку записи под рабочим именем держит, может быть, наш же открытый проект.
    if !is_working(path) && !done.as_ref().is_ok_and(stays) {
        unplaced::lets_go(path);
    }
    done.map_err(|error| failure(error.to_string()))
}

/// Частота и число отсчётов записи, в которой есть что чинить.
fn sound_inside(file: &mut File) -> io::Result<(u32, u64)> {
    file.seek(SeekFrom::Start(0))?;
    let bytes = file.metadata()?.len();
    let sound = if bytes > u64::from(HEADER_BYTES) {
        sound_of(file, bytes)?
    } else {
        None
    };
    sound.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no sound inside"))
}

/// Пишет в заголовок настоящие размеры.
fn mend(file: &mut File, (rate, samples): (u32, u64)) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&header(rate, samples))?;
    file.sync_all()
}
