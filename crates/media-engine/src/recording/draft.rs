//! Рабочий файл записи. Звук в него только дописывают в конец, а размеры в заголовке меняют отдельно и только по тому, что диск уже подтвердил: чем бы запись ни кончилась, обещанное
//! заголовком в файле есть.
use super::shelf::{self, Moved};
use super::wav::{
    HEADER_BYTES, LARGEST_SAMPLES, SAMPLE_BYTES, after_mark, begins_as_ours, header, mark,
};
use crate::error::{EngineError, Result};
use free_place::FileIdentity;
use std::{
    cell::Cell,
    fs::{File, OpenOptions, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Сколько отсчётов переписывать за раз, когда звук переносят в другую папку: мегабайт. Не настройка: на итог не влияет.
const COPY_SAMPLES: u64 = 1 << 18;

/// Диск глазами записи. Отдельно затем, чтобы проверка могла его испортить на любом байте.
pub(super) trait Disk: Send + Sync {
    /// Самый большой номер записи в этой папке, ноль — записей нет. Папку заводят.
    fn latest_number(&self, folder: &Path) -> io::Result<u32> {
        shelf::latest_number(folder)
    }
    /// Новый файл. Занятое имя — отказ [`io::ErrorKind::AlreadyExists`].
    fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>>;
    /// Меняет рабочее имя этого файла на постоянное и отвечает, на какое. Рядом ложится отметка, что в проекте `project` его ещё нет. Лежит под рабочим именем уже другой — отказ: его не трогают.
    fn give_name(
        &self,
        working: &Path,
        own: FileIdentity,
        project: Option<&Path>,
    ) -> io::Result<PathBuf> {
        let is_own = |path: &Path| Ok(FileIdentity::at(path) == Some(own));
        match shelf::give_name(working, project, &is_own)? {
            Moved::To(place) => Ok(place),
            Moved::AnotherIsThere => Err(io::Error::new(
                io::ErrorKind::NotFound,
                "another file is there",
            )),
        }
    }
    /// Который файл лежит под этим именем. `None` — никакого.
    fn identity_at(&self, path: &Path) -> io::Result<Option<FileIdentity>> {
        Ok(FileIdentity::at(path))
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
    /// Есть ли под этим именем звук записи, а не одна примета и не чужое.
    fn has_sound(&self, path: &Path) -> io::Result<bool> {
        shelf::has_sound(path)
    }
}

pub(super) trait DiskFile: Send {
    /// Дописывает в конец, что бы ни делали с файлом до этого.
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Меняет написанное раньше. Конца не трогает.
    fn rewrite(&mut self, at: u64, bytes: &[u8]) -> io::Result<()>;
    fn read(&mut self, at: u64, into: &mut [u8]) -> io::Result<()>;
    /// Ждёт, пока написанное окажется на самом накопителе.
    fn confirm(&mut self) -> io::Result<()>;
    /// Сколько в нём байт на самом деле. Оборванная на полуслове запись тоже в счёт.
    fn length(&mut self) -> io::Result<u64>;
    /// Выбрасывает всё, что в файле есть.
    fn clear(&mut self) -> io::Result<()>;
    /// Который это файл. `None` — система о нём не говорит.
    fn identity(&self) -> Option<FileIdentity>;
    /// Диск так и не ответил на прошлую просьбу. Спросить его о чём угодно значит повиснуть вместе с ним.
    fn is_silent(&self) -> bool {
        false
    }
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
        let own = FileIdentity::of(&end);
        if own != FileIdentity::of(&anywhere) {
            return Err(io::Error::other("the file was replaced"));
        }
        if !lock(&end) {
            // Звука здесь ещё нет, а писать под чужим замком нельзя: сосед счёл бы запись брошенной и забрал её на полуслове.
            if own.is_some() && FileIdentity::at(path) == own {
                remove(path);
            }
            return Err(io::ErrorKind::AlreadyExists.into());
        }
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
///
/// `false` — файл уже держит кто-то другой: сосед искал брошенные записи и застал его в тот самый миг, когда он появился. Под этим именем не пишут.
pub(super) fn lock(file: &File) -> bool {
    // На Windows замок не дал бы писать и нам самим, второй рукой. Там живую запись узнают по времени последней правки: `unfinished::is_alive`.
    if !cfg!(unix) {
        return true;
    }
    match file.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => false,
        // Диск замков не умеет. Тогда и соседи судят о записи по времени правки, как на Windows.
        Err(TryLockError::Error(error)) => {
            eprintln!("Файл записи голоса не заперт: {error}");
            true
        }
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

    fn length(&mut self) -> io::Result<u64> {
        Ok(self.anywhere.metadata()?.len())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.anywhere.set_len(0)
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
    /// Файл обрезали или дописали со стороны, не подменяя его самого. Верить можно только уцелевшему началу.
    Spoiled(EngineError),
}

impl Broken {
    pub(super) const fn why(&self) -> &EngineError {
        match self {
            Self::Append(error) | Self::Confirm(error) | Self::Spoiled(error) => error,
        }
    }
}

pub(super) struct Draft {
    file: Box<dyn DiskFile>,
    disk: Arc<dyn Disk>,
    /// Диск промолчал, когда его спросили об имени этого файла.
    is_folder_silent: Cell<bool>,
    /// Под своим именем его больше нет: файл убрали или подменили. Звук остался только в открытом файле, и вернуть его потом будет неоткуда.
    is_nameless: Cell<bool>,
    path: PathBuf,
    sample_rate: u32,
    /// Сколько отсчётов дописано.
    written: u64,
    /// Сколько из них обещает заголовок. Они точно на накопителе.
    confirmed: u64,
    /// Заголовок обещает ровно подтверждённое. Иначе бывает, когда его правка оборвалась на полуслове или файл обрезали уже после обещания.
    is_header_whole: bool,
    /// Сколько байт в него положили и сколько из них последним разом: по длине видно, что файл тронул кто-то ещё.
    bytes: u64,
    last_put: u64,
    /// В файле всё ещё запись. Переписанный чужим файл не правят и не убирают: он больше не наш, хоть и тот же самый.
    is_ours: bool,
}

impl Draft {
    /// Занимает имя и ставит примету. Заголовка ещё нет: частоту звука узнают у микрофона, а включать его раньше, чем есть куда писать, нельзя.
    pub(super) fn create(disk: &Arc<dyn Disk>, path: PathBuf) -> io::Result<Self> {
        let mut own = Self {
            file: disk.create(&path)?,
            disk: Arc::clone(disk),
            is_folder_silent: Cell::new(false),
            is_nameless: Cell::new(false),
            path,
            sample_rate: 0,
            written: 0,
            confirmed: 0,
            is_header_whole: false,
            bytes: 0,
            last_put: 0,
            is_ours: true,
        };
        let mark = mark();
        match own.file.append(&mark) {
            Ok(()) => {
                own.bytes = mark.len() as u64;
                Ok(own)
            }
            Err(error) => {
                own.remove();
                Err(error)
            }
        }
    }

    /// Дописывает в конец. Раньше сверяет длину: обрезать или дописать файл могла и другая программа, а личность у него от этого прежняя.
    fn put(&mut self, bytes: &[u8]) -> std::result::Result<(), Broken> {
        let whole = self.bytes;
        if let Some(length) = self.odd_length(|length| length == whole)? {
            return Err(self.is_spoiled(length));
        }
        let put = self.file.append(bytes);
        put.map_err(|error| Broken::Append(self.failure(error)))?;
        self.last_put = bytes.len() as u64;
        self.bytes += self.last_put;
        Ok(())
    }

    fn length(&mut self) -> std::result::Result<u64, Broken> {
        let length = self.file.length();
        length.map_err(|error| Broken::Append(self.failure(error)))
    }

    /// Длина, которой не ждали. `None` — всё на месте. Одному такому ответу не верят: поверить ему значит объявить пропавшим целое, а диск ошибается и в единственном ответе.
    fn odd_length(
        &mut self,
        is_expected: impl Fn(u64) -> bool,
    ) -> std::result::Result<Option<u64>, Broken> {
        let first = self.length()?;
        if is_expected(first) {
            return Ok(None);
        }
        let again = self.length()?;
        Ok((!is_expected(again)).then_some(again))
    }

    /// Всё ли положенное ещё в файле. Лишнему в конце удивляться незачем: его оставляет и кусок, который диск принял наполовину.
    fn holds_all_put(&mut self) -> std::result::Result<(), Broken> {
        let whole = self.bytes;
        match self.odd_length(|length| length >= whole)? {
            Some(length) => Err(self.is_spoiled(length)),
            None => Ok(()),
        }
    }

    /// Файл стал такой длины не от нас. Последнему куску не верят: он мог лечь уже после этого, не на своё место.
    fn is_spoiled(&mut self, length: u64) -> Broken {
        // Не прочлось — наш он или нет, неизвестно. Такого не правят и не убирают.
        self.is_ours = self.begins_as_ours(length).unwrap_or(false);
        let sure = length.min(self.bytes).saturating_sub(self.last_put);
        let sound = sure.saturating_sub(u64::from(HEADER_BYTES)) / u64::from(SAMPLE_BYTES);
        let sound = if self.is_ours { sound } else { 0 };
        self.written = self.written.min(sound);
        // Обещали больше, чем уцелело. Пока заголовок не поправлен, отдавать такой файл нельзя.
        self.is_header_whole &= self.confirmed <= sound;
        self.confirmed = self.confirmed.min(sound);
        Broken::Spoiled(self.failure("another program has changed the file"))
    }

    fn begins_as_ours(&mut self, length: u64) -> io::Result<bool> {
        let mut start = vec![0; length.min(u64::from(HEADER_BYTES)) as usize];
        self.file.read(0, &mut start)?;
        Ok(begins_as_ours(&start))
    }

    /// Последний взгляд перед тем, как отдать файл: дописали его, может быть, час назад, и тронуть его могли с тех пор.
    pub(super) fn recheck(&mut self) {
        // Диск не ответил — файл от этого чужим не стал. О беде скажет сама попытка его отдать.
        let Ok(length) = self.length() else { return };
        let is_intact = |own: &mut Self, length| {
            length == own.bytes && own.begins_as_ours(length).unwrap_or(true)
        };
        if is_intact(self, length) {
            return;
        }
        // И здесь одному ответу не верят: см. [`Self::odd_length`].
        let Ok(length) = self.length() else { return };
        if is_intact(self, length) {
            return;
        }
        let broken = self.is_spoiled(length);
        self.seal(&broken);
    }

    pub(super) fn begin(&mut self, sample_rate: u32) -> std::result::Result<(), Broken> {
        self.sample_rate = sample_rate;
        self.put(&after_mark(sample_rate))?;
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

    /// Верно ли, что под этим именем лежит он сам: за час записи папку могли переименовать, а файл убрать, подменить или переписать.
    pub(super) fn is_at(&self, path: &Path) -> bool {
        if !self.is_ours || self.is_silent() {
            return false;
        }
        let own = self.file.identity();
        let Ok(found) = self.of_folder(self.disk.identity_at(path)) else {
            return false;
        };
        let is_here = own.is_some() && found == own;
        if path == self.path {
            self.is_nameless.set(!is_here);
        }
        is_here
    }

    /// Ответ диска об именах. Промолчал — дальше не трогают ни файл, ни его папку.
    fn of_folder<T>(&self, answer: io::Result<T>) -> io::Result<T> {
        if let Err(error) = &answer
            && error.kind() == io::ErrorKind::TimedOut
        {
            self.is_folder_silent.set(true);
        }
        answer
    }

    /// Просит постоянное имя.
    pub(super) fn takes_name(&self, project: Option<&Path>) -> io::Result<PathBuf> {
        let own = self.file.identity();
        let own = own.ok_or_else(|| io::Error::other("the system does not know this file"))?;
        self.of_folder(self.disk.give_name(&self.path, own, project))
    }

    /// Найдёт ли его следующий запуск, когда диск ответит: под своим ли он именем, насколько об этом известно.
    pub(super) fn is_named(&self) -> bool {
        !self.is_nameless.get()
    }

    pub(super) fn identity(&self) -> Option<FileIdentity> {
        self.file.identity()
    }

    /// Диск с этим файлом молчит, и трогать нельзя ни его, ни его папку.
    pub(super) fn is_silent(&self) -> bool {
        self.file.is_silent() || self.is_folder_silent.get()
    }

    /// Папка, в которой он лежит.
    pub(super) fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    pub(super) fn has_room_for(&self, samples: usize) -> bool {
        self.written + samples as u64 <= LARGEST_SAMPLES
    }

    pub(super) fn append(&mut self, samples: &[f32]) -> std::result::Result<(), Broken> {
        let bytes: Vec<u8> = samples.iter().flat_map(|one| one.to_le_bytes()).collect();
        self.put(&bytes)?;
        self.written += samples.len() as u64;
        Ok(())
    }

    /// Сперва звук на накопителе, и только потом заголовок обещает его.
    pub(super) fn confirm(&mut self) -> std::result::Result<(), Broken> {
        self.holds_all_put()?;
        // Длина сошлась: и последний кусок лёг на своё место.
        self.last_put = 0;
        let confirmed = self.file.confirm();
        confirmed.map_err(|error| Broken::Confirm(self.failure(error)))?;
        // Пока диск подтверждал, файл могли переписать чужим: заголовок кладут только в своё.
        self.holds_all_put()?;
        self.promise(self.written)
    }

    /// Файл больше не дописывают. Всё, что из него ещё можно спасти, подтверждено.
    pub(super) fn seal(&mut self, broken: &Broken) {
        // Отказать диск мог и в файле, который до этого обрезали.
        let is_cut = self.holds_all_put().is_err();
        let is_saved = match broken {
            // Чужого не правят.
            _ if !self.is_ours => true,
            // Обещанное раньше цело. А если на полуслове оборвался заголовок, его пробуют дописать ещё раз.
            Broken::Confirm(_) if !is_cut => self.promise(self.confirmed).is_ok(),
            // Написанное раньше подтвердить ещё можно.
            _ => self.file.confirm().is_ok() && self.promise(self.written).is_ok(),
        };
        if !is_saved {
            eprintln!("Заголовок {} остался прежним", self.path.display());
        }
        // В конце мог остаться кусок, который диск принял наполовину: дальше файл узнают вместе с ним.
        if let Ok(length) = self.length() {
            (self.bytes, self.last_put) = (length, 0);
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

    /// Можно ли отдать файл как он есть. Неверный заголовок перед ответом пробуют написать ещё раз.
    pub(super) fn is_whole(&mut self) -> bool {
        self.is_ours && (self.is_header_whole || self.promise(self.confirmed).is_ok())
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
            copy.put(&bytes)?;
            copy.written += samples;
        }
        Ok(())
    }

    /// Докуда в файле есть сказанное: и подтверждённое, и то, что диск принял, но не подтвердил. Тишина на месте пропавшего в самом конце — не сказанное, возвращать из-за неё нечего.
    /// Не ответил диск — считают, что дальше что-то есть.
    pub(super) fn said(&mut self) -> u64 {
        const BYTES: u64 = SAMPLE_BYTES as u64;
        let Ok(bytes) = self.file.length() else {
            return u64::MAX;
        };
        let mut end = bytes.saturating_sub(u64::from(HEADER_BYTES)) / BYTES;
        while end > self.confirmed {
            let from = end.saturating_sub(COPY_SAMPLES).max(self.confirmed);
            let mut sound = vec![0; ((end - from) * BYTES) as usize];
            let at = u64::from(HEADER_BYTES) + from * BYTES;
            if self.file.read(at, &mut sound).is_err() {
                return u64::MAX;
            }
            let (sound, _) = sound.as_chunks::<4>();
            if let Some(last) = sound.iter().rposition(|sample| *sample != [0; 4]) {
                return from + last as u64 + 1;
            }
            end = from;
        }
        self.confirmed
    }

    /// Тот ли в этой копии звук, что и в начале `original`, до последнего подтверждённого отсчёта. Сверяют прочитанное с диска, а не счёт: не сошлось — это не сказанное, а по ответу «да» исходник
    /// стирают.
    pub(super) fn repeats(&mut self, original: &mut Self) -> bool {
        if self.confirmed > original.confirmed {
            return false;
        }
        let bytes = self.confirmed * u64::from(SAMPLE_BYTES);
        let mut at = 0;
        while at < bytes {
            let piece = (bytes - at).min(COPY_SAMPLES * u64::from(SAMPLE_BYTES)) as usize;
            let read = |own: &mut Self| {
                let mut sound = vec![0; piece];
                let is_read = own.file.read(u64::from(HEADER_BYTES) + at, &mut sound);
                is_read.is_ok().then_some(sound)
            };
            let (own, theirs) = (read(self), read(original));
            if own.is_none() || own != theirs {
                return false;
            }
            at += piece as u64;
        }
        true
    }

    /// Весь звук отсюда лежит в другом файле, и его сверили: этот уходит. Папка бывает закрыта для правок, и имя в ней не убрать. Тогда файл пустеет, и возвращать из него нечего.
    pub(super) fn retire(&mut self) {
        self.remove();
        if self.is_at(&self.path)
            && let Err(error) = self.file.clear()
        {
            eprintln!(
                "Лишняя копия записи осталась в {}: {error}",
                self.path.display()
            );
        }
    }

    /// Убирает файл, если под этим именем всё ещё он.
    pub(super) fn remove(&self) {
        if self.is_at(&self.path)
            && let Err(error) = self.of_folder(self.disk.remove(&self.path))
        {
            not_removed(&self.path, &error);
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
        not_removed(path, &error);
    }
}

fn not_removed(path: &Path, error: &io::Error) {
    eprintln!("Не удалось убрать {}: {error}", path.display());
}
