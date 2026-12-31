//! Единственный хозяин личных полок. Окно, служба и чужие программы просят его об одном и том же одной дорогой: окно оставляет просьбу
//! ([`ShelvesHome::ask_as_owner`]) и диска не ждёт, остальные приходят через [`ShelvesPort`](super::ShelvesPort).
//!
//! Любая правка идёт так: под замком файла или папки прочесть то, что лежит сейчас, принять чужие перемены, свериться с тем, что видел
//! просящий, и только тогда положить своё. Сначала диск, потом память: полка не показывает того, что не сохранилось. Поэтому двое не
//! теряют работы друг друга, а файл, которого программа не поняла, остаётся нетронутым.
mod carrying;
mod folders;
mod hands;
mod last_orders;
mod lists;
#[cfg(test)]
mod tests;

pub use hands::{Pace, ShelfHands};

use super::{
    order::{Also, Done, NotDone, Order, Ticket},
    places::ShelfPlaces,
    records::{Drawer, Layout},
};
use crate::{
    curve_shelf::SavedCurve,
    effect_library::{EffectFolder, Snapshot},
    effect_presets::EffectPresets,
    font_shelf::{FontFolder, ShelvedFont},
    template_shelf::{TemplateFolder, TemplateShelf},
    title_styles::TitleStyles,
};
use kernel::{Cause, Host, WeakHost};
use lettering::Fonts;
use protocol::{EventBody, ShelfItem, ShelfName};
use std::{
    collections::{BTreeMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher as _},
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
};

/// Копия стоит указателя.
#[derive(Clone)]
pub struct ShelvesHome(Arc<Shared>);

struct Shared {
    places: ShelfPlaces,
    /// Каталог шрифтов этой программы: шаблону он нужен, чтобы приложить свои.
    fonts: Fonts,
    /// Дела с диском каждая полка ведёт по одному, а соседних при этом не держит.
    drawers: BTreeMap<ShelfName, Mutex<Drawer>>,
    effects: Mutex<Option<EffectFolder>>,
    templates: Mutex<Option<TemplateFolder>>,
    font_folder: Mutex<FontFolder>,
    known: Mutex<Known>,
    /// Будит руки хозяина и того, кто ждёт конца дел.
    bell: Condvar,
    /// Рассказывают по одному: вторая новость не должна обогнать первую.
    telling: Mutex<()>,
    /// Кому рассказывать. Сессия появляется позже полок, с которыми её заводят.
    host: OnceLock<WeakHost>,
    /// Кого звать, когда полки стали другими или готов ответ окну.
    follower: OnceLock<Follower>,
}

type Follower = Box<dyn Fn(&ShelvesHome) + Send + Sync>;

/// Снимок всех полок. Копия стоит нескольких указателей.
#[derive(Debug, Clone, Default)]
pub struct Contents {
    pub presets: EffectPresets,
    pub curves: Arc<[SavedCurve]>,
    pub styles: TitleStyles,
    /// Папка эффектов вместе с таблицами цвета.
    pub(crate) effects: Arc<Snapshot>,
    pub(crate) templates: Arc<TemplateShelf>,
    pub fonts: Arc<[ShelvedFont]>,
}

/// Отпечаток вещи: по нему видно, что она стала другой.
type Print = u64;
type Index = BTreeMap<ShelfItem, Print>;

struct Known {
    contents: Contents,
    /// Растёт, когда снимок стал другим.
    turn: u64,
    /// Растёт с каждой переменой на любой из полок.
    version: u64,
    /// Что где лежит. Полки, которой здесь нет, ещё не читали.
    index: BTreeMap<ShelfName, Index>,
    /// Когда каждую вещь меняли в последний раз, в том числе убранные.
    changed_at: BTreeMap<(ShelfName, ShelfItem), u64>,
    troubles: BTreeMap<ShelfName, Trouble>,
    asked: VecDeque<(Ticket, Cause, Order)>,
    answers: VecDeque<(Ticket, Result<Done, NotDone>)>,
    last_ticket: u64,
    /// Сколько просьб исполняют прямо сейчас.
    at_work: usize,
    news: VecDeque<kernel::News>,
    /// Программа заканчивает: просьб от чужих больше не принимают.
    is_ending: bool,
    is_over: bool,
}

/// Беда с полкой и сказали ли о ней человеку.
struct Trouble {
    about: NotDone,
    is_told: bool,
}

/// Кому приписать перемены, замеченные на полке.
#[derive(Clone, Copy)]
enum Credit<'a> {
    /// Всё замеченное — одна причина: сторож смотрит сам от ядра, а файл списка читают, правят и пишут под одним замком.
    Whole(&'a Cause),
    /// Просьбе достаётся только то, что положила или убрала она сама. Прочее с этой и соседней полки заметили попутно: его
    /// сделал кто-то другой, и подписывает это ядро.
    Only(&'a Cause, ShelfName, &'a [ShelfItem]),
}

impl Credit<'_> {
    /// Перемены полки по причинам. Чужое идёт первым: так последняя версия — та, что досталась самой просьбе.
    fn split(self, shelf: ShelfName, changed: Vec<ShelfItem>) -> [(Cause, Vec<ShelfItem>); 2] {
        match self {
            Self::Whole(cause) => [(Cause::kernel(), Vec::new()), (cause.clone(), changed)],
            Self::Only(cause, own_shelf, own) => {
                let is_own = |item: &ShelfItem| shelf == own_shelf && own.contains(item);
                let (own, noticed): (Vec<_>, Vec<_>) = changed.into_iter().partition(is_own);
                [(Cause::kernel(), noticed), (cause.clone(), own)]
            }
        }
    }
}

/// Снимок одной версии.
#[derive(Debug, Clone)]
pub struct Seen {
    pub contents: Contents,
    pub version: u64,
    /// Номер снимка: такой же — смотреть незачем.
    pub turn: u64,
    /// Полки, чей файл сейчас не прочесть. В снимке у них прежнее.
    pub troubles: BTreeMap<ShelfName, NotDone>,
}

/// Больше вещей в одной новости не перечисляют: полку перечитывают целиком. Не настройка: предел бережёт очередь новостей, а
/// перемена такого размера — это набор, который бросили в папку.
const MOST_TOLD: usize = 100;

/// Длиннее имён, в буквах, не бывает. Не настройка: подпись плитки и строка меню кончаются намного раньше.
const LONGEST_NAME: usize = 180;

impl ShelvesHome {
    /// Полки в этих местах. С диска ещё ничего не прочитано.
    pub fn new(places: ShelfPlaces, fonts: Fonts) -> Self {
        let drawers = Layout::ALL.map(|layout| {
            let drawer = Drawer::new(layout, &places.lists);
            (layout.shelf(), Mutex::new(drawer))
        });
        let effects = places.effects.clone().map(EffectFolder::new);
        let templates = places.templates.clone();
        let templates = templates.map(|places| TemplateFolder::new(places, fonts.clone()));
        Self(Arc::new(Shared {
            fonts,
            drawers: drawers.into_iter().collect(),
            effects: Mutex::new(effects),
            templates: Mutex::new(templates),
            font_folder: Mutex::default(),
            places,
            known: Mutex::new(Known {
                contents: Contents::default(),
                turn: 1,
                version: 1,
                index: BTreeMap::new(),
                changed_at: BTreeMap::new(),
                troubles: BTreeMap::new(),
                asked: VecDeque::new(),
                answers: VecDeque::new(),
                last_ticket: 0,
                at_work: 0,
                news: VecDeque::new(),
                is_ending: false,
                is_over: false,
            }),
            bell: Condvar::new(),
            telling: Mutex::default(),
            host: OnceLock::new(),
            follower: OnceLock::new(),
        }))
    }

    /// Полки без единого файла: проверка не должна трогать полок человека.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::new(ShelfPlaces::in_memory(), Fonts::shared().clone())
    }

    /// Все полки внутри папки проверки: `config` — списки, `data` — остальное.
    #[cfg(test)]
    pub fn in_folder(folder: &Path) -> Self {
        Self::new(ShelfPlaces::inside(folder), Fonts::shared().clone())
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        lock(&self.0.known)
    }

    /// Сессия родилась: с этого мига о переменах рассказывают её клиентам.
    pub fn serve(&self, host: &Host) {
        // Второй сессии у полок не бывает.
        let _ = self.0.host.set(host.weak());
    }

    pub(super) fn host(&self) -> Option<Host> {
        self.0.host.get().and_then(WeakHost::upgrade)
    }

    /// `follower` зовут из чужого потока, когда полки стали другими, готов ответ окну или вышла беда. Держать у себя хозяина полок он
    /// не должен: тот держит его самого.
    pub fn followed_by(&self, follower: impl Fn(&Self) + Send + Sync + 'static) {
        let _ = self.0.follower.set(Box::new(follower));
    }

    pub fn seen(&self) -> Seen {
        let known = self.known();
        let troubles = known.troubles.iter();
        Seen {
            contents: known.contents.clone(),
            version: known.version,
            turn: known.turn,
            troubles: troubles
                .map(|(shelf, trouble)| (*shelf, trouble.about.clone()))
                .collect(),
        }
    }

    /// Папка своих эффектов и таблиц. На диске её может ещё не быть.
    pub fn effects_folder(&self) -> Option<&Path> {
        self.0.places.effects.as_deref()
    }

    pub fn templates_folder(&self) -> Option<&Path> {
        let places = self.0.places.templates.as_ref();
        places.map(|places| places.templates.as_path())
    }

    pub fn fonts_folder(&self) -> Option<&Path> {
        self.0.places.fonts.folder()
    }

    /// Просьба окна. Исполнят её руки хозяина, а ответ с этим номером отдаст [`take_answer`](Self::take_answer).
    /// `cause` — подпись окна: о перемене на полке клиенты услышат с ней, как о просьбе чужой программы.
    pub fn ask_as_owner(&self, cause: Cause, order: impl Into<Order>) -> Ticket {
        let mut known = self.known();
        known.last_ticket += 1;
        let ticket = Ticket(known.last_ticket);
        known.asked.push_back((ticket, cause, order.into()));
        self.0.bell.notify_all();
        ticket
    }

    pub fn take_answer(&self) -> Option<(Ticket, Result<Done, NotDone>)> {
        self.known().answers.pop_front()
    }

    /// Беды с полками, о которых человек ещё не слышал.
    pub fn take_complaints(&self) -> Vec<NotDone> {
        let mut known = self.known();
        let troubles = known.troubles.values_mut();
        let new = troubles.filter(|trouble| !trouble.is_told);
        new.map(|trouble| {
            trouble.is_told = true;
            trouble.about.clone()
        })
        .collect()
    }

    /// Просьба чужой программы. Права на неё проверило ядро. Ответ готов, когда всё уже на диске.
    pub(super) fn carry_out_for_client(&self, order: Order, cause: Cause) -> Result<Done, NotDone> {
        let _work = {
            let mut known = self.known();
            if known.is_ending {
                return Err(NotDone::Ending);
            }
            known.at_work += 1;
            AtWork(self)
        };
        let done = self.carry_out(order, cause)?;
        // Окну такой шрифт годится до закрытия, и о потере оно предупредит. Чужой программе «готово» значит «на диске».
        match self.unkept(&done) {
            Some(why) => Err(why),
            None => Ok(done),
        }
    }

    /// Почему сделанное доживёт только до закрытия программы. `None` — оно на диске.
    fn unkept(&self, done: &Done) -> Option<NotDone> {
        let Also::Font { unsaved, .. } = &done.also else {
            return None;
        };
        let folder = self.fonts_folder().unwrap_or(Path::new(""));
        unsaved.as_ref().map(|why| not_written(folder, why))
    }

    /// Исполняет всё, что оставило окно. `false` — было нечего.
    pub fn do_asked(&self) -> bool {
        let mut has_worked = false;
        loop {
            let (ticket, cause, order, _work) = {
                let mut known = self.known();
                let Some((ticket, cause, order)) = known.asked.pop_front() else {
                    return has_worked;
                };
                known.at_work += 1;
                (ticket, cause, order, AtWork(self))
            };
            // Сорвалась одна просьба — остальные ждать из-за неё вечно не должны, а просивший обязан об этом узнать.
            let done = survived(|| self.carry_out(order, cause));
            let done = done.unwrap_or(Err(NotDone::Broken));
            self.known().answers.push_back((ticket, done));
            self.call();
            has_worked = true;
        }
    }

    /// Не успела ли эта вещь смениться после версии `expected`.
    fn check_version(
        &self,
        shelf: ShelfName,
        items: &[ShelfItem],
        expected: Option<u64>,
    ) -> Result<(), NotDone> {
        let Some(expected) = expected else {
            return Ok(());
        };
        let known = self.known();
        // Версии, которой ещё не было, верить нельзя: её запомнили в прошлый запуск, а счёт с тех пор начат заново.
        let expected = if expected > known.version {
            0
        } else {
            expected
        };
        let changed_at = |item: &ShelfItem| {
            let at = known.changed_at.get(&(shelf, item.clone()));
            let is_there = known
                .index
                .get(&shelf)
                .is_some_and(|own| own.contains_key(item));
            at.copied().unwrap_or(u64::from(is_there))
        };
        match items.iter().find(|item| changed_at(item) > expected) {
            None => Ok(()),
            Some(item) => Err(NotDone::MovedOn {
                version: known.version,
                item: item.clone(),
            }),
        }
    }

    /// Ставит на место новое содержимое полки и записывает всё, что из этого следует. Первое знакомство с полкой — не перемена.
    fn accept(
        &self,
        shelf: ShelfName,
        index: Index,
        credit: Credit<'_>,
        show: impl FnOnce(&mut Contents),
    ) -> u64 {
        let mut known = self.known();
        let is_first = !known.index.contains_key(&shelf);
        let changed: Vec<ShelfItem> = {
            let before = known.index.get(&shelf);
            let before = |item: &ShelfItem| before.and_then(|index| index.get(item));
            let gone = known.index.get(&shelf).into_iter().flat_map(BTreeMap::keys);
            let gone = gone.filter(|item| !index.contains_key(item));
            let other = index.iter();
            let other = other.filter(|(item, print)| before(item) != Some(print));
            let mut all: Vec<_> = other.map(|(item, _)| item).chain(gone).cloned().collect();
            all.sort_unstable();
            all
        };
        known.index.insert(shelf, index);
        known.troubles.remove(&shelf);
        show(&mut known.contents);
        known.turn += 1;
        let told = if is_first { Vec::new() } else { changed };
        for (cause, changed) in credit.split(shelf, told) {
            if changed.is_empty() {
                continue;
            }
            known.version += 1;
            let version = known.version;
            let stamps = changed.iter().map(|item| ((shelf, item.clone()), version));
            known.changed_at.extend(stamps);
            let body = EventBody::ShelfChanged {
                version,
                shelf,
                items: (changed.len() <= MOST_TOLD).then_some(changed),
            };
            known.news.push_back(kernel::News::new(cause, body));
        }
        let version = known.version;
        drop(known);
        self.tell();
        self.call();
        version
    }

    /// Полку сейчас не прочесть. В снимке остаётся прежнее: пропажа выглядела бы как стёртая работа.
    fn complain(&self, shelf: ShelfName, about: NotDone) {
        let mut known = self.known();
        // Чего не прочли с первого раза, то и потом будет переменой, о которой надо рассказать.
        known.index.entry(shelf).or_default();
        let is_known = known
            .troubles
            .get(&shelf)
            .is_some_and(|known| known.about == about);
        if is_known {
            return;
        }
        // О том, что личной папки нет, говорят тому, кто попросил на неё положить: при каждом запуске это никому не нужно.
        let is_told = about == NotDone::Nowhere;
        known.troubles.insert(shelf, Trouble { about, is_told });
        known.turn += 1;
        drop(known);
        self.call();
    }

    fn call(&self) {
        if let Some(follower) = self.0.follower.get() {
            follower(self);
        }
    }

    /// Рассказывает клиентам накопленное, по порядку.
    fn tell(&self) {
        let _turn = lock(&self.0.telling);
        loop {
            // Ядро зовут не под своим замком.
            let Some(news) = self.known().news.pop_front() else {
                return;
            };
            if let Some(host) = self.host() {
                host.publish(news);
            }
        }
    }
}

/// Пока он есть, хозяин занят, и программа, которая заканчивает, его ждёт.
struct AtWork<'a>(&'a ShelvesHome);

impl Drop for AtWork<'_> {
    fn drop(&mut self) {
        self.0.known().at_work -= 1;
        self.0.0.bell.notify_all();
    }
}

/// Упавший поток оставил после себя целое: под этими замками переставляют готовое, а диск правят заменой файла.
fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Делает `work`. `None` — оно сорвалось: о причине уже сказал сам обработчик паники, а поток живёт дальше.
fn survived<Out>(work: impl FnOnce() -> Out) -> Option<Out> {
    // Под замками хозяина переставляют готовое, а диск правят заменой файла, поэтому сорванное дело оставляет после себя целое.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).ok()
}

fn print_of(content: impl Hash) -> Print {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Имя, под которым вещь ляжет на полку: без пробелов по краям.
fn clean(name: &str) -> Result<String, NotDone> {
    let name = name.trim();
    let is_long = name.chars().count() > LONGEST_NAME;
    let is_good = !name.is_empty() && !is_long && !name.contains(char::is_control);
    is_good.then(|| name.to_owned()).ok_or(NotDone::BadName)
}

fn not_written(path: &Path, error: &impl ToString) -> NotDone {
    NotDone::NotWritten {
        path: path.to_owned(),
        why: error.to_string(),
    }
}
