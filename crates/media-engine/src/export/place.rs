//! Место готового файла: временный файл рядом с целью и миг, когда он становится настоящим.
//!
//! Экспорт идёт минутами, а стоит в очереди и дольше: за это время место могли занять, а папку — подменить. Поэтому решение
//! «не трогать чужое» принимает не проверка заранее, а сама файловая система в миг публикации, и пишут не по имени папки, а в
//! ту самую папку, которую открыли в начале.
//!
//! Временный файл тоже не доверяет именам. Имя у него случайное, заводят его только новым, а FFmpeg получает путь к уже
//! открытому файлу (`/proc/self/fd/N`), а не к имени. Свой поток ввода-вывода для FFmpeg сделал бы то же сложнее и не до конца:
//! перенося оглавление в начало файла, библиотека открывает его второй раз, по пути. Удаляют файл, только пока под его именем
//! лежит он сам.
#[cfg(target_os = "linux")]
use super::folder::Folder;
#[cfg(not(target_os = "linux"))]
use super::folder_elsewhere::Folder;
use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{OsStr, OsString},
    fmt::Write as _,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// Что делать, если место уже занято.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IfTaken {
    /// Заменить, что бы там ни лежало: так пишут своё, о котором спрашивать некого.
    #[default]
    Replace,
    /// Заменить этот самый файл: согласились на него. Пропал он — место просто свободно, а лежит другой — отказать.
    ReplaceThis(FileMark),
    /// Оставить чужой файл как есть и отказать.
    Refuse,
}

/// Куда встал готовый файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Landed {
    OnAFreePlace,
    /// Поверх лежавшего там файла: прежнего больше нет.
    OverAFile,
}

/// Чем готовый файл встаёт на своё место.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Landing {
    /// Поверх того, что там лежит.
    Over,
    /// Только на свободное место: судит о нём сама файловая система.
    Free,
}

impl IfTaken {
    /// Как занять место, под именем которого лежит вот это. `None` — занимать его нельзя.
    fn landing(self, lies: Option<FileMark>) -> Option<Landing> {
        match (self, lies) {
            (Self::Replace, _) => Some(Landing::Over),
            (_, None) => Some(Landing::Free),
            (Self::ReplaceThis(agreed), Some(lies)) => (agreed == lies).then_some(Landing::Over),
            (Self::Refuse, Some(_)) => None,
        }
    }
}

/// Файл, каким он лежал в миг согласия на замену. Переписали его или положили на это место другой — согласие уже не о нём.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMark {
    pub(super) file: Identity,
    pub(super) bytes: u64,
    /// Когда меняли содержимое и когда — сам файл: секунды и наносекунды.
    pub(super) modified: (i64, i64),
    pub(super) changed: (i64, i64),
}

impl FileMark {
    /// Что лежит под этим именем. Ссылка — сама по себе. `None` — место свободно или до него не дойти.
    pub fn at(target: &Path) -> Option<Self> {
        let folder = Folder::open(folder_of(target), Links::Follow).ok()?;
        folder.mark(target.file_name()?)
    }

    /// То же строкой: по ней отличают один файл от другого, а читать её незачем.
    pub fn written_out(&self) -> String {
        let Self {
            file,
            bytes,
            modified,
            changed,
        } = self;
        let Identity { device, number } = file;
        format!("{device}/{number}/{bytes}/{modified:?}/{changed:?}")
    }
}

/// Который это файл, как бы его ни звали и какими ссылками к нему ни шли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId(Identity);

impl FileId {
    /// Что лежит в конце всех ссылок этого пути. `Ok(None)` — там ничего нет. Ошибка — узнать не вышло, и это не то же самое,
    /// что «ничего». Ходит на диск и ждёт его сколько угодно.
    pub fn followed(path: &Path) -> io::Result<Option<Self>> {
        let real = match path.canonicalize() {
            Ok(real) => real,
            Err(error) if is_absent(&error) => return Ok(None),
            Err(error) => return Err(error),
        };
        // Имени нет только у корня, а это не файл.
        let Some(name) = real.file_name() else {
            return Ok(None);
        };
        let folder = Folder::open(folder_of(&real), Links::Follow)?;
        match folder.mark(name) {
            Some(mark) => Ok(Some(Self(mark.file))),
            // Только что был на месте: что там теперь, неизвестно.
            None => Err(io::Error::other(
                "the file changed while it was being looked at",
            )),
        }
    }
}

/// Значит ли эта ошибка, что по пути ничего нет.
fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// Идти ли в папку по ссылке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Links {
    /// Папку выбрал сам человек: «Видео» у него может быть и ссылкой на другой диск.
    Follow,
    Refuse,
}

/// Файл или папка сами по себе, как бы их ни звали.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Identity {
    pub device: u64,
    pub number: u64,
}

/// Папка, в которую разрешили писать, какой она была в миг разрешения: на её месте может оказаться другая.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMark(Identity);

impl FolderMark {
    /// `folder` — настоящий путь, без ссылок. Ссылка на его месте — отказ.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let opened = Folder::open(folder, Links::Refuse)?;
        if opened.real_path()? != folder {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        opened.identity().map(Self)
    }
}

/// На каких условиях готовый файл встаёт на своё место. Обычные: заменить и папку не сверять.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publishing {
    pub if_taken: IfTaken,
    /// `None` — папку выбрал сам человек, и сверять её не с чем.
    pub folder: Option<FolderMark>,
}

impl Publishing {
    /// Можно ли занять это место прямо сейчас.
    pub fn is_free(&self, target: &Path) -> bool {
        self.if_taken.landing(FileMark::at(target)).is_some()
    }
}

/// Временный файл: как его зовут и который это файл. Одного имени мало: под ним может оказаться и чужой.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftFile {
    name: String,
    file: Identity,
}

impl DraftFile {
    fn name(&self) -> &OsStr {
        OsStr::new(&self.name)
    }

    /// Убирает его, если под его именем всё ещё он. Нет его там — убирать нечего.
    fn remove_from(&self, folder: &Folder) -> io::Result<()> {
        if folder.holds(self.name(), self.file) {
            return folder.remove(self.name());
        }
        Ok(())
    }
}

/// Имя, которого не угадать: файл или ссылку под ним заранее не подложат.
fn draft_name() -> io::Result<String> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let mut name = String::from(".fasticreator-");
    for byte in random {
        // В строку пишется всегда.
        let _ = write!(name, "{byte:02x}");
    }
    name.push_str(".part");
    Ok(name)
}

/// Временный файл рядом с целью. Если его не довели до конца, удаляется сам.
pub(crate) struct UnfinishedFile {
    folder: Folder,
    draft: DraftFile,
    /// Держат, пока пишут: по нему FFmpeg и попадает в файл.
    opened: File,
    target: PathBuf,
    terms: Publishing,
    /// Проверкам: что случается после сверок с диском и перед самым переездом.
    #[cfg(test)]
    after_checks: Option<Box<dyn FnOnce() + Send>>,
}

impl UnfinishedFile {
    pub(crate) fn new(target: &Path) -> Result<Self> {
        Self::on(target, &Publishing::default())
    }

    /// Место, которое уже нельзя занять, узнают сразу: писать впустую незачем. Отказ ничего после себя не оставляет и не
    /// удаляет: своего файла здесь ещё нет.
    pub(crate) fn on(target: &Path, terms: &Publishing) -> Result<Self> {
        let failure = |error: io::Error| not_written(target, &error);
        let name = target.file_name();
        let name = name
            .ok_or_else(|| EngineError::InvalidRequest("в пути экспорта нет имени файла".into()))?;
        let folder = open_folder_of(target, terms)?;
        if terms.if_taken.landing(folder.mark(name)).is_none() {
            return Err(EngineError::PlaceTaken(target.to_owned()));
        }
        let draft = draft_name().map_err(failure)?;
        let opened = folder.create_new(OsStr::new(&draft)).map_err(failure)?;
        let file = Folder::identity_of_opened(&opened).map_err(failure)?;
        Ok(Self {
            folder,
            draft: DraftFile { name: draft, file },
            opened,
            target: target.to_owned(),
            terms: *terms,
            #[cfg(test)]
            after_checks: None,
        })
    }

    /// Куда писать. Годится, пока жив этот файл, и только этому процессу.
    pub(crate) fn way_in(&self) -> PathBuf {
        self.folder.way_into(self.draft.name(), &self.opened)
    }

    pub(crate) const fn draft(&self) -> &DraftFile {
        &self.draft
    }

    pub(crate) fn publish(self) -> Result<()> {
        self.publish_unless(&AtomicBool::new(false))
    }

    /// Ставит готовое на место. Передумать можно до самого переезда: право отозвали или человек нажал «Отмена», пока дописывался
    /// хвост и сверялась папка. Дальше файл есть, и просьба о нём уже ничего не меняет.
    pub(crate) fn publish_unless(self, cancel: &AtomicBool) -> Result<()> {
        self.publish_when(|| true, cancel).map(drop)
    }

    /// То же, но о переезде спрашивают ещё и `may_place`: зовут его один раз, до сверок с диском. Ответа ждут сколько угодно долго — редактор бывает занят, — и всё, на чём стоит переезд
    /// (папка, черновик, место), сверяют уже после него: иначе заменили бы файл, появившийся во время ожидания. `cancel` смотрят последним, после всех обращений к диску: на медленном диске
    /// передумать успевают и пока сверяют.
    pub(crate) fn publish_when(
        #[cfg_attr(not(test), expect(unused_mut))] mut self,
        may_place: impl FnOnce() -> bool,
        cancel: &AtomicBool,
    ) -> Result<Landed> {
        if !may_place() {
            return Err(EngineError::Cancelled);
        }
        check(&self.folder, &self.target, &self.terms)?;
        if !self.folder.holds(self.draft.name(), self.draft.file) {
            let gone = io::Error::other("the unfinished file was moved or replaced");
            return Err(not_written(&self.target, &gone));
        }
        let place = self.target.file_name().unwrap_or_default();
        let lies = self.folder.mark(place);
        let landing = self.terms.if_taken.landing(lies);
        let taken = || EngineError::PlaceTaken(self.target.clone());
        // Вплотную к переезду. Чужую замену ровно между сверкой и переименованием не заметить: переезда «только поверх того самого» система не умеет.
        let landing = landing.ok_or_else(taken)?;
        #[cfg(test)]
        if let Some(happens) = self.after_checks.take() {
            happens();
        }
        if cancel.load(Ordering::Acquire) {
            return Err(EngineError::Cancelled);
        }
        let moved = self.folder.move_within(self.draft.name(), place, landing);
        let settled = moved.map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists if landing == Landing::Free => taken(),
            _ => not_written(&self.target, &error),
        })?;
        // Видео готово и на месте. Черновик рядом, если он остался, ещё раз попробует убрать `Drop`.
        if let Some(error) = settled.draft_stays {
            let target = self.target.display();
            eprintln!("Экспорт {target} готов, но временный файл рядом с ним не удалился: {error}");
        }
        Ok(if lies.is_some() && landing == Landing::Over {
            Landed::OverAFile
        } else {
            Landed::OnAFreePlace
        })
    }
}

impl Drop for UnfinishedFile {
    fn drop(&mut self) {
        // После переезда под прежним именем пусто; других ошибок здесь не исправить.
        let _ = self.draft.remove_from(&self.folder);
    }
}

fn not_written(target: &Path, error: &io::Error) -> EngineError {
    EngineError::Output {
        path: target.to_owned(),
        reason: error.to_string(),
    }
}

/// Папка этого файла. У имени без папки она текущая.
fn folder_of(target: &Path) -> &Path {
    let folder = target.parent().unwrap_or(target);
    if folder.as_os_str().is_empty() {
        return Path::new(".");
    }
    folder
}

fn open_folder_of(target: &Path, terms: &Publishing) -> Result<Folder> {
    if terms.folder.is_none() {
        let opened = Folder::open(folder_of(target), Links::Follow);
        return opened.map_err(|error| not_written(target, &error));
    }
    let opened = Folder::open(folder_of(target), Links::Refuse);
    let folder = opened.map_err(|_| EngineError::FolderChanged(folder_of(target).to_owned()))?;
    check(&folder, target, terms)?;
    Ok(folder)
}

/// Та ли это папка и там ли она, где её разрешили.
fn check(folder: &Folder, target: &Path, terms: &Publishing) -> Result<()> {
    let Some(FolderMark(allowed)) = terms.folder else {
        return Ok(());
    };
    let is_same = folder.identity().is_ok_and(|own| own == allowed);
    let is_there = folder.real_path().is_ok_and(|own| own == folder_of(target));
    if is_same && is_there {
        return Ok(());
    }
    Err(EngineError::FolderChanged(folder_of(target).to_owned()))
}

/// Временный файл другого процесса. Кто запустил помощника, тот за ним и убирает, если сам он не успел: помощник мог упасть.
///
/// Папку находят, пока файл только заведён, и держат её же: переименуют её потом или подменят — уберут всё равно там, где
/// писали.
pub struct DraftOfAnother {
    folder: Folder,
    draft: DraftFile,
    place: OsString,
}

impl DraftOfAnother {
    /// `target` — куда должен лечь готовый файл. `None` — рядом с ним такого файла нет: папку успели подменить.
    pub fn find(target: &Path, draft: DraftFile) -> io::Result<Option<Self>> {
        let known = Self {
            folder: Folder::open(folder_of(target), Links::Follow)?,
            draft,
            place: target.file_name().unwrap_or_default().to_owned(),
        };
        let is_here = known.folder.holds(known.draft.name(), known.draft.file);
        Ok((is_here || known.is_published()).then_some(known))
    }

    /// Встал ли он уже на своё место. Туда его ставят только дописанным, поэтому это и есть готовый файл.
    pub fn is_published(&self) -> bool {
        self.folder.holds(&self.place, self.draft.file)
    }

    /// Убирает недописанное. Чужого под тем же именем не трогает.
    pub fn remove(&self) -> io::Result<()> {
        self.draft.remove_from(&self.folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, sync::Arc};

    /// Папка проверки. Убирает её каждая проверка сама: упавшая оставляет следы.
    fn folder(name: &str) -> PathBuf {
        let name = format!("fasticreator-place-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    fn written(target: &Path, terms: Publishing) -> Result<UnfinishedFile> {
        let file = UnfinishedFile::on(target, &terms)?;
        std::fs::write(file.way_in(), "новое").unwrap();
        Ok(file)
    }

    fn left_in(folder: &Path) -> Vec<String> {
        let names = std::fs::read_dir(folder).unwrap();
        let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    const CAREFUL: Publishing = Publishing {
        if_taken: IfTaken::Refuse,
        folder: None,
    };

    /// Место заняли, пока писали. Чужой файл цел, а своего обломка не остаётся.
    #[test]
    fn a_file_that_appeared_meanwhile_is_not_replaced() {
        let folder = folder("taken");
        let target = folder.join("film.mp4");
        let pinned = Publishing {
            folder: Some(FolderMark::of(&folder).unwrap()),
            ..CAREFUL
        };
        for terms in [CAREFUL, pinned] {
            let file = written(&target, terms).unwrap();
            std::fs::write(&target, "чужое").unwrap();
            let refused = file.publish().unwrap_err();
            assert_eq!(refused, EngineError::PlaceTaken(target.clone()));
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "чужое");
            // Занято ещё до начала — и писать не начинают. Ссылка в никуда место тоже занимает.
            assert!(written(&target, terms).is_err());
            std::fs::remove_file(&target).unwrap();
            symlink("/nonexistent", &target).unwrap();
            assert!(written(&target, terms).is_err());
            std::fs::remove_file(&target).unwrap();
            written(&target, terms).unwrap().publish().unwrap();
            assert_eq!(left_in(&folder), ["film.mp4"]);
            std::fs::remove_file(&target).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Слова редактора ждут долго, и за это время на диске всё могло поменяться. Согласие на замену было о прежнем файле, черновик и папка — о прежних: сверяют их после слова.
    #[test]
    fn what_changed_while_the_word_was_awaited_is_not_touched() {
        let folder = folder("awaited");
        let target = folder.join("film.mp4");
        let pinned = FolderMark::of(&folder).unwrap();
        // Другая программа сохранила своё под тем именем, заменить которое согласились.
        std::fs::write(&target, "прежнее").unwrap();
        let agreed = Publishing {
            if_taken: IfTaken::ReplaceThis(FileMark::at(&target).unwrap()),
            folder: Some(pinned),
        };
        let file = written(&target, agreed).unwrap();
        let refused = file.publish_when(
            || {
                std::fs::remove_file(&target).unwrap();
                std::fs::write(&target, "чужое, и длиннее").unwrap();
                true
            },
            &AtomicBool::new(false),
        );
        assert_eq!(refused, Err(EngineError::PlaceTaken(target.clone())));
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "чужое, и длиннее"
        );
        assert_eq!(left_in(&folder), ["film.mp4"]);

        // Под именем черновика положили другой файл: его не публикуют и не удаляют.
        let file = written(&target, Publishing::default()).unwrap();
        let draft = folder.join(file.draft().name());
        let refused = file.publish_when(
            || {
                std::fs::remove_file(&draft).unwrap();
                std::fs::write(&draft, "подложенное").unwrap();
                true
            },
            &AtomicBool::new(false),
        );
        assert!(
            matches!(refused, Err(EngineError::Output { .. })),
            "{refused:?}"
        );
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "чужое, и длиннее"
        );
        assert_eq!(std::fs::read_to_string(&draft).unwrap(), "подложенное");
        std::fs::remove_file(draft).unwrap();

        // Папку, в которую разрешили писать, переименовали, а на её месте завели другую.
        let moved = folder.with_extension("moved");
        let terms = Publishing {
            folder: Some(pinned),
            ..Publishing::default()
        };
        let file = written(&target, terms).unwrap();
        let refused = file.publish_when(
            || {
                std::fs::rename(&folder, &moved).unwrap();
                std::fs::create_dir(&folder).unwrap();
                true
            },
            &AtomicBool::new(false),
        );
        assert_eq!(refused, Err(EngineError::FolderChanged(folder.clone())));
        assert_eq!(left_in(&folder), [""; 0]);
        assert_eq!(left_in(&moved), ["film.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
        std::fs::remove_dir_all(moved).unwrap();
    }

    /// Из двух, кто пишет один и тот же файл, место достаётся первому.
    #[test]
    fn the_second_writer_of_one_name_is_refused() {
        let folder = folder("two");
        let target = folder.join("film.mp4");
        let first = written(&target, CAREFUL).unwrap();
        let second = UnfinishedFile::on(&target, &CAREFUL).unwrap();
        std::fs::write(second.way_in(), "второе").unwrap();
        first.publish().unwrap();
        assert!(matches!(second.publish(), Err(EngineError::PlaceTaken(_))));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "новое");
        assert_eq!(left_in(&folder), ["film.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Временное имя видно всем, кто смотрит в папку. Подменили под ним файл ссылкой на чужой — чужой цел: пишут в открытый файл,
    /// а не по имени, публиковать подложенное отказываются и удалять его не станут.
    #[test]
    fn a_link_put_in_place_of_the_draft_leads_nowhere() {
        let folder = folder("planted");
        let (target, foreign) = (folder.join("film.mp4"), folder.join("letters.txt"));
        std::fs::write(&foreign, "чужое").unwrap();
        for terms in [CAREFUL, Publishing::default()] {
            let file = UnfinishedFile::on(&target, &terms).unwrap();
            let planted = folder.join(file.draft().name());
            std::fs::remove_file(&planted).unwrap();
            symlink(&foreign, &planted).unwrap();
            std::fs::write(file.way_in(), "новое").unwrap();
            assert_eq!(std::fs::read_to_string(&foreign).unwrap(), "чужое");
            assert!(matches!(file.publish(), Err(EngineError::Output { .. })));
            assert!(planted.symlink_metadata().is_ok(), "удалили чужую ссылку");
            assert!(!target.exists());
            std::fs::remove_file(&planted).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Имена не повторяются и не угадываются, занятое не открывают, а в отказе удалять ещё нечего.
    #[test]
    fn a_draft_is_always_a_new_file() {
        let folder = folder("new");
        let target = folder.join("film.mp4");
        let [one, other] = [CAREFUL; 2].map(|terms| UnfinishedFile::on(&target, &terms).unwrap());
        assert_ne!(one.draft(), other.draft());
        assert!(!one.draft().name.contains(&std::process::id().to_string()));
        assert!(one.folder.create_new(other.draft().name()).is_err());
        let foreign = folder.join("foreign");
        std::fs::write(&foreign, "чужое").unwrap();
        symlink(&foreign, folder.join("link")).unwrap();
        assert!(one.folder.create_new(OsStr::new("link")).is_err());
        drop((one, other));
        std::fs::write(&target, "чужое").unwrap();
        assert!(UnfinishedFile::on(&target, &CAREFUL).is_err());
        assert_eq!(left_in(&folder), ["film.mp4", "foreign", "link"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Помощник упал. Папку к этому времени переименовали, а на её место поставили другую — с файлом под тем же именем. Своё
    /// убрано там, где писали, чужое цело. Успел опубликовать — это видно, и готовое никто не удалит.
    #[test]
    fn another_process_cleans_only_its_own_draft() {
        let root = folder("another");
        let (own, moved) = (root.join("own"), root.join("moved"));
        std::fs::create_dir(&own).unwrap();
        let target = own.join("film.mp4");
        let begin = || {
            let file = written(&target, CAREFUL).unwrap();
            let known = DraftOfAnother::find(&target, file.draft().clone()).unwrap();
            (file, known.unwrap())
        };
        let (file, known) = begin();
        let name = file.draft().name().to_owned();
        assert!(!known.is_published());
        // Упавший процесс за собой не убирает.
        std::mem::forget(file);
        std::fs::rename(&own, &moved).unwrap();
        std::fs::create_dir(&own).unwrap();
        std::fs::write(own.join(&name), "чужое").unwrap();
        known.remove().unwrap();
        assert_eq!(left_in(&moved), <[String; 0]>::default());
        assert_eq!(std::fs::read_to_string(own.join(&name)).unwrap(), "чужое");
        std::fs::remove_file(own.join(&name)).unwrap();

        // Своего файла под его именем больше нет, а чужой с тем же именем есть.
        let (file, known) = begin();
        let planted = own.join(file.draft().name());
        std::fs::remove_file(&planted).unwrap();
        std::fs::write(&planted, "чужое").unwrap();
        known.remove().unwrap();
        assert_eq!(std::fs::read_to_string(&planted).unwrap(), "чужое");
        assert!(
            DraftOfAnother::find(&target, file.draft().clone())
                .unwrap()
                .is_none()
        );
        std::fs::remove_file(&planted).unwrap();

        let (file, known) = begin();
        file.publish().unwrap();
        assert!(known.is_published());
        known.remove().unwrap();
        assert_eq!(left_in(&own), ["film.mp4"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Файл дописан, а перед самым переездом передумали: на месте ничего не появилось, а прежнее цело.
    #[test]
    fn a_cancel_right_before_the_move_publishes_nothing() {
        let folder = folder("late-cancel");
        let target = folder.join("film.mp4");
        let file = written(&target, CAREFUL).unwrap();
        let stopped = file.publish_unless(&AtomicBool::new(true));
        assert_eq!(stopped, Err(EngineError::Cancelled));
        assert_eq!(left_in(&folder), <[String; 0]>::default());
        std::fs::write(&target, "прежнее").unwrap();
        let file = written(&target, Publishing::default()).unwrap();
        assert!(file.publish_unless(&AtomicBool::new(true)).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "прежнее");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Передумали, пока шли сверки с диском: прежний файл цел. Отмену смотрят последней, вплотную к переименованию — проверка
    /// поднимает её после всех сверок, и код, который смотрит отмену раньше, здесь заменил бы файл.
    #[test]
    fn a_cancel_that_comes_while_the_disk_is_checked_keeps_the_former_file() {
        let folder = folder("cancel-while-checking");
        let target = folder.join("film.mp4");
        std::fs::write(&target, "прежнее").unwrap();
        let mut file = written(&target, Publishing::default()).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let raised = Arc::clone(&cancel);
        file.after_checks = Some(Box::new(move || raised.store(true, Ordering::Release)));
        let refused = file.publish_when(|| true, &cancel);
        assert_eq!(refused, Err(EngineError::Cancelled));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "прежнее");
        assert_eq!(left_in(&folder), ["film.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// «Заменён» говорят по тому, что сделали, а не по тому, что разрешили: согласный на замену файл могли унести.
    #[test]
    fn only_a_file_that_lay_there_is_called_replaced() {
        let folder = folder("landed");
        let target = folder.join("film.mp4");
        std::fs::write(&target, "прежнее").unwrap();
        let agreed = Publishing {
            if_taken: IfTaken::ReplaceThis(FileMark::at(&target).unwrap()),
            ..CAREFUL
        };
        let file = written(&target, agreed).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(file.publish_when(|| true, &cancel), Ok(Landed::OverAFile));
        std::fs::remove_file(&target).unwrap();
        for terms in [agreed, Publishing::default()] {
            let file = written(&target, terms).unwrap();
            let landed = file.publish_when(|| true, &cancel);
            assert_eq!(landed, Ok(Landed::OnAFreePlace));
            std::fs::remove_file(&target).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Человек согласился заменить — файл заменён, как и раньше.
    #[test]
    fn an_agreed_replacement_replaces() {
        let folder = folder("replace");
        let target = folder.join("film.mp4");
        std::fs::write(&target, "прежнее").unwrap();
        let file = written(&target, Publishing::default()).unwrap();
        file.publish().unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "новое");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// На месте разрешённой папки оказалась ссылка или другая папка: ни до начала, ни в конце туда не пишут.
    /// Согласились заменить один файл. Он тот же — его заменяют. Пропал — место свободно. Лежит другой или переписанный — его не трогают, когда бы он ни появился.
    #[test]
    fn only_the_agreed_file_is_replaced() {
        let folder = folder("agreed");
        let target = folder.join("film.mp4");
        std::fs::write(&target, "прежнее").unwrap();
        let agreed = || Publishing {
            if_taken: IfTaken::ReplaceThis(FileMark::at(&target).unwrap()),
            folder: None,
        };
        let terms = agreed();
        assert!(terms.is_free(&target));
        written(&target, terms).unwrap().publish().unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "новое");

        // Прежнего согласия на новый файл нет: ни до начала, ни когда всё уже записано.
        assert!(!terms.is_free(&target));
        assert!(written(&target, terms).is_err());
        let terms = agreed();
        let file = written(&target, terms).unwrap();
        std::fs::write(&target, "чужое, и длиннее").unwrap();
        let refused = file.publish().unwrap_err();
        assert_eq!(refused, EngineError::PlaceTaken(target.clone()));
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "чужое, и длиннее"
        );

        let terms = agreed();
        let file = written(&target, terms).unwrap();
        std::fs::remove_file(&target).unwrap();
        file.publish().unwrap();
        assert_eq!(left_in(&folder), ["film.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_that_was_swapped_gets_nothing() {
        type Swap = fn(&Path, &Path);
        let swaps: [Swap; 2] = [
            |allowed, elsewhere| symlink(elsewhere, allowed).unwrap(),
            |allowed, _| std::fs::create_dir(allowed).unwrap(),
        ];
        for (number, swap) in swaps.into_iter().enumerate() {
            let root = folder(&format!("swap-{number}"));
            let (allowed, elsewhere) = (root.join("allowed"), root.join("elsewhere"));
            std::fs::create_dir(&allowed).unwrap();
            std::fs::create_dir(&elsewhere).unwrap();
            let terms = Publishing {
                if_taken: IfTaken::Replace,
                folder: Some(FolderMark::of(&allowed).unwrap()),
            };
            let target = allowed.join("film.mp4");
            let begun = written(&target, terms).unwrap();
            let moved = root.join("moved");
            std::fs::rename(&allowed, &moved).unwrap();
            swap(&allowed, &elsewhere);
            let changed = EngineError::FolderChanged(allowed.clone());
            assert_eq!(begun.publish().unwrap_err(), changed);
            assert_eq!(written(&target, terms).err(), Some(changed));
            for folder in [&moved, &elsewhere, &allowed] {
                assert_eq!(left_in(folder), <[String; 0]>::default());
            }
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    /// Весь экспорт, кроме видеоблока: файл пишется в закреплённую папку, а занятое посреди работы место остаётся чужим.
    #[test]
    fn an_export_keeps_to_its_folder_and_leaves_a_foreign_file_alone() {
        use crate::{
            export::{
                Container, ExportErrand, ExportSettings, SoundTrack, VideoCodec,
                stand::export_with_ready_picture,
            },
            test_support::{clip, gpu, range, segment, solid, timeline},
            timeline::{PixelSize, VisualContent, VisualStyle},
        };
        let folder = folder("export");
        let target = folder.join("film.mp4");
        let red = VisualContent::Media(segment(solid("c03030"), 0.0));
        let montage = timeline(vec![vec![clip(1, red, VisualStyle::default())]]);
        let settings = ExportSettings {
            path: target.clone(),
            publishing: Publishing {
                if_taken: IfTaken::Refuse,
                folder: Some(FolderMark::of(&folder).unwrap()),
            },
            range: range(0.0, 0.2),
            size: PixelSize {
                width: 64,
                height: 64,
            },
            frame_rate: montage.frame_rate,
            container: Container::Mp4,
            codec: VideoCodec::Hevc,
            video_bit_rate: 1_000_000,
            sound: SoundTrack::None,
        };
        let run = |after_frame: &mut dyn FnMut()| {
            let mut progress = |_| after_frame();
            let cancel = Default::default();
            let errand = ExportErrand::default();
            export_with_ready_picture(errand, &gpu(), &montage, &settings, &cancel, &mut progress)
        };
        run(&mut || {}).unwrap();
        // Оглавление в начале: ради этого FFmpeg открывает файл второй раз, и дорога к нему обязана работать.
        let film = std::fs::read(&target).unwrap();
        let place_of = |part: &[u8]| film.windows(4).position(|own| own == part).unwrap();
        assert!(place_of(b"moov") < place_of(b"mdat"));
        std::fs::remove_file(&target).unwrap();
        let taken = run(&mut || std::fs::write(&target, "чужое").unwrap());
        assert_eq!(taken, Err(EngineError::PlaceTaken(target.clone())));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "чужое");
        assert_eq!(left_in(&folder), ["film.mp4"]);
        std::fs::remove_file(&target).unwrap();

        // Последний кадр готов, а право отозвали: проверяют и после него.
        let cancel = AtomicBool::new(false);
        let mut progress = |done: f64| cancel.store(done >= 1.0, Ordering::Relaxed);
        let errand = ExportErrand::default();
        let stopped =
            export_with_ready_picture(errand, &gpu(), &montage, &settings, &cancel, &mut progress);
        assert!(
            cancel.load(Ordering::Relaxed),
            "до последнего кадра не дошли"
        );
        assert_eq!(stopped, Err(EngineError::Cancelled));
        assert_eq!(left_in(&folder), <[String; 0]>::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_link_is_not_a_folder_to_remember() {
        let root = folder("mark");
        let (real, link) = (root.join("real"), root.join("link"));
        std::fs::create_dir(&real).unwrap();
        symlink(&real, &link).unwrap();
        assert!(FolderMark::of(&real).is_ok());
        assert!(FolderMark::of(&link).is_err());
        // Ссылка бывает и посередине пути.
        std::fs::create_dir(real.join("inner")).unwrap();
        assert!(FolderMark::of(&link.join("inner")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
