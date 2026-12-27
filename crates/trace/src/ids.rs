//! Номера, по которым записи разных потоков складываются в одну историю.
use std::{
    fmt,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
};

macro_rules! numbers {
    ($($(#[$about:meta])* $Number:ident => $Variant:ident = $code:literal $kind:literal,)+) => {
        $(
            $(#[$about])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $Number(u64);

            impl $Number {
                pub const fn new(number: u64) -> Self {
                    Self(number)
                }

                pub const fn number(self) -> u64 {
                    self.0
                }
            }

            impl From<$Number> for Id {
                fn from(number: $Number) -> Self {
                    Self::$Variant(number)
                }
            }

            impl Reference for $Number {
                fn id(self) -> Option<Id> {
                    Some(self.into())
                }
            }
        )+

        /// То, о чём запись, или то, из-за чего она появилась. Вид номера хранится вместе с ним: кадр 5 и
        /// работа 5 не путаются.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Id { $($Variant($Number),)+ }

        impl Id {
            /// Вид одним байтом и само число: так номер лежит в кольце и в журнале на диске. Байт вида навсегда
            /// остаётся за ним.
            pub const fn coded(self) -> (u8, u64) {
                match self { $(Self::$Variant(number) => ($code, number.0),)+ }
            }

            /// Обратный ход к [`coded`](Self::coded). `None` — вид незнаком.
            pub const fn decoded(code: u8, number: u64) -> Option<Self> {
                match code {
                    $($code => Some(Self::$Variant($Number(number))),)+
                    _ => None,
                }
            }

            /// Постоянное имя вида для выгрузки и запросов.
            pub const fn kind(self) -> &'static str {
                match self { $(Self::$Variant(_) => $kind,)+ }
            }

            fn named(kind: &str, number: u64) -> Option<Self> {
                match kind {
                    $($kind => Some(Self::$Variant($Number(number))),)+
                    _ => None,
                }
            }
        }
    };
}

numbers! {
    /// Действие человека или клиента: команда, жест, запрос.
    OperationId => Operation = 1 "operation",
    /// Подтверждённая версия документа.
    RevisionId => Revision = 2 "revision",
    /// План воспроизведения, собранный из версии.
    PlanId => Plan = 3 "plan",
    /// Один кадр картинки от заказа до показа.
    FrameId => Frame = 4 "frame",
    /// Фоновая работа.
    JobId => Job = 5 "job",
    /// Отправка на видеокарту. Если у карты несколько очередей, номер обязан различать и очередь.
    SubmissionId => Submission = 6 "submission",
    /// Сама запись журнала: на неё можно сослаться как на причину.
    EventId => Event = 7 "event",
    /// Ветка документа.
    VariantId => Variant = 8 "variant",
}

/// `frame:5`. Обратно читает [`FromStr`].
impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.kind(), self.coded().1)
    }
}

/// Текст не похож на номер вида `frame:5`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAnId;

impl fmt::Display for NotAnId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("номер пишется как «вид:число», например frame:5")
    }
}

impl std::error::Error for NotAnId {}

impl FromStr for Id {
    type Err = NotAnId;

    fn from_str(text: &str) -> Result<Self, NotAnId> {
        let (kind, number) = text.split_once(':').ok_or(NotAnId)?;
        let number = number.parse().map_err(|_| NotAnId)?;
        Self::named(kind, number).ok_or(NotAnId)
    }
}

macro_rules! given_here {
    ($($(#[$about:meta])* $Number:ident after $before:expr;)+) => {
        $(
            impl $Number {
                $(#[$about])*
                pub fn fresh() -> Self {
                    static LAST: AtomicU64 = AtomicU64::new($before);
                    // Порядок с другими потоками не нужен: важно лишь, что номер достаётся одному.
                    Self(LAST.fetch_add(1, Ordering::Relaxed) + 1)
                }
            }
        )+
    };
}

/// Реестр работ ядра считает с единицы и столько работ не заведёт никогда.
const BEYOND_THE_REGISTRY: u64 = 1 << 48;

given_here! {
    /// Номер нового плана: за время жизни программы не повторяется.
    PlanId after 0;
    /// Номер нового кадра: за время жизни программы не повторяется, кто бы кадры ни заказывал.
    FrameId after 0;
    /// Номер мелкой работы, которой нет в реестре ядра: декодирование кадра, один блок звука. С номерами реестра
    /// не встречается.
    JobId after BEYOND_THE_REGISTRY;
}

/// Дорожка занимает старшие 16 бит, порядковый номер — остальные 48. При миллионе записей в секунду их
/// хватает почти на девять лет.
const POSITION_BITS: u32 = 48;

impl EventId {
    pub(crate) const fn at(lane: u16, position: u64) -> Self {
        Self(((lane as u64) << POSITION_BITS) | (position & ((1 << POSITION_BITS) - 1)))
    }
}

/// Всё, на что запись умеет сослаться. `None` — события нет в журнале, и ссылка не ставится: так ответ
/// [`Event::send`](crate::Event::send) передаётся дальше без проверок.
pub trait Reference {
    fn id(self) -> Option<Id>;
}

impl Reference for Id {
    fn id(self) -> Option<Id> {
        Some(self)
    }
}

impl<Target: Reference> Reference for Option<Target> {
    fn id(self) -> Option<Id> {
        self.and_then(Reference::id)
    }
}

/// Кто писал: поток или отдельный [`Writer`](crate::Writer). За время жизни программы не повторяется.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadNumber(pub(crate) u32);

impl ThreadNumber {
    pub const fn number(self) -> u32 {
        self.0
    }
}

impl fmt::Display for ThreadNumber {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}
