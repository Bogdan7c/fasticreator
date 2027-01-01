//! Куда физика увела тело. Клип не знает, кто и как это считает: он только спрашивает.
use crate::model::{
    ids::ClipId,
    knowledge::Told,
    mask::MaskVector,
    time::{Time, TimeRange},
};
use std::{any::Any, ops::Range, sync::Arc};

/// Перевод точек кадра: где тело было, когда его отпустили, и где оно сейчас. Отсчёт — от середины кадра.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ride {
    /// Вокруг какой точки тело вертится и где эта точка теперь.
    pub start: MaskVector,
    pub place: MaskVector,
    /// Насколько повернулось, в градусах по часовой стрелке.
    pub turn: f32,
}

impl Ride {
    /// Где теперь точка кадра, которая едет вместе с телом.
    pub fn carried(&self, point: MaskVector) -> MaskVector {
        self.place.plus(point.minus(self.start).turned(self.turn))
    }

    /// Обратно: откуда приехала точка, которая теперь здесь.
    pub fn origin(&self, point: MaskVector) -> MaskVector {
        self.start.plus(point.minus(self.place).turned(-self.turn))
    }
}

/// Края частей предмета, от середины кадра: по кольцу на часть. Частей много — соседние делят одну рамку. У верёвки вместо
/// кольца точки её хода.
pub type Rings = Arc<[Vec<MaskVector>]>;

/// Тела одного монтажа.
///
/// Места тел живут в видеопамяти, и рисование читает их там. Здесь — то, что нужно процессору: ответы о названных клипах,
/// и размер их от числа тел не зависит. Кому ждать нельзя, тот получает прошлый ответ, пока не придёт новый, и видит, что
/// он прошлый.
pub trait Bodies: Send + Sync {
    /// Куда уехал клип целиком. Ответ «никуда» — его ещё ведёт анимация или он распался на части.
    fn ride_at(&self, clip: ClipId, at: Time) -> Told<Ride>;

    /// Края того, что гнётся или распалось.
    fn rings_at(&self, clip: ClipId, at: Time) -> Told<Rings>;

    /// Где сейчас то, за что держатся концы верёвки или пружины, от середины кадра. `None` — конец держится не за тело.
    fn ends_at(&self, link: ClipId, at: Time) -> Told<[Option<MaskVector>; 2]>;

    /// Где в эти моменты были середины частей клипа: по списку мест на часть.
    fn way_of(&self, clip: ClipId, moments: &[Time]) -> Told<Vec<Vec<MaskVector>>>;

    /// Весь путь клипа, который падает целиком. Ждёт ответа: зовут по щелчку, а не каждый кадр.
    fn rides_of(&self, clip: ClipId, moments: &[Time]) -> Told<Vec<Ride>>;

    /// Те же тела для того, кому ждать нельзя: он получает последнее, что известно.
    fn unhurried(&self) -> Arc<dyn Bodies>;

    /// То, что понимает только рисование: откуда видеокарте взять позы. Модель это лишь передаёт.
    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>>;

    /// Докуда расчёт дошёл. `None` — он ещё не начинался.
    fn readiness(&self) -> Option<Readiness>;

    /// Что из прежнего расчёта этому пригодилось. `None` — тела ещё собирают.
    fn basis(&self) -> Option<Basis> {
        None
    }

    /// Сорвался ли расчёт. Ждать такой нечего, поэтому [`is_ready_until`](Self::is_ready_until) отвечает «готов»: кому важен не показ, а
    /// готовый ролик, спрашивает ещё и об этом.
    fn broken(&self) -> Option<Broken> {
        None
    }

    /// Сколько раз расчёт начинали заново: файл, из которого взяли готовое, пропал или оказался испорчен. Нарисованное и услышанное раньше — уже о другом падении, и складывать их с новым нельзя.
    fn recounted(&self) -> u64 {
        0
    }

    /// Читает до последнего байта файл, из которого взяли готовое, пока `go_on` отвечает «да». `false` — файл подвёл: посчитают здесь, а всё, что успели построить по нему, строят снова.
    fn is_source_whole(&self, _go_on: &dyn Fn() -> bool) -> bool {
        true
    }

    /// Всё ли посчитано до момента `at`. Отвечает сразу. Расчёт, которому считать нечего, готов весь.
    fn is_ready_until(&self, at: Time) -> bool;

    /// Удары клипа за время `within`, по порядку. Кто ждёт расчёт, ждёт и здесь; остальным — сколько уже известно.
    fn strikes_of(&self, clip: ClipId, within: TimeRange) -> Vec<Strike>;
}

/// Сбой расчёта.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    /// В какое время предметы стоят там, где их застал отказ.
    pub over: Range<Time>,
    /// Который это сбой с запуска программы. Номер у сбоя один, сколько бы раз о нём ни спросили, и правка, которой физика не касается,
    /// его не меняет.
    pub number: u64,
}

/// Посчитанное лежит в видеопамяти: описывать нечего.
impl std::fmt::Debug for dyn Bodies {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Bodies")
    }
}

/// Клип или его часть обо что-то ударились.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    pub at: Time,
    /// Где это случилось, от середины кадра.
    pub place: MaskVector,
    /// Сила: единица — упал с высоты всего кадра. Бывает и больше.
    pub force: f32,
    /// Какая доля предмета ударилась: у целого единица, у осколка — его часть.
    pub share: f32,
}

impl Strike {
    /// Сколько от удара пыли и шума. Полсотни осколков пылят и звенят не в пятьдесят раз сильнее целого: у каждого — по корню
    /// из его доли.
    pub fn effect(&self) -> f32 {
        self.force * self.share.sqrt()
    }
}

/// Что из прежнего расчёта пригодилось этому и почему остальное считали заново. Сравнивают то, что расчёт получает на вход: силуэты и
/// записи шагов, а не правки документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    pub reason: Recount,
    /// До этого момента взято готовое. `None` — ничего.
    pub kept_until: Option<Time>,
    /// Клипы с другим силуэтом: формы их тел не те, что были.
    pub reshaped: Vec<ClipId>,
    /// Клипы, которые отличаются от прежних хоть чем-то, пусть физика этого и не видит: цветом, именем.
    pub edited: Vec<ClipId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recount {
    /// Прежнего расчёта с теми же клипами не помнят.
    First,
    /// Готовое прочитано из файла: физику закрепили.
    Kept,
    /// Тела и каждый шаг прежние.
    Nothing,
    /// Прежний расчёт сам не был закончен. Различий в нём не нашли, и взято всё, что было.
    Unfinished,
    /// Тела прежние, но с какого-то шага движутся или толкаются иначе: до него всё взято готовым.
    Steps,
    /// Другие сами тела: силуэт, состав, крепления. Считают с первого шага.
    Bodies,
}

/// Какая часть монтажа посчитана.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    /// Когда отпускают первое тело.
    pub start: Time,
    /// До этого момента место тел известно.
    pub ready: Time,
    pub end: Time,
}
