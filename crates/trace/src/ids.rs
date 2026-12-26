//! Номера, по которым записи разных потоков складываются в одну историю.
use std::fmt;

macro_rules! numbers {
    ($($(#[$about:meta])* $Number:ident => $Variant:ident = $code:literal,)+) => {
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
            /// Вид одним байтом и само число: так номер лежит в кольце.
            pub(crate) const fn coded(self) -> (u8, u64) {
                match self { $(Self::$Variant(number) => ($code, number.0),)+ }
            }

            pub(crate) const fn decoded(code: u8, number: u64) -> Option<Self> {
                match code {
                    $($code => Some(Self::$Variant($Number(number))),)+
                    _ => None,
                }
            }
        }
    };
}

numbers! {
    /// Действие человека или клиента: команда, жест, запрос.
    OperationId => Operation = 1,
    /// Подтверждённая версия документа.
    RevisionId => Revision = 2,
    /// План воспроизведения, собранный из версии.
    PlanId => Plan = 3,
    /// Один кадр картинки от заказа до показа.
    FrameId => Frame = 4,
    /// Фоновая работа.
    JobId => Job = 5,
    /// Отправка на видеокарту. Если у карты несколько очередей, номер обязан различать и очередь.
    SubmissionId => Submission = 6,
    /// Сама запись журнала: на неё можно сослаться как на причину.
    EventId => Event = 7,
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
