//! Нейросети на видеокарте.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `weights` | Чтение файла весов |
//! | `network` | Описание сети: числа, состояние и операции; сборка шейдеров под размеры |
//! | `layers` | Обычные слои: линейный, свёртка, память GRU, сложение |
//! | `plan` | Какие числа по очереди делят один рабочий буфер |
//! | `upload` | Отправка весов в видеопамять частями |
//! | `session` | Прогон сети кусок за куском; здесь живёт состояние между кусками |
//! | `shelf` | Менеджер моделей: загрузка, хранение и вытеснение весов |
//! | `engine` | Очередь заданий: срочное вперёд, ненужное бросается |
//! | `transformer` | Слои внимания: каждый ряд сам решает, на что смотреть |
//! | `moments` | Свёртка по времени |
//! | `voice` | Очистка голоса от шума |
//! | `speech` | Распознавание речи |
//! | `timing` | Когда прозвучало каждое слово уже известного текста |
//!
//! Главные правила:
//! - веса общие и неизменные ([`Network`]), а состояние у каждого прогона своё ([`Session`]);
//! - задание работает короткими кусками, между ними очередь может переключиться или бросить его;
//! - данные между кадром и сетью ходят буферами видеокарты, процессор их не видит.
mod engine;
mod error;
mod layers;
mod moments;
mod network;
mod plan;
mod session;
mod shelf;
pub mod speech;
pub mod timing;
mod transformer;
mod upload;
pub mod voice;
mod weights;

pub use engine::{Desk, Job, Neural, Outcome, Step, Ticket, Urgency};
pub use error::{NeuralError, Result};
pub use layers::{Activation, Stride};
pub use network::{
    Beginning, Binding, ConstantId, Element, Network, NetworkBuilder, Operation, Shape, StateId,
    TensorId,
};
pub use session::{Input, Session};
pub use shelf::Model;
pub use weights::Weights;
