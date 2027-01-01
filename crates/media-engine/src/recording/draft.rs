//! Рабочий файл записи. Звук в него только дописывают в конец, а размеры в заголовке меняют отдельно и только по тому, что диск уже подтвердил: чем бы запись ни кончилась, обещанное
//! заголовком в файле есть.
use super::wav::{HEADER_BYTES, LARGEST_SAMPLES, SAMPLE_BYTES, header};
use crate::error::{EngineError, Result};
use free_place::FileIdentity;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Сколько отсчётов переписывать за раз, когда звук переносят в другую папку: мегабайт. Не настройка: на итог не влияет.
const COPY_SAMPLES: u64 = 1 << 18;

/// Диск глазами записи. Отдельно затем, чтобы проверка могла его испортить на любом байте.
pub(super) trait Disk: Send + Sync {
    /// Новый файл. Занятое имя — отказ [`io::ErrorKind::AlreadyExists`].
    fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>>;
}

pub(super) trait DiskFile: Send {
    /// Дописывает в конец, что бы ни делали с файлом до этого.
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Меняет написанное раньше. Конца не трогает.
    fn rewrite(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;
    fn read(&mut self, at: u64, into: &mut [u8]) -> io::Result<()>;
    /// Ждёт, пока написанное окажется на самом накопителе.
    fn confirm(&mut self) -> io::Result<()>;
    /// Который это файл. `None` — система о нём не говорит.
    fn identity(&self) -> Option<FileIdentity>;
}

/// Настоящий диск.
pub(super) struct RealDisk;

struct RealFile {
    /// Открыт на дописывание: место записи выбирает сама система, и это всегда конец.
    end: File,
    anywhere: File,
}

impl Disk for RealDisk {
    fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>> {
        let end = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(path)?;
        let anywhere = OpenOptions::new().read(true).write(true).open(path)?;
        if FileIdentity::of(&end) != FileIdentity::of(&anywhere) {
            return Err(io::Error::other("the file was replaced"));
        }
        lock(&end);
        confirm_name(path);
        Ok(Box::new(RealFile { end, anywhere }))
    }
}

/// Кладёт на накопитель и само имя: оно записано в папке, а не в файле, и без этого погасший свет унёс бы его вместе с дорогой к звуку. Не вышло — звук всё равно цел, пока жива
/// система, и запись из-за этого не бросают.
pub(super) fn confirm_name(path: &Path) {
    // Папку открывают как файл только здесь: Windows такого не умеет, а имена там подтверждает сама.
    if cfg!(unix)
        && let Some(folder) = path.parent()
        && let Err(error) = File::open(folder).and_then(|folder| folder.sync_all())
    {
        eprintln!("Имя {} не подтверждено: {error}", path.display());
    }
}

/// Замок говорит соседям, что запись жива: незаконченной считают ту, которую никто не держит. С процессом он уходит сам, как бы тот ни кончился.
fn lock(file: &File) {
    // На Windows замок не дал бы писать и нам самим, второй рукой. Там живую запись узнают по времени последней правки: `unfinished::is_alive`.
    if cfg!(unix)
        && let Err(error) = file.try_lock()
    {
        eprintln!("Файл записи голоса не заперт: {error}");
    }
}

impl DiskFile for RealFile {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.end.write_all(bytes)
    }

    fn rewrite(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.anywhere.seek(SeekFrom::Start(at))?;
        self.anywhere.write_all(bytes)
    }

    fn read(&mut self, at: u64, into: &mut [u8]) -> io::Result<()> {
        self.anywhere.seek(SeekFrom::Start(at))?;
        self.anywhere.read_exact(into)
    }

    fn confirm(&mut self) -> io::Result<()> {
        self.end.sync_data()
    }

    fn identity(&self) -> Option<FileIdentity> {
        FileIdentity::of(&self.end)
    }
}

/// Что не удалось. От этого зависит, чему в файле ещё можно верить.
#[derive(Debug)]
pub(super) enum Broken {
    /// Не дописалось. Написанное раньше можно подтвердить.
    Append(EngineError),
    /// Не подтвердилось. Диск мог потерять всё после прошлого подтверждения, и второй раз его уже не спросишь: повторный вопрос отвечает «хорошо», ничего не сделав.
    Confirm(EngineError),
}

impl Broken {
    pub(super) const fn why(&self) -> &EngineError {
        match self {
            Self::Append(error) | Self::Confirm(error) => error,
        }
    }
}

pub(super) struct Draft {
    file: Box<dyn DiskFile>,
    path: PathBuf,
    sample_rate: u32,
    /// Сколько отсчётов дописано.
    written: u64,
    /// Сколько из них обещает заголовок. Они точно на накопителе.
    confirmed: u64,
    /// Размеры в заголовке целы. Их правка могла оборваться на полуслове.
    is_header_whole: bool,
}

impl Draft {
    /// Занимает имя. Заголовка ещё нет: частоту звука узнают у микрофона, а включать его раньше, чем есть куда писать, нельзя.
    pub(super) fn create(disk: &Arc<dyn Disk>, path: PathBuf) -> io::Result<Self> {
        Ok(Self {
            file: disk.create(&path)?,
            path,
            sample_rate: 0,
            written: 0,
            confirmed: 0,
            is_header_whole: false,
        })
    }

    pub(super) fn begin(&mut self, sample_rate: u32) -> std::result::Result<(), Broken> {
        self.sample_rate = sample_rate;
        let written = self.file.append(&header(sample_rate, 0));
        written.map_err(|error| Broken::Append(self.failure(error)))?;
        self.is_header_whole = true;
        Ok(())
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) const fn written(&self) -> u64 {
        self.written
    }

    pub(super) const fn confirmed(&self) -> u64 {
        self.confirmed
    }

    /// Верно ли, что под этим именем лежит он сам: за час записи папку могли переименовать, а файл убрать или подменить.
    pub(super) fn is_at(&self, path: &Path) -> bool {
        let own = self.file.identity();
        own.is_some() && FileIdentity::at(path) == own
    }

    pub(super) fn identity(&self) -> Option<FileIdentity> {
        self.file.identity()
    }

    pub(super) fn has_room_for(&self, samples: usize) -> bool {
        self.written + samples as u64 <= LARGEST_SAMPLES
    }

    pub(super) fn append(&mut self, samples: &[f32]) -> std::result::Result<(), Broken> {
        let bytes: Vec<u8> = samples.iter().flat_map(|one| one.to_le_bytes()).collect();
        let appended = self.file.append(&bytes);
        appended.map_err(|error| Broken::Append(self.failure(error)))?;
        self.written += samples.len() as u64;
        Ok(())
    }

    /// Сперва звук на накопителе, и только потом заголовок обещает его.
    pub(super) fn confirm(&mut self) -> std::result::Result<(), Broken> {
        let confirmed = self.file.confirm();
        confirmed.map_err(|error| Broken::Confirm(self.failure(error)))?;
        self.promise(self.written)
    }

    /// Файл больше не дописывают. Всё, что из него ещё можно спасти, подтверждено.
    pub(super) fn seal(&mut self, broken: &Broken) {
        let is_saved = match broken {
            Broken::Append(_) => self.confirm().is_ok(),
            // Обещанное раньше цело. А если на полуслове оборвался заголовок, его пробуют дописать ещё раз.
            Broken::Confirm(_) => self.promise(self.confirmed).is_ok(),
        };
        if !is_saved {
            eprintln!("Заголовок {} остался прежним", self.path.display());
        }
    }

    fn promise(&mut self, samples: u64) -> std::result::Result<(), Broken> {
        let fresh = header(self.sample_rate, samples);
        self.is_header_whole = false;
        let former = header(self.sample_rate, self.confirmed);
        if let Err(error) = self.file.rewrite(0, &fresh) {
            // Отказ чаще всего ничего не меняет, и прежнему заголовку можно верить дальше.
            let mut found = vec![0; former.len()];
            let is_read = self.file.read(0, &mut found).is_ok();
            self.is_header_whole = is_read && found == former;
            return Err(Broken::Confirm(self.failure(error)));
        }
        self.is_header_whole = true;
        self.confirmed = samples;
        Ok(())
    }

    /// Последнее слово: на накопителе и звук, и заголовок.
    pub(super) fn finish(&mut self) -> std::result::Result<(), Broken> {
        self.confirm()?;
        let confirmed = self.file.confirm();
        confirmed.map_err(|error| Broken::Confirm(self.failure(error)))
    }

    /// Можно ли отдать файл как он есть. Оборванный на полуслове заголовок перед ответом пробуют дописать ещё раз.
    pub(super) fn is_whole(&mut self) -> bool {
        self.is_header_whole || self.promise(self.confirmed).is_ok()
    }

    /// Переписывает подтверждённое в новый файл. Читают открытый файл, а не имя: под именем может лежать уже чужое. Оборвалось на середине — половина в копии цела и подтверждена.
    pub(super) fn copy_into(&mut self, copy: &mut Self) -> Result<()> {
        let copied = self.copy_all(copy).and_then(|()| copy.finish());
        copied.map_err(|broken| {
            copy.seal(&broken);
            broken.why().clone()
        })
    }

    fn copy_all(&mut self, copy: &mut Self) -> std::result::Result<(), Broken> {
        copy.begin(self.sample_rate)?;
        while copy.written < self.confirmed {
            let samples = (self.confirmed - copy.written).min(COPY_SAMPLES);
            let mut bytes = vec![0; (samples * u64::from(SAMPLE_BYTES)) as usize];
            let at = u64::from(HEADER_BYTES) + copy.written * u64::from(SAMPLE_BYTES);
            let read = self.file.read(at, &mut bytes);
            read.map_err(|error| Broken::Append(self.failure(error)))?;
            let written = copy.file.append(&bytes);
            written.map_err(|error| Broken::Append(copy.failure(error)))?;
            copy.written += samples;
        }
        Ok(())
    }

    /// Убирает файл, если под этим именем всё ещё он.
    pub(super) fn remove(self) {
        if self.is_at(&self.path) {
            remove(&self.path);
        }
    }

    pub(super) fn failure(&self, reason: impl std::fmt::Display) -> EngineError {
        EngineError::Output {
            path: self.path.clone(),
            reason: reason.to_string(),
        }
    }
}

pub(super) fn remove(path: &Path) {
    if let Err(error) = std::fs::remove_file(path) {
        eprintln!("Не удалось убрать {}: {error}", path.display());
    }
}
