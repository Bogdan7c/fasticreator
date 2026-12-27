//! Куда физика увела тело. Клип не знает, кто и как это считает: он только спрашивает.
use crate::model::{
    ids::ClipId,
    mask::MaskVector,
    time::{Time, TimeRange},
};
use std::{
    any::Any,
    fmt,
    sync::{Arc, PoisonError, RwLock},
};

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
/// и размер их от числа тел не зависит. Кому ждать нельзя, тот получает прошлый ответ, пока не придёт новый.
pub trait Bodies: Send + Sync {
    /// Куда уехал клип целиком. `None` — его ещё ведёт анимация, он распался на части или ответа ещё нет.
    fn ride_at(&self, clip: ClipId, at: Time) -> Option<Ride>;

    /// Края того, что гнётся или распалось. `None` — ответа ещё нет.
    fn rings_at(&self, clip: ClipId, at: Time) -> Option<Rings>;

    /// Где сейчас то, за что держатся концы верёвки или пружины, от середины кадра. `None` — конец держится не за тело.
    fn ends_at(&self, link: ClipId, at: Time) -> [Option<MaskVector>; 2];

    /// Где в эти моменты были середины частей клипа: по списку мест на часть.
    fn way_of(&self, clip: ClipId, moments: &[Time]) -> Vec<Vec<MaskVector>>;

    /// Весь путь клипа, который падает целиком. Ждёт ответа: зовут по щелчку, а не каждый кадр.
    fn rides_of(&self, clip: ClipId, moments: &[Time]) -> Option<Vec<Ride>>;

    /// Те же тела для того, кому ждать нельзя: он получает последнее, что известно.
    fn unhurried(&self) -> Arc<dyn Bodies>;

    /// То, что понимает только рисование: откуда видеокарте взять позы. Модель это лишь передаёт.
    fn stage(&self) -> Option<Arc<dyn Any + Send + Sync>>;

    /// Докуда расчёт дошёл. `None` — он ещё не начинался.
    fn readiness(&self) -> Option<Readiness>;

    /// Всё ли посчитано до момента `at`. Отвечает сразу. Расчёт, которому считать нечего, готов весь.
    fn is_ready_until(&self, at: Time) -> bool;

    /// Удары клипа за время `within`, по порядку. Кто ждёт расчёт, ждёт и здесь; остальным — сколько уже известно.
    fn strikes_of(&self, clip: ClipId, within: TimeRange) -> Vec<Strike>;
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

/// Какая часть монтажа посчитана.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    /// Когда отпускают первое тело.
    pub start: Time,
    /// До этого момента место тел известно.
    pub ready: Time,
    pub end: Time,
}

/// Доска, на которой расчёт вывешивает свои тела. Правки документа её не меняют, а на картинку влияют только сами
/// тела: что считать, решает содержимое клипов. Поэтому все копии документа смотрят на одну доску.
#[derive(Clone, Default)]
pub struct BodyBoard(Arc<RwLock<Option<Arc<dyn Bodies>>>>);

impl BodyBoard {
    /// Доска, на которой уже что-то висит.
    #[cfg(test)]
    pub fn with(bodies: Arc<dyn Bodies>) -> Self {
        Self(Arc::new(RwLock::new(Some(bodies))))
    }

    pub fn show(&self, bodies: Option<Arc<dyn Bodies>>) {
        // Паника соседа доску не портит: на ней либо старые тела, либо новые.
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = bodies;
    }

    pub fn bodies(&self) -> Option<Arc<dyn Bodies>> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Документы с одинаковыми клипами одинаковы, где бы их ни считали.
impl PartialEq for BodyBoard {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl fmt::Debug for BodyBoard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Тела приходят и уходят, а клип от этого другим не становится: по его описанию узнают закреплённый расчёт.
        formatter.write_str("BodyBoard")
    }
}
