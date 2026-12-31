//! Нейросети на видеокарте.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `weights` | Чтение файла весов |
//! | `checkpoint` | Файл весов PyTorch: разобрать, ничего не исполняя |
//! | `network` | Описание сети: числа, состояние и операции; сборка шейдеров под размеры |
//! | `layers` | Обычные слои: линейный, свёртка, память GRU, сложение |
//! | `plan` | Какие числа по очереди делят один рабочий буфер |
//! | `upload` | Отправка весов в видеопамять частями |
//! | `session` | Прогон сети кусок за куском; здесь живёт состояние между кусками |
//! | `shelf` | Менеджер моделей: загрузка, хранение и вытеснение весов |
//! | `engine` | Очередь заданий: срочное вперёд, ненужное бросается |
//! | `transformer` | Слои внимания: каждый ряд сам решает, на что смотреть |
//! | `attention` | Внимание с любым числом голов: кто спрашивает, кого и что ему открыто |
//! | `moments` | Свёртка по времени |
//! | `kernel` | Веса слоя обычными числами: их складывают до отправки |
//! | `picture` | Слои картинки: свёртка, увеличение вдвое, вес каналов |
//! | `voice` | Очистка голоса от шума |
//! | `speech` | Распознавание речи |
//! | `detail` | Больше точек и деталей в картинке |
//! | `faces` | Найти лица в кадре |
//! | `follow` | Найти предмет в кадре и держать его дальше |
//! | `retina` | Кадр из видеопамяти на вход сети |
//! | `stretch` | Таблица мест, растянутая на другую сетку |
//! | `area` | Внимание по площади кадра: окошками или целиком, с учётом расстояния |
//! | `rise` | Увеличить картинку вдвое и сложить с подробностями одной свёрткой |
//! | `between` | Нарисовать кадр между двумя соседними |
//! | `matte` | Мягкий край предмета: волосы, шерсть, смаз |
//! | `relief` | Куда в кадре повёрнуты поверхности и что дальше от камеры |
//! | `timing` | Когда прозвучало каждое слово уже известного текста |
//!
//! Главные правила:
//! - веса общие и неизменные ([`Network`]), а состояние у каждого прогона своё ([`Session`]);
//! - задание работает короткими кусками, между ними очередь может переключиться или бросить его;
//! - данные между кадром и сетью ходят буферами видеокарты, процессор их не видит.
mod area;
mod attention;
pub mod between;
mod checkpoint;
pub mod detail;
mod engine;
mod error;
pub mod faces;
pub mod follow;
pub mod journal;
mod kernel;
mod layers;
mod layout;
pub mod matte;
mod moments;
mod network;
mod picture;
mod plan;
pub mod relief;
mod retina;
mod rise;
mod session;
mod shelf;
pub mod speech;
mod stretch;
pub mod timing;
mod transformer;
mod upload;
pub mod voice;
mod weights;

pub use engine::{Desk, Job, Neural, Outcome, Step, Ticket, Urgency, Waited};
pub use error::{NeuralError, Result};
pub use layers::{Activation, Stride};
pub use network::{
    Beginning, Binding, ConstantId, Element, Network, NetworkBuilder, Operation, Shape, StateId,
    TensorId,
};
pub use session::{Input, Session};
pub use shelf::Model;
pub use weights::Weights;
