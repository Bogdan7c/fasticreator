//! Что было верно, когда о предмете попросили впервые.
//!
//! Ищут его минуты, а монтаж за это время меняется, и просьбу повторяют: окно — само, чужая программа — если захочет. Повтор составляют уже по нынешнему монтажу, а спрос с него
//! прежний: рамку обводили в том ролике, а не в любом, что встанет на его место, и ради целого клипа, а не половины. Поэтому повтор называет ключ прежней просьбы, и служба сверяет
//! его с нею. Повторяют и повтор: спрос у всей цепочки один, сколько бы в ней ни было просьб и начались ли по ним работы.
use super::{
    footage::{Film, file_changed, print_of},
    uncut::Uncut,
};
use crate::model::{
    keyframe::StyleParameter,
    project::{Clip, Follower, Project},
};
use crate::session::works::craft::{Asking, PriorEdit, Replaced};
use document::file_stamp::ContentMark;
use kernel::{Asked, reasons};
use protocol::{ClientId, OperationId, Refusal, RefusalCode};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// К какой правке вправе дописаться следующая работа цепочки.
#[derive(Clone, Copy, Debug, Default)]
enum Joins {
    /// К той, которую назовут.
    #[default]
    Named,
    /// Прежняя ничего не изменила, и версия в её итоге — от чужой правки: дописаться можно только к той, к которой просили её саму. `None` — ни к какой.
    Only(Option<PriorEdit>),
}

/// Место клипа на кадре: всё, что меняют, когда ставят его возле цели.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stood([f32; 5]);

impl Stood {
    /// Отпечаток места: оно — вход того, кто клип ставит.
    pub fn print(self) -> u64 {
        print_of(&self.0.map(f32::to_bits))
    }

    pub fn of(clip: &Clip) -> Self {
        let knobs = [
            StyleParameter::PositionX,
            StyleParameter::PositionY,
            StyleParameter::Rotation,
            StyleParameter::Scale,
            StyleParameter::ScaleY,
        ];
        Self(knobs.map(|knob| knob.read(clip.style())))
    }
}

/// За чем кто-то ехал, когда о нём попросили: найденный путь заменит эту привязку своей.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tied {
    who: Follower,
    print: u64,
}

impl Tied {
    /// `None` — того, кого ведут, здесь нет.
    pub fn of(document: &Project, who: Follower) -> Option<Self> {
        let mut clips = document.clips_everywhere();
        let clip = clips.find(|clip| clip.id() == who.clip())?;
        let told = match who {
            Follower::Clip(_) => format!("{:?}", clip.follow()),
            Follower::Mask { mask, .. } => format!("{:?}", clip.mask(mask)?.follow()),
            Follower::LineEnd { end, .. } => format!("{:?}", clip.shape()?.tie(end)),
            Follower::Frame(_) => format!("{:?}", clip.steadiness().map(|own| own.mode())),
        };
        let print = print_of(&told);
        Some(Self { who, print })
    }

    /// То же, что было бы заменено теперь. Ведомого убрали — и затирать нечего.
    pub fn now_in(self, document: &Project) -> Self {
        Self::of(document, self.who).unwrap_or(self)
    }

    /// Имя одно у всех, кто ведёт: его называют отказ и окно.
    pub fn replaced(self) -> Replaced {
        Replaced::of("follow", &self.print)
    }
}

/// Первая просьба цепочки.
pub(super) struct First {
    /// Каким был клип, ради которого просили. `None` — просили не ради него.
    uncut: Option<Uncut>,
    /// Где лежал ролик, в котором обводили.
    file: PathBuf,
    /// Каким его увидели, когда впервые открыли.
    seen: Mutex<Option<ContentMark>>,
    /// Где стоял клип, которому ищут место. `None` — места ему не ищут.
    stood: Option<Stood>,
    /// За чем ехал тот, кого поведут. Работ в цепочке бывает две, а отсчёт один, этот: привязанное рукой между ними сделано позже просьбы. `None` — вести некого или его ещё не завели.
    tied: Mutex<Option<Tied>>,
    joins: Mutex<Joins>,
}

impl First {
    /// Обводили и показывали в этом ролике: знает его документ в лицо — другой с него не сойдёт и при первом же взгляде.
    pub fn about(film: &Film, uncut: Option<Uncut>) -> Self {
        Self {
            uncut,
            file: film.file.clone(),
            seen: Mutex::new(film.content),
            stood: None,
            tied: Mutex::default(),
            joins: Mutex::default(),
        }
    }

    /// Поведут того, кто сейчас едет вот так.
    pub fn leading(self, tied: Option<Tied>) -> Self {
        let tied = Mutex::new(tied);
        Self { tied, ..self }
    }

    /// Тот, кого поведут, появился только теперь: его завела сама эта просьба.
    pub fn leads(&self, tied: Option<Tied>) {
        *self.tied() = tied;
    }

    /// За чем он ехал, когда просили впервые. Тогда речь шла не о нём — отсчёт отсюда, от этого документа. `None` — и здесь его нет.
    pub fn tied_or_now(&self, document: &Project, who: Follower) -> Option<Tied> {
        let first = self.tied().filter(|own| own.who == who);
        first.or_else(|| Tied::of(document, who))
    }

    fn tied(&self) -> MutexGuard<'_, Option<Tied>> {
        // Под замком одно значение: паника соседа его не портит.
        self.tied.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Просят поставить клип, который сейчас стоит здесь.
    pub fn standing(self, stood: Option<Stood>) -> Self {
        Self { stood, ..self }
    }

    /// Не переставили ли клип с тех пор. Место, выбранное рукой после броска, важнее найденного.
    pub fn is_moved(&self, clip: &Clip) -> bool {
        self.stood.is_some_and(|stood| stood != Stood::of(clip))
    }

    pub const fn uncut(&self) -> Option<Uncut> {
        self.uncut
    }

    /// Не разрезали ли с тех пор клип: искать ради одной его половины не просили.
    pub fn check_uncut(&self, document: &Project) -> Result<(), Refusal> {
        if self.uncut.is_some_and(|own| own.is_cut(document)) {
            let refusal = Refusal::new(RefusalCode::Conflict);
            return Err(refusal.because(reasons::TRACKING_CLIP_CUT));
        }
        Ok(())
    }

    /// На кадр посмотрели сами, и предмет нашли на нём: искать его дальше — в том же ролике, куда бы тот ни переехал и что бы ни думал о нём документ. Ходит на диск.
    pub fn found_in(&self, film: &Film) {
        // Ролик в лицо не узнать — прежнего знания это не отменяет.
        if let Ok(now) = film.content_now() {
            *self.seen() = Some(now);
        }
    }

    /// Работа ложится в документ. `completes` — правка, к которой просили дописать её саму.
    pub fn lays(&self, is_changed: bool, completes: Option<PriorEdit>) {
        *self.joins() = match is_changed {
            true => Joins::Named,
            false => Joins::Only(completes),
        };
    }

    /// Дописать ли найденное к этой правке: отменятся они вместе.
    pub fn may_join(&self, edit: PriorEdit) -> bool {
        match *self.joins() {
            Joins::Named => true,
            Joins::Only(own) => own == Some(edit),
        }
    }

    fn joins(&self) -> MutexGuard<'_, Joins> {
        // Под замком одно значение: паника соседа его не портит.
        self.joins.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn seen(&self) -> MutexGuard<'_, Option<ContentMark>> {
        // Под замком одно значение: паника соседа его не портит.
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Тот ли ролик лежит в этом файле. Ответ — он сам: путь найдут в нём. Ходит на диск.
    pub fn check_footage(&self, film: &Film) -> Result<ContentMark, Refusal> {
        let now = film.content_now()?;
        let mut seen = self.seen();
        match *seen {
            Some(own) if own == now => Ok(now),
            // В лицо его не знает никто. Лежит он там же — верят месту, а переехал — сказать, прежний ли он, некому.
            None if film.file == self.file => {
                *seen = Some(now);
                Ok(now)
            }
            _ => Err(file_changed(film.media)),
        }
    }
}

/// Просьба: чья она и её ключ.
type Key = (ClientId, OperationId);

/// Просьба и все её повторы.
struct Chain {
    /// Повторяют и повтор, поэтому ключ каждого — от той же цепочки.
    keys: Vec<Key>,
    first: Arc<First>,
}

impl Chain {
    /// Не настройка: свои повторы называют первую просьбу, а чужая программа — ту, за которой только что следила.
    const KEYS: usize = 64;

    /// Идёт ли ещё работа. Первую просьбу держит и поручение работы, и пока оно цело, повторить могут в любой миг.
    fn is_underway(&self) -> bool {
        Arc::strong_count(&self.first) > 1
    }

    fn learn(&mut self, key: Key) {
        if self.keys.len() == Self::KEYS {
            // Самую первую помнят всегда: называют чаще всего её.
            self.keys.remove(1);
        }
        self.keys.push(key);
    }
}

/// Цепочки просьб: сначала те, что кончились раньше. Копия — та же память.
#[derive(Clone, Default)]
pub(super) struct Firsts(Arc<Mutex<VecDeque<Chain>>>);

impl Firsts {
    /// Сколько помнят тех, чья работа кончилась. Не настройка: повторяют сразу за концом прежней, а цепочка здесь стоит сотни байт. Идущие сюда не входят: поиск длится минутами, и чужие просьбы
    /// вытеснили бы его собственную раньше, чем её повторят. Не входят и те, кого заказчик повторит сам: он держит их, пока ждёт ([`Asking::keep`]).
    const REMEMBERED: usize = 64;

    fn list(&self) -> MutexGuard<'_, VecDeque<Chain>> {
        // Под замком только список: паника соседа его не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Просьба `repeats` того же клиента. `None` — такой не было, или о ней уже забыли.
    pub fn of(&self, asked: &Asked, repeats: &OperationId) -> Option<Arc<First>> {
        let list = self.list();
        let is_it = |(client, operation): &Key| *client == asked.client && operation == repeats;
        let mut chains = list.iter();
        let found = chains.find(|chain| chain.keys.iter().any(is_it));
        found.map(|chain| Arc::clone(&chain.first))
    }

    /// Запоминает просьбу: повторить могут и её.
    pub fn remember(&self, asking: &Asking<'_>, first: &Arc<First>) {
        asking.keep(first.clone());
        let asked = asking.asked;
        self.keep((asked.client, asked.operation.clone()), first);
    }

    fn keep(&self, key: Key, first: &Arc<First>) {
        let mut list = self.list();
        match list
            .iter_mut()
            .find(|chain| Arc::ptr_eq(&chain.first, first))
        {
            Some(chain) => chain.learn(key),
            None => list.push_back(Chain {
                keys: vec![key],
                first: Arc::clone(first),
            }),
        }
        // Идущие — в конец: забывать их начнут не раньше тех, что к этому мигу уже кончились.
        let (underway, over): (VecDeque<_>, VecDeque<_>) =
            list.drain(..).partition(Chain::is_underway);
        let needless = over.len().saturating_sub(Self::REMEMBERED);
        list.extend(over.into_iter().skip(needless).chain(underway));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: usize) -> Key {
        let operation = OperationId::new(format!("asked-{number}"));
        (ClientId(1), operation.unwrap())
    }

    fn first() -> Arc<First> {
        let film = Film {
            file: PathBuf::from("/films/street.mp4"),
            media: crate::model::ids::MediaId::from_value(1),
            content: None,
        };
        Arc::new(First::about(&film, None))
    }

    impl Firsts {
        fn knows(&self, number: usize) -> bool {
            let key = key(number);
            self.list().iter().any(|chain| chain.keys.contains(&key))
        }
    }

    /// Идущую работу не забывают, сколько бы просьб ни прошло следом, а кончившиеся уходят по одной, начиная с самых давних. Кончилась и она — повторить её ещё успеют: место у неё такое же,
    /// как у той, что кончилась только что.
    #[test]
    fn only_those_that_are_over_are_forgotten() {
        let firsts = Firsts::default();
        let long = first();
        firsts.keep(key(0), &long);
        for number in 1..=Firsts::REMEMBERED * 3 {
            firsts.keep(key(number), &first());
        }
        assert!(firsts.knows(0));
        assert!(!firsts.knows(1) && firsts.knows(Firsts::REMEMBERED * 3));
        drop(long);
        let next = Firsts::REMEMBERED * 3 + 1;
        for number in next..next + Firsts::REMEMBERED - 1 {
            firsts.keep(key(number), &first());
        }
        assert!(firsts.knows(0), "её ещё могли не повторить");
        firsts.keep(key(next + Firsts::REMEMBERED), &first());
        firsts.keep(key(next + Firsts::REMEMBERED + 1), &first());
        assert!(!firsts.knows(0), "память не бездонна");
        assert!(firsts.list().len() <= Firsts::REMEMBERED + 1);
    }

    /// Повторы — та же цепочка: места они не занимают, самую первую просьбу из них помнят всегда, а забывают всех сразу.
    #[test]
    fn repeats_are_one_chain_with_what_they_repeat() {
        let firsts = Firsts::default();
        let stands = first();
        for number in 0..Chain::KEYS * 2 {
            firsts.keep(key(number), &stands);
        }
        assert_eq!(firsts.list().len(), 1);
        assert!(firsts.knows(0) && firsts.knows(Chain::KEYS * 2 - 1));
        assert!(!firsts.knows(1));
        assert_eq!(firsts.list()[0].keys.len(), Chain::KEYS);
    }
}
