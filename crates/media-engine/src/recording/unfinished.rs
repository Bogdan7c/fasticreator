//! Незаконченные записи: программа упала, систему выключили или окно закрылось раньше, чем дописался файл.
//!
//! Весь подтверждённый звук в таком файле есть, а размеры в заголовке отстали. Их берут из длины самого файла, и запись становится обычной.
use super::{
    draft,
    shelf::{give_name, is_working},
    wav::{HEADER_BYTES, LARGEST_SAMPLES, SAMPLE_BYTES, header, is_marked, rate_in},
};
use crate::{
    error::{EngineError, Result},
    time::MediaTime,
};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// Там, где замка нет, живой считают запись, которую правили недавно. Заголовок меняют каждые несколько секунд, поэтому минуты хватает с запасом. Не настройка: ошибка здесь стоит чужой записи.
const RECENTLY: Duration = Duration::from_secs(60);

/// Запись, которую никто не дописал.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub path: PathBuf,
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

/// Незаконченные записи этой папки, последняя первой. Папки нет — нет и записей. Идущую прямо сейчас, в этом окне или в соседнем, не называют.
pub fn unfinished_in(folder: &Path) -> Result<Vec<Unfinished>> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(|error| EngineError::open(folder, error))?,
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|error| EngineError::open(folder, error))?
            .path();
        if !is_working(&path) {
            continue;
        }
        // Один нечитаемый файл не прячет остальных.
        match look(&path) {
            Ok(Some(own)) => found.push(own),
            Ok(None) => {}
            Err(error) => eprintln!(
                "Незаконченную запись не прочесть: {}: {error}",
                path.display()
            ),
        }
    }
    found.sort_by_key(|own| std::cmp::Reverse(own.written_at));
    Ok(found)
}

fn look(path: &Path) -> io::Result<Option<Unfinished>> {
    let mut file = File::open(path)?;
    if is_alive(&file)? {
        return Ok(None);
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
        return Ok(None);
    }
    let found = sound_of(&mut file, about.len())?;
    Ok(found.map(|(rate, samples)| Unfinished {
        path: path.to_owned(),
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

/// Пишут ли в файл прямо сейчас. Замок при этом берём мы: пока файл открыт, второй такой же вопрос получит ответ «занят».
fn is_alive(file: &File) -> io::Result<bool> {
    if cfg!(unix) {
        match file.try_lock() {
            Ok(()) => return Ok(false),
            Err(TryLockError::WouldBlock) => return Ok(true),
            // Диск замков не умеет.
            Err(TryLockError::Error(_)) => {}
        }
    }
    let written_at = file.metadata()?.modified()?;
    Ok(!written_at.elapsed().is_ok_and(|passed| passed > RECENTLY))
}

/// Делает незаконченную запись обычной: размеры в заголовке — по настоящей длине, имя — постоянное. Отдаёт новое место.
pub fn restore(path: &Path) -> Result<PathBuf> {
    with_dead_recording(path, |file| {
        mend(file)?;
        give_name(path)
    })
}

/// То же, но имя остаётся прежним: файл уже стоит в проекте, и под новым проект его не нашёл бы.
pub fn restore_in_place(path: &Path) -> Result<()> {
    with_dead_recording(path, mend)
}

/// Отдаёт незаконченную запись `away`, который её убирает. Свою и никем не записываемую: остального эта дорога не трогает.
pub fn discard(path: &Path, away: impl FnOnce(&Path) -> io::Result<()>) -> Result<()> {
    with_dead_recording(path, |file| {
        let mut found = Vec::new();
        file.take(u64::from(HEADER_BYTES)).read_to_end(&mut found)?;
        if !is_marked(&found) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "not ours"));
        }
        away(path)
    })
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
    let done = is_alive(&file).and_then(|is_alive| {
        if is_alive {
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
