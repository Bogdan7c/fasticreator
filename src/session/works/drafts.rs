//! Готовые файлы, которые ещё не на своём месте.
//!
//! Служба пишет черновик рядом с местом ([`DraftFile`]), а место ему даёт образец. Сначала ядро под замком сверяет входы, права и отмену, и только
//! потом файл переезжает: одним движением и только на свободное место. Правку, ради которой он сделан, отвергли — файл убирают ([`Placed`]). Поэтому
//! отменённое и устаревшее не оставляет на диске ничего, а чужого не затирает.
//!
//! На случай, если программа упадёт, о каждом черновике и о каждом поставленном файле, которого ещё не приняли, есть пометка в [`DraftBook`]. Черновики
//! при следующем запуске убирают. Поставленный файл не трогают: принять его могли в последний миг, и стереть нужное хуже, чем оставить лишнее. Но тот же
//! заказ возьмёт его готовым ([`MadeBefore`]).
use super::{
    draft_book::{Claim, DraftBook, Mark, Noted, hex, remove},
    tools::FileLook,
};
use document::file_look::take_after;
use kernel::{NotPublished, reasons};
use protocol::{Refusal, RefusalCode};
use sha2::{Digest as _, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
};

/// Сколько байт читать за раз, когда считают имя по содержимому.
const CHUNK: usize = 1 << 20;

/// Готовое, которому осталось занять своё место.
pub trait Draft: Send {
    /// Где оно окажется. Правка вправе назвать этот файл, хотя его ещё нет. `None` — называть его в правке незачем.
    fn place(&self) -> Option<&Path> {
        None
    }

    /// Даёт готовому его имя. Зовут один раз, вне замка и только с разрешения ядра. Обратно этого уже не взять, поэтому здесь один переезд, а всё
    /// долгое — раньше.
    fn publish(self: Box<Self>) -> Result<Placed, Refusal>;
}

/// Готовое на своём месте, но ещё не принятое. Бросили — его убирают: ради чего его делали, того не вышло.
#[must_use = "брошенное убирают с места"]
pub struct Placed(Pending);

enum Pending {
    /// Такого не убирают, чем бы работа ни кончилась.
    Nothing,
    /// Поставлен этой работой. Не нужен ей — а нужен ли соседней, знает место.
    Own { claim: Claim, mark: Mark },
    /// Остался от упавшего запуска. Приняли его тогда или нет, неизвестно, поэтому его только берут, но не убирают.
    Found(Mark),
}

impl Placed {
    /// Модель нужна всем, а чужой файл не наш.
    pub const fn for_good() -> Self {
        Self(Pending::Nothing)
    }

    /// Готовое приняли.
    pub fn keep(mut self) {
        match std::mem::replace(&mut self.0, Pending::Nothing) {
            Pending::Nothing => {}
            Pending::Own { claim, mark } => {
                claim.keep();
                mark.erase();
            }
            Pending::Found(mark) => mark.erase(),
        }
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        if let Pending::Own { claim, mark } = std::mem::replace(&mut self.0, Pending::Nothing) {
            drop(claim);
            mark.erase();
        }
    }
}

/// Ставит готовое на место, когда разрешит `begin`. Не разрешили — черновики исчезают вместе с `drafts`. Не встал один — убирают и те, что встали
/// раньше. О каждом вставшем говорят `placed_one`: зависшим переезд считают по одному файлу, а не по всем вместе.
pub(super) fn publish(
    drafts: Vec<Box<dyn Draft>>,
    begin: impl FnOnce() -> Result<(), NotPublished>,
    placed_one: impl Fn(),
) -> Result<Vec<Placed>, NotPublished> {
    begin()?;
    let drafts = drafts.into_iter();
    let placed = drafts.map(|draft| draft.publish().inspect(|_| placed_one()));
    let placed: Result<_, _> = placed.collect();
    placed.map_err(NotPublished::Refused)
}

/// Куда встанет файл.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Сюда и только сюда. Занято — отказ: чужого не заменяют.
    Exactly(PathBuf),
    /// В эту папку, под именем по содержимому. Такой там уже есть — второй ни к чему.
    ByContent { folder: PathBuf, extension: String },
    /// Сюда, даже если занято: заказчик сам велел заменить. Заводит его [`over`](Self::over).
    Over(FileLook),
}

impl Place {
    /// Поверх того, что лежит там сейчас. Согласие заказчика — на этот самый файл: появится за время работы другой, и его не тронут. Прежнего уже не вернуть,
    /// поэтому правке, которую могут не взять, такой файл не пара: только итогу, который целиком в ответе. Смотрит на диск.
    pub fn over(place: PathBuf) -> Self {
        Self::Over(FileLook::at(place))
    }

    fn folder(&self) -> &Path {
        match self {
            Self::Exactly(place) => folder_of(place),
            Self::Over(look) => folder_of(look.path()),
            Self::ByContent { folder, .. } => folder,
        }
    }

    fn extension(&self) -> Option<OsString> {
        match self {
            Self::Exactly(place) => place.extension().map(ToOwned::to_owned),
            Self::Over(look) => look.path().extension().map(ToOwned::to_owned),
            Self::ByContent { extension, .. } => Some(extension.into()),
        }
    }
}

fn folder_of(place: &Path) -> &Path {
    place.parent().unwrap_or(Path::new("."))
}

/// Файл, который ещё пишут. Лежит в папке будущего места: переезд между дисками был бы уже копированием. Бросили — его нет.
pub struct DraftFile {
    draft: PathBuf,
    /// Пометка уходит после самого черновика.
    _noted: Noted,
    place: Place,
    book: DraftBook,
    made_for: String,
}

impl DraftBook {
    /// Заводит пустой черновик рядом с местом. `made_for` — из чего и как делают файл: по этим словам его узнает повтор того же заказа. Ревизий и
    /// номеров работы среди них не бывает: после перезапуска они начинаются сначала, и чужое сошло бы за своё.
    pub fn draft(&self, place: Place, made_for: &str) -> Result<DraftFile, Refusal> {
        let (draft, noted) = self.begin(place.folder(), place.extension())?;
        Ok(DraftFile {
            draft,
            _noted: noted,
            place,
            book: self.clone(),
            made_for: made_for.to_owned(),
        })
    }

    /// Файл, который упавший запуск сделал ради того же и не успел принять.
    pub fn made_before(&self, made_for: &str) -> Option<MadeBefore> {
        let (place, mark) = self.left_for(made_for)?;
        Some(MadeBefore { place, mark })
    }
}

impl DraftFile {
    /// Сюда и пишут. Файл уже есть и пуст.
    pub fn path(&self) -> &Path {
        &self.draft
    }

    /// Дописано. Имя обещает, что внутри всё на месте, поэтому сначала данные доходят до диска. Дальше файл не меняют.
    pub fn seal(self) -> Result<ReadyFile, Refusal> {
        let not_sealed = |error: io::Error| not_written(&self.draft, &error);
        let file = File::open(&self.draft).map_err(not_sealed)?;
        if let Place::Over(look) = &self.place
            && let Ok(former) = fs::metadata(look.path())
        {
            // Права у файла остаются, какие были: заменить просили содержимое.
            take_after(&file, &former);
        }
        file.sync_all().map_err(not_sealed)?;
        let place = match &self.place {
            Place::Exactly(place) => place.clone(),
            Place::Over(look) => look.path().to_owned(),
            Place::ByContent { folder, extension } => {
                let name = name_by_content(file).map_err(not_sealed)?;
                folder.join(format!("{name}.{extension}"))
            }
        };
        Ok(ReadyFile { place, draft: self })
    }
}

impl Drop for DraftFile {
    /// После переезда по прежнему имени уже пусто.
    fn drop(&mut self) {
        remove(&self.draft);
    }
}

/// Дописанный файл, который ждёт места.
pub struct ReadyFile {
    place: PathBuf,
    draft: DraftFile,
}

impl Draft for ReadyFile {
    fn place(&self) -> Option<&Path> {
        Some(&self.place)
    }

    fn publish(self: Box<Self>) -> Result<Placed, Refusal> {
        let Self { place, draft } = *self;
        if let Place::Over(look) = &draft.place {
            return replace(&draft.draft, look);
        }
        // Раньше переезда: упадёт программа между ними — пометка ни на что не укажет, и это безвредно.
        let mark = draft.book.mark(&draft.made_for, &draft.draft, &place)?;
        // Имя по содержимому и тот же размер — тот же файл, кто бы его ни положил.
        let is_same = || {
            matches!(draft.place, Place::ByContent { .. })
                && size_of(&place) == size_of(&draft.draft)
        };
        let claim = match draft.book.spot(&place).occupy(&draft.draft, is_same) {
            Ok(Some(claim)) => claim,
            Ok(None) => {
                mark.erase();
                return Ok(Placed::for_good());
            }
            Err(error) => {
                mark.erase();
                return Err(match error.kind() {
                    io::ErrorKind::AlreadyExists => {
                        Refusal::new(RefusalCode::Conflict).because(reasons::PLACE_TAKEN)
                    }
                    _ => not_written(&place, &error),
                });
            }
        };
        // С этого мига файл убирают, если дальше что-нибудь не выйдет, хотя бы и сама запись папки.
        let placed = Placed(Pending::Own { claim, mark });
        sync_folder(draft.place.folder()).map_err(|error| not_written(&place, &error))?;
        Ok(placed)
    }
}

/// Ставит черновик поверх файла, на замену которого согласились. Пометки о нём нет: убирать его некому, что бы ни случилось дальше.
fn replace(draft: &Path, over: &FileLook) -> Result<Placed, Refusal> {
    let place = over.path();
    if !over.is_same() {
        return Err(Refusal::new(RefusalCode::Conflict).because(reasons::PLACE_TAKEN));
    }
    let moved = fs::rename(draft, place).and_then(|()| sync_folder(folder_of(place)));
    moved.map_err(|error| not_written(place, &error))?;
    Ok(Placed::for_good())
}

/// Файл упавшего запуска: его поставили, а принять не успели. Делать второй раз не надо, осталось принять. Не дошло до приёма и в этот раз — и он, и
/// пометка о нём остаются.
pub struct MadeBefore {
    place: PathBuf,
    mark: Mark,
}

impl Draft for MadeBefore {
    fn place(&self) -> Option<&Path> {
        Some(&self.place)
    }

    fn publish(self: Box<Self>) -> Result<Placed, Refusal> {
        Ok(Placed(Pending::Found(self.mark)))
    }
}

fn name_by_content(mut file: File) -> io::Result<String> {
    let mut sum = Sha256::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(hex(&sum.finalize()));
        }
        sum.update(&chunk[..read]);
    }
}

fn size_of(file: &Path) -> Option<u64> {
    fs::metadata(file).ok().map(|found| found.len())
}

/// Новое имя живёт в папке, и до диска доходит вместе с ней.
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return File::open(folder)?.sync_all();
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(())
    }
}

/// Путь остаётся владельцу, а заказчику — вид беды.
pub(super) fn not_written(place: &Path, error: &io::Error) -> Refusal {
    eprintln!("{} не записан: {error}", place.display());
    Refusal::new(RefusalCode::Failed)
        .because(reasons::RESULT_NOT_STORED)
        .with("why", error.kind().to_string())
}
