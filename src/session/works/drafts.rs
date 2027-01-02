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
    own_draft::OwnDraft,
    tools::FileLook,
    underway::{Steps, left},
};
use document::{atomic_file, file_look::take_after, file_stamp::FileStamp};
use kernel::{NotPublished, reasons};
use protocol::{Refusal, RefusalCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs::{self, File, Metadata},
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

    pub(super) fn publish(self, last_word: &LastWord<'_>) -> Result<Placed, NotPublished> {
        self.0.publish(last_word)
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

/// Последний вопрос ядру: ждут ли готовое до сих пор. Задают его вплотную к переезду, когда у диска спросили уже всё: пока тот думал, просьбу могли снять, а право отозвать. Сам он диска не касается.
pub(super) type LastWord<'a> = dyn Fn() -> Result<(), NotPublished> + Sync + 'a;

/// То же изнутри.
pub(super) trait Draft: Send {
    /// [`Ready::place`].
    fn place(&self) -> Option<&Path> {
        None
    }

    /// Даёт готовому его имя. Зовут один раз, вне замка и только с разрешения ядра. Обратно этого уже не взять, поэтому здесь один переезд, а всё
    /// долгое — раньше. Прямо перед ним — `last_word`.
    fn publish(self: Box<Self>, last_word: &LastWord<'_>) -> Result<Placed, NotPublished>;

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

    /// Что после этого надо сделать. `None` — ничего.
    fn chore(&mut self, verdict: Verdict) -> Option<Chore> {
        let pending = std::mem::replace(&mut self.0, Pending::Nothing);
        let (lies, mark) = match (pending, verdict) {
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
        Some(Chore { lies, mark })
    }
}

/// Дело с одним файлом, который дождался решения.
struct Chore {
    /// Файл, которого не приняли: убрать. Стал с тех пор другим — уже не наш.
    lies: Option<FileLook>,
    mark: Mark,
}

impl Chore {
    fn remove_file(&self) {
        let Some(look) = &self.lies else { return };
        let spot = self.mark.book().spot(look.path());
        let _entered = spot.enter();
        if look.is_there() && look.is_same() {
            remove(look.path());
        }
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
    tidy(placed.iter_mut().filter_map(|own| own.chore(verdict)));
}

fn tidy(chores: impl IntoIterator<Item = Chore>) {
    let mut by_disk: HashMap<Disk, Vec<Chore>> = HashMap::new();
    for chore in chores {
        let disk = chore.lies.as_ref().map_or(Disk::OfTheBook, FileLook::disk);
        by_disk.entry(disk).or_default().push(chore);
    }
    for (disk, chores) in by_disk {
        let Some(book) = chores.first().map(|chore| chore.mark.book()) else {
            continue;
        };
        let erase = |chores: Vec<Chore>| chores.into_iter().for_each(|chore| chore.mark.erase());
        if disk == Disk::OfTheBook {
            book.aside(disk, move || erase(chores));
            continue;
        }
        let own = book.clone();
        book.aside(disk, move || {
            chores.iter().for_each(Chore::remove_file);
            // Пометки лежат на диске самой книги, и зависнуть он может отдельно от этого: пусть держит только своих.
            own.aside(Disk::OfTheBook, move || erase(chores));
        });
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        tidy(self.chore(Verdict::Refused));
    }
}

/// Ставит готовое на место, когда разрешит `begin`. Не разрешили — черновики исчезают вместе с `drafts`. Не встал один или велели остановиться — убирают и те, что
/// встали раньше: половины не бывает. На каждый следующий спрашивают разрешения у `next`: и «Стоп» между ними слышат, и зависшим считают один файл, а не все вместе. `last_word` — вопрос перед самим
/// переездом каждого.
pub(super) fn publish(
    drafts: Vec<Ready>,
    begin: impl FnOnce() -> Result<(), NotPublished>,
    next: impl Fn() -> Result<(), NotPublished>,
    last_word: &LastWord<'_>,
) -> Result<Vec<Placed>, NotPublished> {
    begin()?;
    let mut placed = Vec::new();
    for draft in drafts {
        // Первый разрешили только что.
        let may_go = if placed.is_empty() { Ok(()) } else { next() };
        match may_go.and_then(|()| draft.publish(last_word)) {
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
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "первой понадобится службе, которая готовит впрок")
    )]
    ByContent {
        folder: PathBuf,
        extension: String,
        part: u32,
    },
}

/// Вид файла в тот миг, когда человек или программа согласились его заменить. Строка непрозрачная: приходит в отказе [`reasons::PLACE_TAKEN`], поле `lies`, и
/// возвращается во входе следующей просьбы. Согласие — на этот самый файл и на этом самом месте: сменят его, пока работа ждёт или идёт, — нужно новое.
///
/// Службе он ни к чему: её вход его только принимает, а дальше его находит сам образец ([`Underway::draft_over`](super::underway::Underway::draft_over)).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileSeen(String);

impl FileSeen {
    /// Человек сам выбрал это место в системном окне и согласился заменить то, что там лежит. Зовёт это только окно, сразу после его ответа и в том же потоке, который
    /// ответа ждал: идти надо на диск. `None` — заменять нечего: тогда просят [`Place::Exactly`], и появится там что-нибудь — откажут.
    ///
    /// Службе это запрещено, и за этим следит проверка архитектуры: согласие, которое она выдала бы себе сама, — не согласие.
    pub fn agreed_by_person(place: &Path) -> Option<Self> {
        Self::at(place)
    }

    /// Каким он лежит сейчас.
    pub(super) fn at(place: &Path) -> Option<Self> {
        let stamp = FileStamp::at(place)?;
        // Просят и соглашаются разные программы, и пути у них бывают разные, а место одно.
        let real = fs::canonicalize(place).ok()?;
        // Приметы называют устройство и номер файла, а чужой программе это ни к чему.
        let sum = Sha256::digest(format!("{}/{real:?}", stamp.written_out()));
        Some(Self(sum.iter().map(|byte| format!("{byte:02x}")).collect()))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Место занято. Что там лежит, сказано видом: согласятся заменить — вернут его.
pub(super) fn taken(place: &Path) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Conflict).because(reasons::PLACE_TAKEN);
    refusal.with("lies", FileSeen::at(place).map(|seen| seen.0))
}

impl Place {
    fn folder(&self) -> &Path {
        match self {
            Self::ByContent { folder, .. } => folder,
            Self::Exactly(place) => folder_of(place),
        }
    }

    fn extension(&self) -> Option<OsString> {
        match self {
            Self::ByContent { extension, .. } => Some(extension.into()),
            Self::Exactly(place) => place.extension().map(ToOwned::to_owned),
        }
    }
}

fn folder_of(place: &Path) -> &Path {
    place.parent().unwrap_or(Path::new("."))
}

/// Черновик, куда бы он потом ни встал. Лежит в папке будущего места: переезд между дисками был бы уже копированием. Бросили — его нет.
struct Written {
    file: OwnDraft,
    /// Пометка уходит после самого черновика.
    _noted: Noted,
    book: DraftBook,
    /// Кому рассказывать, пока считают сумму: у гигабайтов это не мгновение.
    steps: Option<Steps>,
}

impl Written {
    fn begin(
        book: &DraftBook,
        (folder, extension): (&Path, Option<OsString>),
        steps: Option<Steps>,
    ) -> Result<Self, Refusal> {
        let (file, noted) = book.begin(folder, extension)?;
        Ok(Self {
            file,
            _noted: noted,
            book: book.clone(),
            steps,
        })
    }

    /// Дописан: данные дошли до диска, и больше он не меняется. `former` — чьи права он возьмёт.
    fn finish(&mut self, former: Option<&Metadata>) -> io::Result<File> {
        let file = self.file.open()?;
        if let Some(former) = former {
            take_after(&file, former);
        }
        file.sync_all()?;
        // Вид снимают до суммы: допиши кто-нибудь файл, пока её считают, она была бы уже не о нём.
        let look = FileLook::of(self.file.path().to_owned(), &file);
        self.file.written(look);
        Ok(file)
    }

    fn not_finished(&self, error: &io::Error) -> Refusal {
        match error.kind() {
            io::ErrorKind::Interrupted => left(),
            _ => not_written(self.file.path(), error),
        }
    }

    /// Готов ли он встать. Кто-то пишет в него до сих пор — и сумма, и имя уже врут, а подменили его — ставить нечего.
    fn is_ready_for(&self, place: &Path) -> Result<(), Refusal> {
        if self.file.is_as_written() {
            return Ok(());
        }
        let why = "черновик меняли после того, как он дописан";
        let error = io::Error::new(io::ErrorKind::InvalidData, why);
        Err(not_written(place, &error))
    }
}

/// Файл, который ещё пишут.
pub struct DraftFile {
    written: Written,
    goal: Place,
    made_for: String,
}

impl DraftBook {
    /// Заводит пустой черновик рядом с местом. `made_for` — из чего и как делают файл ([`recipe`](super::recipe)): по этим словам его узнает повтор того же заказа.
    pub(super) fn draft(
        &self,
        place: Place,
        made_for: &str,
        steps: Option<Steps>,
    ) -> Result<DraftFile, Refusal> {
        Ok(DraftFile {
            written: Written::begin(self, (place.folder(), place.extension()), steps)?,
            goal: place,
            made_for: made_for.to_owned(),
        })
    }

    /// То же, но дописанное встанет поверх лежащего.
    pub(super) fn draft_over(
        &self,
        place: PathBuf,
        agreed: FileSeen,
        steps: Option<Steps>,
    ) -> Result<OverDraft, Refusal> {
        let extension = place.extension().map(ToOwned::to_owned);
        Ok(OverDraft {
            written: Written::begin(self, (folder_of(&place), extension), steps)?,
            place,
            agreed,
        })
    }

    /// Файл, который ради того же уже поставили, но не приняли: программа упала, или правку отвергли. Читает его целиком и на каждом куске спрашивает `steps`.
    pub(super) fn made_before(&self, made_for: &str, steps: Option<&Steps>) -> Option<Ready> {
        let (look, mark) = self.left_for(made_for, steps)?;
        Some(Ready::of(MadeBefore { look, mark }))
    }
}

impl DraftFile {
    /// Сюда и пишут. Файл уже есть и пуст. Писать надо в него самого: другой файл, переехавший на это имя, — уже не этот черновик, и на место он не встанет.
    pub fn path(&self) -> &Path {
        self.written.file.path()
    }

    /// Дописано. Имя обещает, что внутри всё на месте, поэтому сначала данные доходят до диска. Дальше файл не меняют. Здесь же всё долгое: считают сумму, а под
    /// именем по содержимому смотрят, что там уже лежит.
    pub fn seal(self) -> Result<Ready, Refusal> {
        self.finish().map(Ready::of)
    }

    fn finish(mut self) -> Result<ReadyFile, Refusal> {
        let found = self.written.finish(None).and_then(|file| {
            let steps = self.written.steps.as_ref();
            let sum = sum_of(file, steps)?;
            Ok(match &self.goal {
                Place::Exactly(place) => (place.clone(), sum, None),
                Place::ByContent {
                    folder, extension, ..
                } => {
                    let place = folder.join(format!("{sum}.{extension}"));
                    let twin = twin_at(&place, &sum, steps)?;
                    (place, sum, twin)
                }
            })
        });
        let (place, sum, twin) = found.map_err(|error| self.written.not_finished(&error))?;
        Ok(ReadyFile {
            place,
            sum,
            twin,
            draft: self,
        })
    }
}

/// Файл с тем же содержимым, который уже лежит на этом месте. Имя обещает то же самое, но файл под ним мог оказаться любым, поэтому его читают.
fn twin_at(place: &Path, sum: &str, steps: Option<&Steps>) -> io::Result<Option<FileLook>> {
    let look = FileLook::at(place.to_owned());
    if !look.is_own_file() {
        return Ok(None);
    }
    let own = sum_of(File::open(place)?, steps)?;
    Ok((own == sum && look.is_same()).then_some(look))
}

/// Дописанный файл, который ждёт места.
struct ReadyFile {
    place: PathBuf,
    sum: String,
    /// Там уже лежит такой же.
    twin: Option<FileLook>,
    draft: DraftFile,
}

impl Draft for ReadyFile {
    fn place(&self) -> Option<&Path> {
        Some(&self.place)
    }

    fn publish(self: Box<Self>, last_word: &LastWord<'_>) -> Result<Placed, NotPublished> {
        let refused = NotPublished::Refused;
        let Self {
            place,
            sum,
            twin,
            draft,
        } = *self;
        let DraftFile {
            mut written,
            goal,
            made_for,
        } = draft;
        let spot = written.book.spot(&place);
        let _entered = spot.enter();
        let not_placed = |error: io::Error| not_written(&place, &error);
        written.is_ready_for(&place).map_err(refused)?;
        // Раньше переезда: упадёт программа между ними — пометка ни на что не укажет, и это безвредно.
        let marked = (written.file.path(), sum.as_str());
        let mark = written.book.mark(&made_for, marked, &place);
        let mark = mark.map_err(refused)?;
        // Диск самой книги мог и задуматься, а черновик тем временем — уйти вперёд.
        let held = written.is_ready_for(&place);
        let held = held.and_then(|()| written.file.open().map_err(not_placed));
        match held {
            Ok(file) => written.file.hold(file),
            Err(refusal) => {
                mark.erase();
                return Err(refused(refusal));
            }
        }
        // У диска спросили всё, и дальше сам переезд.
        if let Err(stopped) = last_word() {
            mark.erase();
            return Err(stopped);
        }
        let is_by_content = matches!(goal, Place::ByContent { .. });
        if let Err(error) = atomic_file::settle(written.file.path(), &place) {
            mark.erase();
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(refused(not_placed(error)));
            }
            // Читать лежащее здесь уже некогда: своё узнают по виду, каким его прочли раньше или поставили сами.
            let twin = twin.or_else(|| written.book.known_at(&place).filter(|_| is_by_content));
            return if twin.is_some_and(|look| look.is_own_file() && look.is_same()) {
                Ok(Placed::for_good())
            } else {
                Err(refused(taken(&place)))
            };
        }
        // Второе имя у файла, если оно осталось: без него вид у готового уже не изменится.
        written.file.remove();
        let look = written.file.look_at(place.clone());
        // С этого мига файл убирают, если дальше что-нибудь не выйдет, хотя бы и сама запись папки.
        let placed = if is_by_content {
            written.book.remember(&place, look);
            Placed(Pending::Kept(mark))
        } else {
            Placed(Pending::Own { look, sum, mark })
        };
        let confirmed = sync_folder(goal.folder());
        confirmed.map_err(|error| refused(not_placed(error)))?;
        Ok(placed)
    }

    #[cfg(test)]
    fn content(&self) -> Option<Vec<u8>> {
        fs::read(self.draft.path()).ok()
    }

    #[cfg(test)]
    fn made_for(&self) -> Option<&str> {
        Some(&self.draft.made_for)
    }
}

/// Черновик файла, который встанет поверх лежащего.
pub struct OverDraft {
    written: Written,
    place: PathBuf,
    /// Файл, на замену которого согласились.
    agreed: FileSeen,
}

impl OverDraft {
    /// Сюда и пишут: [`DraftFile::path`].
    pub fn path(&self) -> &Path {
        self.written.file.path()
    }

    /// Дописано: [`DraftFile::seal`]. Права у файла остаются, какие были: заменить просили содержимое.
    pub fn seal(mut self) -> Result<Replacement, Refusal> {
        let former = fs::metadata(&self.place).ok();
        let finished = self.written.finish(former.as_ref());
        finished.map_err(|error| self.written.not_finished(&error))?;
        Ok(Replacement(self))
    }
}

/// Дописанная замена. [`Draft`] ей нарочно не дан: в наборе файлов и рядом с правкой её бы пришлось возвращать назад, а нечем. Поэтому конец у неё свой —
/// [`Made::replacing`](super::craft::Made::replacing).
pub struct Replacement(OverDraft);

#[cfg(test)]
impl Replacement {
    /// Куда она встанет и что внутри: проверка сверяет файлы двух работ.
    pub(super) fn seen(&self) -> (Option<PathBuf>, Option<Vec<u8>>) {
        let content = fs::read(self.0.path()).ok();
        (Some(self.0.place.clone()), content)
    }
}

/// Замена состоялась. Прежнего файла больше нет, и отказывать не в чем, что бы ни случилось дальше.
#[derive(Debug)]
#[must_use = "о неподтверждённом рассказывают заказчику"]
pub(super) struct Replaced {
    /// Почему диск не подтвердил, что новое имя переживёт обрыв питания.
    unconfirmed: Option<io::ErrorKind>,
}

impl Replaced {
    /// Что добавить к рассказу о готовом. `None` — добавить нечего.
    pub fn warning(&self) -> Option<Value> {
        let why = self.unconfirmed?.to_string();
        Some(json!({ "reason": reasons::REPLACEMENT_UNCONFIRMED, "why": why }))
    }
}

/// Ставит замену на место, когда разрешит `begin` и ещё раз, уже после диска, `last_word`. В обычный [`Draft`] она не превращается ни здесь, ни где-либо ещё: оттуда ей была бы дорога и в набор файлов.
///
/// Пометки о ней нет: убирать её некому, что бы ни случилось дальше. Между взглядом и переездом остаются микросекунды, и чужую замену ровно в них не заметить: так живёт
/// любой редактор, а система такого переезда — «только если там прежний» — не умеет. Своя работа в этот промежуток не попадёт: место заперто.
pub(super) fn publish_over(
    file: Replacement,
    begin: impl FnOnce() -> Result<(), NotPublished>,
    last_word: &LastWord<'_>,
) -> Result<Replaced, NotPublished> {
    begin()?;
    let OverDraft {
        written,
        place,
        agreed,
    } = file.0;
    let spot = written.book.spot(&place);
    let _entered = spot.enter();
    let refused = NotPublished::Refused;
    written.is_ready_for(&place).map_err(refused)?;
    if FileSeen::at(&place).as_ref() != Some(&agreed) {
        return Err(refused(taken(&place)));
    }
    last_word()?;
    fs::rename(written.file.path(), &place)
        .map_err(|error| refused(not_written(&place, &error)))?;
    let confirmed = sync_folder(folder_of(&place)).inspect_err(|error| {
        eprintln!(
            "{} заменён, но диск этого не подтвердил: {error}",
            place.display()
        );
    });
    Ok(Replaced {
        unconfirmed: confirmed.err().map(|error| error.kind()),
    })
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

    /// Переезда нет, и спрашивать перед ним нечего.
    fn publish(self: Box<Self>, _: &LastWord<'_>) -> Result<Placed, NotPublished> {
        // С тех пор, как его прочли, файл могли и заменить.
        if !self.look.is_same() {
            return Err(NotPublished::Refused(taken(self.look.path())));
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
