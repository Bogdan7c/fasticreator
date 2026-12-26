//! Куда физика увела тело. Клип не знает, кто и как это считает: он только спрашивает.
use crate::model::{
    ids::ClipId,
    mask::MaskVector,
    time::{Time, TimeRange},
};
use std::{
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

/// Тела одного монтажа.
pub trait Bodies: Send + Sync {
    /// Куда уехал клип целиком. `None` — его ещё ведёт анимация, он распался на части или расчёт сюда не дошёл.
    fn ride_at(&self, clip: ClipId, at: Time) -> Option<Ride>;

    /// То же для каждой буквы или слова. Части, которой нет, досталось `None`.
    fn pieces_at(&self, clip: ClipId, at: Time) -> Option<Vec<Option<Ride>>>;

    /// Узелки верёвки, ткани или мягкого клипа. `None` — клип не гнётся, его ещё не отпустили или расчёт сюда не дошёл.
    fn limp_at(&self, clip: ClipId, at: Time) -> Option<Limp>;

    /// Где сейчас то, за что держатся концы верёвки или пружины, от середины кадра. `None` — конец держится не за тело.
    fn ends_at(&self, link: ClipId, at: Time) -> [Option<MaskVector>; 2];

    /// Те же тела для того, кому ждать нельзя: он получает последнее посчитанное место.
    fn unhurried(&self) -> Arc<dyn Bodies>;

    /// Докуда расчёт дошёл. `None` — он ещё не начинался.
    fn readiness(&self) -> Option<Readiness>;

    /// Всё ли посчитано до момента `at`. Отвечает сразу. Расчёт, которому считать нечего, готов весь.
    fn is_ready_until(&self, at: Time) -> bool;

    /// Удары клипа за время `within`, по порядку. Кто ждёт расчёт, ждёт и здесь; остальным — сколько уже известно.
    fn strikes_of(&self, clip: ClipId, within: TimeRange) -> Vec<Strike>;
}

/// Гибкий клип в один момент.
#[derive(Debug, Clone, PartialEq)]
pub struct Limp {
    /// Куски: пряди верёвки, буквы мягкого титра, одно полотнище ткани.
    pub pieces: Vec<LimpPiece>,
}

/// Узелки одного куска: по рядам, в ряду слева направо. У верёвки ряд один.
#[derive(Debug, Clone, PartialEq)]
pub struct LimpPiece {
    /// Какая это часть клипа по порядку: буква, слово, прядь.
    pub part: usize,
    pub columns: usize,
    /// Прямоугольник картинки, на который легла сетка: левый верхний и правый нижний углы от середины клипа. У
    /// верёвки его нет.
    pub window: [MaskVector; 2],
    /// Где узелки сейчас, от середины кадра. Третье число — насколько узелок ближе к зрителю, в тех же точках.
    pub places: Vec<[f32; 3]>,
    /// Узелки, за которыми разрыв: у верёвки — перед следующим узелком, у ткани — на клетке справа внизу.
    pub torn: Vec<usize>,
}

impl LimpPiece {
    /// Край куска по узелкам, обойдённый по кругу. `inset` — сколько рядов от края отступить: сетка мягкого шире его
    /// самого на клетку.
    pub fn border(&self, inset: usize) -> Vec<MaskVector> {
        let (columns, rows) = (self.columns, self.places.len() / self.columns.max(1));
        let inset = if columns.min(rows) > 2 * inset + 1 {
            inset
        } else {
            0
        };
        let (Some(right), Some(low)) =
            (columns.checked_sub(inset + 1), rows.checked_sub(inset + 1))
        else {
            return Vec::new();
        };
        let above = (inset..right).map(|column| (column, inset));
        let aside = (inset..low).map(|row| (right, row));
        let below = (inset + 1..=right).rev().map(|column| (column, low));
        let back = (inset + 1..=low).rev().map(|row| (inset, row));
        let around = above.chain(aside).chain(below).chain(back);
        let place = |(column, row)| self.places.get(row * columns + column);
        around
            .filter_map(place)
            .map(|[x, y, _]| MaskVector::new(*x, *y))
            .collect()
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
        let is_shown = self.bodies().is_some();
        formatter.debug_tuple("BodyBoard").field(&is_shown).finish()
    }
}
