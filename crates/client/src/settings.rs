//! Настройки клиента. У каждой есть разумное умолчание: назвать надо только себя.
use protocol::{ClientName, Delivery, OutOfRange, Resume};
use std::time::Duration;

/// Что делать, когда право выдано с условием «спросить владельца».
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnerDecides {
    /// Ждать его ответа и повторить просьбу самим.
    #[default]
    Wait,
    /// Сразу вернуть отказ `needs_confirmation`: программа подождёт или расскажет об этом сама.
    TellMe,
}

#[derive(Clone, Debug)]
pub struct Settings {
    /// Как владелец увидит этого клиента. Прав имя не даёт.
    pub name: ClientName,
    /// Сколько ждать ответа на одну просьбу вместе с возвращением связи. Столько же тишины о работе — и о ней спрашивают сами.
    pub answer_within: Duration,
    /// Сколько возвращать оборвавшуюся связь. Ноль — не возвращать.
    pub reconnect_for: Duration,
    /// Сколько повторять просьбу, на которую ответили «позже»: не досчитана физика, занят файл.
    pub retry_for: Duration,
    pub owner_decides: OwnerDecides,
    /// Сколько непрочитанных новостей держать. Не поместились — вместо них будет разрыв.
    pub news_waiting: usize,
    /// Какими путями программа умеет брать кадры и звук. Обычный — байтами: их читает [`Leased::bytes`](crate::Leased::bytes).
    pub deliveries: Vec<Delivery>,
    /// Кем программа была до своего перезапуска.
    pub resume: Option<Resume>,
}

impl Settings {
    pub fn named(name: &str) -> Result<Self, OutOfRange> {
        Ok(Self {
            name: ClientName::new(name)?,
            answer_within: Duration::from_secs(60),
            reconnect_for: Duration::from_secs(30),
            retry_for: Duration::from_secs(10),
            owner_decides: OwnerDecides::default(),
            news_waiting: 10_000,
            deliveries: vec![Delivery::Raw],
            resume: None,
        })
    }
}
