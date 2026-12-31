//! Готовые файлы, которые ещё не на своём месте.
//!
//! Служба пишет черновик рядом с местом ([`DraftFile`]), а место ему даёт образец. Сначала ядро под замком сверяет входы, права и отмену, и только
//! потом файл переезжает: одним движением и только на свободное место. Правку, ради которой он сделан, отвергли — файл убирают ([`Placed`]), но лишь тот
//! самый, который поставили: заменили его тем временем — он уже чужой. Файл, названный по содержимому, не убирают вовсе: такой же мог понадобиться другому
//! запуску программы, а о нём здесь не знают. Лишний файл лучше пропавшего.
//!
//! Заменить лежащее можно только с согласия ([`Replacement`]), и это всегда последний шаг работы: прежнего уже не вернуть, а значит, после него нечему
//! отказывать.
//!
//! На случай, если программа упадёт, о каждом черновике и о каждом поставленном файле, которого ещё не приняли, есть пометка в [`DraftBook`]. Черновики
//! при следующем запуске убирают. Поставленный файл не трогают: принять его могли в последний миг, и стереть нужное хуже, чем оставить лишнее. Но тот же
//! заказ возьмёт его готовым ([`MadeBefore`]).
use super::{
    draft_book::{Disk, DraftBook, Mark, Noted, remove, sum_of},
    tools::FileLook,
    underway::{Steps, left},
};
use document::{atomic_file, file_look::take_after, file_stamp::FileStamp};
use kernel::{NotPublished, reasons};
use protocol::{Refusal, RefusalCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

/// Готовое, которому осталось занять своё место. Службе его дают (`seal`, [`Underway::made_before`](super::underway::Underway::made_before),
/// [`ModelShelf::ready`](super::known_models::ModelShelf::ready)), и отдаёт она его образцу. Поставить его сама она не может.
pub struct Ready(Box<dyn Draft>);

impl Ready {
    /// Где оно окажется. Правка вправе назвать этот файл, хотя его ещё нет. `None` — называть его в правке незачем.
    pub fn place(&self) -> Option<&Path> {
        self.0.place()
    }

    pub(super) fn of(draft: impl Draft + 'static) -> Self {
        Self(Box::new(draft))
    }

    pub(super) fn publish(self) -> Result<Placed, Refusal> {
        self.0.publish()
    }

    #[cfg(test)]
    pub(super) fn content(&self) -> Option<Vec<u8>> {
        self.0.content()
    }

    #[cfg(test)]
    pub(super) fn made_for(&self) -> Option<&str> {
        self.0.made_for()
    }
}

/// То же изнутри.
pub(super) trait Draft: Send {
    /// [`Ready::place`].
    fn place(&self) -> Option<&Path> {
        None
    }

    /// Даёт готовому его имя. Зовут один раз, вне замка и только с разрешения ядра. Обратно этого уже не взять, поэтому здесь один переезд, а всё
    /// долгое — раньше.
    fn publish(self: Box<Self>) -> Result<Placed, Refusal>;

    /// Что внутри: проверка сверяет файлы двух работ.
    #[cfg(test)]
    fn content(&self) -> Option<Vec<u8>> {
        None
    }

    /// Слова, по которым его узнают после падения.
    #[cfg(test)]
    fn made_for(&self) -> Option<&str> {
        None
    }
}

/// Готовое на своём месте, но ещё не принятое. Бросили — его убирают: ради чего его делали, того не вышло.
#[must_use = "брошенное убирают с места"]
pub(super) struct Placed(Pending);

enum Pending {
    /// Такого не убирают, чем бы работа ни кончилась.
    Nothing,
    /// Поставлен этой работой на названное ей место. `look` — каким он встал: другой на его месте — уже не наш. `sum` — сумма содержимого.
    Own {
        look: FileLook,
        sum: String,
        mark: Mark,
    },
    /// Назван по содержимому или остался от упавшего запуска. Нужен ли он кому-нибудь ещё, не узнать, поэтому его только берут, но не убирают. Не приняли — пометка
    /// остаётся, и повтор того же заказа найдёт его готовым.
    Kept(Mark),
}

/// Чем кончилось для файлов, которые уже на месте.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Accepted,
    Refused,
}

impl Placed {
    /// Модель нужна всем, а чужой файл не наш.
    pub const fn for_good() -> Self {
        Self(Pending::Nothing)
    }

    /// Готовое приняли.
    pub fn keep_all(placed: Vec<Self>) {
        settle_all(placed, Verdict::Accepted);
    }

    /// Готовое отвергли, или до приёма не дошло.
    pub fn take_back_all(placed: Vec<Self>) {
        settle_all(placed, Verdict::Refused);
    }

    /// Что после этого надо сделать, на каком диске и чья это книга.
    fn chore(
        &mut self,
        verdict: Verdict,
    ) -> Option<(DraftBook, Disk, impl FnOnce() + Send + use<>)> {
        let pending = std::mem::replace(&mut self.0, Pending::Nothing);
        let (look, mark) = match (pending, verdict) {
            // Имя обещает содержимое всем, и такой же файл мог здесь найти и принять кто угодно, в том числе другой запуск. Кто и как его ставил, неважно.
            (Pending::Own { look, sum, .. }, Verdict::Refused)
                if is_named_by_content(look.path(), &sum) =>
            {
                return None;
            }
            (Pending::Own { look, mark, .. }, Verdict::Refused) => (Some(look), mark),
            (Pending::Own { mark, .. } | Pending::Kept(mark), Verdict::Accepted) => (None, mark),
            // О непринятом помнят дальше.
            (Pending::Nothing | Pending::Kept(_), _) => return None,
        };
        let book = mark.book();
        let disk = look.as_ref().map_or(Disk::OfTheBook, FileLook::disk);
        let spot = look.as_ref().map(|look| book.spot(look.path()));
        let chore = move || {
            if let (Some(look), Some(spot)) = (look, spot) {
                let _entered = spot.enter();
                if look.is_there() && look.is_same() {
                    remove(look.path());
                }
            }
            mark.erase();
        };
        Some((book, disk, chore))
    }
}

/// Зовут ли файл по его содержимому: [`Place::ByContent`]. Большие буквы или малые, неважно: на Windows и macOS это одно и то же имя.
fn is_named_by_content(place: &Path, sum: &str) -> bool {
    let name = place.file_name().and_then(|name| name.to_str());
    let head = name.and_then(|name| name.get(..sum.len()));
    head.is_some_and(|head| head.eq_ignore_ascii_case(sum))
}

/// Одно дело на диск, сколько бы файлов работа на него ни поставила.
fn settle_all(mut placed: Vec<Placed>, verdict: Verdict) {
    let mut by_disk = HashMap::new();
    for (book, disk, chore) in placed.iter_mut().filter_map(|own| own.chore(verdict)) {
        let (_, chores) = by_disk.entry(disk).or_insert_with(|| (book, Vec::new()));
        chores.push(chore);
    }
    for (disk, (book, chores)) in by_disk {
        book.aside(disk, move || chores.into_iter().for_each(|chore| chore()));
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        if let Some((book, disk, chore)) = self.chore(Verdict::Refused) {
            book.aside(disk, chore);
        }
    }
}

/// Ставит готовое на место, когда разрешит `begin`. Не разрешили — черновики исчезают вместе с `drafts`. Не встал один или велели остановиться — убирают и те, что
/// встали раньше: половины не бывает. На каждый следующий спрашивают разрешения у `next`: и «Стоп» между ними слышат, и зависшим считают один файл, а не все вместе.
pub(super) fn publish(
    drafts: Vec<Ready>,
    begin: impl FnOnce() -> Result<(), NotPublished>,
    next: impl Fn() -> Result<(), NotPublished>,
) -> Result<Vec<Placed>, NotPublished> {
    begin()?;
    let mut placed = Vec::new();
    for draft in drafts {
        // Первый встаёт всегда: разрешили именно это, и «Стоп» после разрешения его уже не касается.
        let may_go = if placed.is_empty() { Ok(()) } else { next() };
        match may_go.and_then(|()| draft.publish().map_err(NotPublished::Refused)) {
            Ok(next) => placed.push(next),
            Err(why) => {
                Placed::take_back_all(placed);
                return Err(why);
            }
        }
    }
    Ok(placed)
}

/// Куда встанет файл.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Сюда и только сюда. Занято — отказ: чужого не заменяют.
    Exactly(PathBuf),
    /// В эту папку, под именем по содержимому. Такой там уже есть — второй ни к чему. `part` — который это из файлов одной работы: имени у него ещё нет, а отличать их
    /// надо. У единственного — ноль.
    ByContent {
        folder: PathBuf,
        extension: String,
        part: u32,
    },
}

/// Вид файла в тот миг, когда человек или программа согласились его заменить. Строка непрозрачная: приходит в отказе [`reasons::PLACE_TAKEN`], поле `lies`, и
/// возвращается во входе следующей просьбы. Согласие — на этот самый файл: сменят его, пока работа ждёт или идёт, — нужно новое.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileSeen(String);

impl FileSeen {
    /// Человек сам выбрал это место в системном окне и согласился заменить то, что там лежит. Зовёт это только окно, сразу после его ответа и в том же потоке, который
    /// ответа ждал: идти надо на диск. `None` — заменять нечего: тогда просят [`Place::Exactly`], и появится там что-нибудь — откажут.
    ///
    /// Службе это запрещено, и за этим следит проверка архитектуры: согласие, которое она выдала бы себе сама, — не согласие.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе, которая заменяет файл")
    )]
    pub fn agreed_by_person(place: &Path) -> Option<Self> {
        Self::at(place)
    }

    /// Каким он лежит сейчас.
    pub(super) fn at(place: &Path) -> Option<Self> {
        FileStamp::at(place).as_ref().map(Self::of)
    }

    fn of(stamp: &FileStamp) -> Self {
        // Приметы называют устройство и номер файла, а чужой программе это ни к чему.
        let sum = Sha256::digest(stamp.written_out());
        Self(sum.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

/// Чего черновик дожидается.
enum Goal {
    At(Place),
    /// Встать поверх того файла, на замену которого согласились.
    Over {
        place: PathBuf,
        agreed: FileSeen,
    },
}

impl Goal {
    fn folder(&self) -> &Path {
        match self {
            Self::At(Place::ByContent { folder, .. }) => folder,
            Self::At(Place::Exactly(place)) | Self::Over { place, .. } => {
                place.parent().unwrap_or(Path::new("."))
            }
        }
    }

    fn extension(&self) -> Option<OsString> {
        match self {
            Self::At(Place::ByContent { extension, .. }) => Some(extension.into()),
            Self::At(Place::Exactly(place)) | Self::Over { place, .. } => {
                place.extension().map(ToOwned::to_owned)
            }
        }
    }
}

/// Место занято. Что там лежит, сказано видом: согласятся заменить — вернут его.
fn taken(place: &Path) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Conflict).because(reasons::PLACE_TAKEN);
    refusal.with("lies", FileSeen::at(place).map(|seen| seen.0))
}

/// Файл, который ещё пишут. Лежит в папке будущего места: переезд между дисками был бы уже копированием. Бросили — его нет.
pub struct DraftFile {
    draft: PathBuf,
    /// Пометка уходит после самого черновика.
    _noted: Noted,
    goal: Goal,
    book: DraftBook,
    made_for: String,
    /// Кому рассказывать, пока считают сумму: у гигабайтов это не мгновение.
    steps: Option<Steps>,
}

impl DraftBook {
    /// Заводит пустой черновик рядом с местом. `made_for` — из чего и как делают файл ([`recipe`](super::recipe)): по этим словам его узнает повтор того же заказа.
    pub(super) fn draft(
        &self,
        place: Place,
        made_for: &str,
        steps: Option<Steps>,
    ) -> Result<DraftFile, Refusal> {
        self.draft_for(Goal::At(place), made_for, steps)
    }

    /// То же, но дописанное встанет поверх лежащего.
    pub(super) fn draft_over(
        &self,
        place: PathBuf,
        agreed: FileSeen,
        steps: Option<Steps>,
    ) -> Result<OverDraft, Refusal> {
        let draft = self.draft_for(Goal::Over { place, agreed }, "", steps)?;
        Ok(OverDraft(draft))
    }

    fn draft_for(
        &self,
        goal: Goal,
        made_for: &str,
        steps: Option<Steps>,
    ) -> Result<DraftFile, Refusal> {
        let (draft, noted) = self.begin(goal.folder(), goal.extension())?;
        Ok(DraftFile {
            draft,
            _noted: noted,
            goal,
            book: self.clone(),
            made_for: made_for.to_owned(),
            steps,
        })
    }

    /// Файл, который ради того же уже поставили, но не приняли: программа упала, или правку отвергли. Читает его целиком и на каждом куске спрашивает `steps`.
    pub(super) fn made_before(&self, made_for: &str, steps: Option<&Steps>) -> Option<Ready> {
        let (look, mark) = self.left_for(made_for, steps)?;
        Some(Ready::of(MadeBefore { look, mark }))
    }
}

impl DraftFile {
    /// Сюда и пишут. Файл уже есть и пуст.
    pub fn path(&self) -> &Path {
        &self.draft
    }

    /// Дописано. Имя обещает, что внутри всё на месте, поэтому сначала данные доходят до диска. Дальше файл не меняют. Здесь же всё долгое: считают сумму, а под
    /// именем по содержимому смотрят, что там уже лежит.
    pub fn seal(self) -> Result<Ready, Refusal> {
        self.finish().map(Ready::of)
    }

    fn finish(self) -> Result<ReadyFile, Refusal> {
        let not_sealed = |error: io::Error| match error.kind() {
            io::ErrorKind::Interrupted => left(),
            _ => not_written(&self.draft, &error),
        };
        let file = File::open(&self.draft).map_err(not_sealed)?;
        let steps = self.steps.as_ref();
        // Вид снимают до суммы: допиши кто-нибудь файл, пока её считают, она была бы уже не о нём.
        let look_at = |file: &File| FileLook::of(self.draft.clone(), file);
        let look;
        let (place, sum, twin) = match &self.goal {
            Goal::Over { place, .. } => {
                if let Ok(former) = fs::metadata(place) {
                    // Права у файла остаются, какие были: заменить просили содержимое.
                    take_after(&file, &former);
                }
                file.sync_all().map_err(not_sealed)?;
                look = look_at(&file);
                (place.clone(), String::new(), None)
            }
            Goal::At(place) => {
                file.sync_all().map_err(not_sealed)?;
                look = look_at(&file);
                let sum = sum_of(file, steps).map_err(not_sealed)?;
                match place {
                    Place::Exactly(place) => (place.clone(), sum, None),
                    Place::ByContent {
                        folder, extension, ..
                    } => {
                        let place = folder.join(format!("{sum}.{extension}"));
                        let twin = twin_at(&place, &sum, steps).map_err(not_sealed)?;
                        (place, sum, twin)
                    }
                }
            }
        };
        Ok(ReadyFile {
            place,
            sum,
            look,
            twin,
            draft: self,
        })
    }
}

/// Файл с тем же содержимым, который уже лежит на этом месте. Имя обещает то же самое, но файл под ним мог оказаться любым, поэтому его читают.
fn twin_at(place: &Path, sum: &str, steps: Option<&Steps>) -> io::Result<Option<FileLook>> {
    let look = FileLook::at(place.to_owned());
    if !look.is_there() {
        return Ok(None);
    }
    let own = sum_of(File::open(place)?, steps)?;
    Ok((own == sum && look.is_same()).then_some(look))
}

impl Drop for DraftFile {
    /// После переезда по прежнему имени уже пусто.
    fn drop(&mut self) {
        remove(&self.draft);
    }
}

/// Дописанный файл, который ждёт места.
struct ReadyFile {
    place: PathBuf,
    sum: String,
    /// Каким черновик дописали. Стал другим — кто-то пишет в него до сих пор, и сумма с именем уже врут.
    look: FileLook,
    /// Там уже лежит такой же.
    twin: Option<FileLook>,
    draft: DraftFile,
}

impl Draft for ReadyFile {
    fn place(&self) -> Option<&Path> {
        Some(&self.place)
    }

    fn publish(self: Box<Self>) -> Result<Placed, Refusal> {
        let Self {
            place,
            sum,
            look,
            twin,
            draft,
        } = *self;
        let spot = draft.book.spot(&place);
        let _entered = spot.enter();
        let not_placed = |error: io::Error| not_written(&place, &error);
        if !look.is_same() {
            let why = "черновик меняли после того, как он дописан";
            return Err(not_placed(io::Error::new(io::ErrorKind::InvalidData, why)));
        }
        let is_by_content = match &draft.goal {
            Goal::Over { place, agreed } => return replace(&draft.draft, place, agreed),
            Goal::At(goal) => matches!(goal, Place::ByContent { .. }),
        };
        let file = File::open(&draft.draft).map_err(not_placed)?;
        // Раньше переезда: упадёт программа между ними — пометка ни на что не укажет, и это безвредно.
        let made_for = &draft.made_for;
        let mark = draft.book.mark(made_for, (&draft.draft, &sum), &place)?;
        if let Err(error) = atomic_file::settle(&draft.draft, &place) {
            mark.erase();
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(not_placed(error));
            }
            // Читать лежащее здесь уже некогда: своё узнают по виду, каким его прочли раньше или поставили сами.
            let twin = twin.or_else(|| draft.book.known_at(&place).filter(|_| is_by_content));
            return if twin.is_some_and(|look| look.is_same()) {
                Ok(Placed::for_good())
            } else {
                Err(taken(&place))
            };
        }
        // Второе имя у файла, если оно осталось: без него вид у готового уже не изменится.
        remove(&draft.draft);
        // Вид — у того самого файла, который переехал, а не у того, что лежит там мгновением позже.
        let look = FileLook::of(place.clone(), &file);
        // С этого мига файл убирают, если дальше что-нибудь не выйдет, хотя бы и сама запись папки.
        let placed = if is_by_content {
            draft.book.remember(&place, look);
            Placed(Pending::Kept(mark))
        } else {
            Placed(Pending::Own { look, sum, mark })
        };
        sync_folder(draft.goal.folder()).map_err(not_placed)?;
        Ok(placed)
    }

    #[cfg(test)]
    fn content(&self) -> Option<Vec<u8>> {
        fs::read(&self.draft.draft).ok()
    }

    #[cfg(test)]
    fn made_for(&self) -> Option<&str> {
        Some(&self.draft.made_for)
    }
}

/// Черновик файла, который встанет поверх лежащего.
pub struct OverDraft(DraftFile);

impl OverDraft {
    /// Сюда и пишут. Файл уже есть и пуст.
    pub fn path(&self) -> &Path {
        self.0.path()
    }

    /// Дописано: [`DraftFile::seal`].
    pub fn seal(self) -> Result<Replacement, Refusal> {
        self.0.finish().map(Replacement)
    }
}

/// Дописанная замена. [`Draft`] ей нарочно не дан: в наборе файлов и рядом с правкой её бы пришлось возвращать назад, а нечем. Поэтому конец у неё свой —
/// [`Made::replacing`](super::craft::Made::replacing).
pub struct Replacement(ReadyFile);

#[cfg(test)]
impl Replacement {
    /// Куда она встанет и что внутри: проверка сверяет файлы двух работ.
    pub(super) fn seen(&self) -> (Option<PathBuf>, Option<Vec<u8>>) {
        (self.0.place().map(PathBuf::from), self.0.content())
    }
}

/// Ставит замену на место, когда разрешит `begin`. В обычный [`Draft`] она не превращается ни здесь, ни где-либо ещё: оттуда ей была бы дорога и в набор файлов.
pub(super) fn publish_over(
    file: Replacement,
    begin: impl FnOnce() -> Result<(), NotPublished>,
) -> Result<Placed, NotPublished> {
    begin()?;
    Box::new(file.0).publish().map_err(NotPublished::Refused)
}

/// Ставит черновик поверх файла, на замену которого согласились. Пометки о нём нет: убирать его некому, что бы ни случилось дальше.
///
/// Между взглядом и переездом остаются микросекунды, и чужую замену ровно в них не заметить: так живёт любой редактор, а система такого переезда — «только если там
/// прежний» — не умеет. Своя работа в этот промежуток не попадёт: место заперто.
fn replace(draft: &Path, place: &Path, agreed: &FileSeen) -> Result<Placed, Refusal> {
    if FileSeen::at(place).as_ref() != Some(agreed) {
        return Err(taken(place));
    }
    let folder = place.parent().unwrap_or(Path::new("."));
    let moved = fs::rename(draft, place).and_then(|()| sync_folder(folder));
    moved.map_err(|error| not_written(place, &error))?;
    Ok(Placed::for_good())
}

/// Файл, который ради того же уже поставили, а принять не приняли. Делать второй раз не надо, осталось принять. Не дошло до приёма и в этот раз — и он, и
/// пометка о нём остаются.
struct MadeBefore {
    look: FileLook,
    mark: Mark,
}

impl Draft for MadeBefore {
    fn place(&self) -> Option<&Path> {
        Some(self.look.path())
    }

    fn publish(self: Box<Self>) -> Result<Placed, Refusal> {
        // С тех пор, как его прочли, файл могли и заменить.
        if !self.look.is_same() {
            return Err(taken(self.look.path()));
        }
        Ok(Placed(Pending::Kept(self.mark)))
    }

    #[cfg(test)]
    fn content(&self) -> Option<Vec<u8>> {
        fs::read(self.look.path()).ok()
    }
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
pub fn not_written(place: &Path, error: &io::Error) -> Refusal {
    eprintln!("{} не записан: {error}", place.display());
    Refusal::new(RefusalCode::Failed)
        .because(reasons::RESULT_NOT_STORED)
        .with("why", error.kind().to_string())
}
