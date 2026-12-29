//! Личные полки человека: наборы настроек эффектов, плавности, стили титров, свои эффекты, таблицы цвета, шаблоны и шрифты.
//!
//! Файлы и папки полок открывает только их хозяин, [`ShelvesHome`]: один на программу и один для всех, кто о полках просит. Окно держит
//! снимок ([`Contents`]) и оставляет хозяину просьбы, а ответ забирает в одном из следующих кадров; служба и чужие программы приходят
//! через [`ShelvesPort`].
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `home` | Хозяин: снимок, версии, просьбы, слежение за диском и конец работы |
//! | `order` | Чего просят и чем просьба кончается |
//! | `from_document` | Как вещь для полки берут из монтажа |
//! | `records` | Полки-списки: одна запись внутри файла JSON |
//! | `strict_json` | Разбор JSON, который не теряет ключей |
//! | `places` | Где что лежит |
//! | `port` | Полки глазами чужих программ: `shelf.*` |
//! | `words` | Что случилось с полкой, словами для человека |
mod from_document;
mod home;
mod order;
mod places;
mod port;
mod records;
mod strict_json;
pub(crate) mod words;

pub use from_document::{Content, Source, Taken, code_of};
pub use home::{Contents, Pace, ShelfHands, ShelvesHome};
pub use order::{Also, Deed, Done, Exported, NotDone, Order, Ticket, named};
pub use places::ShelfPlaces;
pub use port::ShelvesPort;
