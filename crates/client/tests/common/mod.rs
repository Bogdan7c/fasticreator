//! Стол у двери общий; здесь — клиенты за ним.
#![allow(dead_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../../../channel/tests/common/mod.rs"]
mod bench;
pub mod studio;

pub use bench::*;

use client::{
    Client, Dial, Entrance, Error, Line, News, Settings, Web, line::over_bytes, over_channels,
    protocol::*,
};
use std::{io, sync::Arc, time::Duration};

pub fn entrance(name: &str) -> Entrance {
    Entrance::knock(name, secret_of(name).reveal()).unwrap()
}

pub fn settings(name: &str) -> Settings {
    Settings {
        answer_within: PATIENCE,
        reconnect_for: PATIENCE,
        deliveries: vec![Delivery::Raw, Delivery::Encoded],
        ..Settings::named(name).unwrap()
    }
}

/// Подключает коннектор `name` через веб-канал.
pub fn come_by_web(web: &channel::WebDoor, name: &str) -> Result<Client, Error> {
    Client::connect(Web::at(web.address()), entrance(name), settings(name))
}

#[cfg(unix)]
pub fn come_locally(local: &channel::LocalDoor, name: &str) -> Result<Client, Error> {
    let dial = client::Local::at(local.path());
    Client::connect(dial, entrance(name), settings(name))
}

/// Подключает его внутри программы: сообщения не переводятся в текст.
pub fn come_inside(bench: &Bench, name: &str) -> Result<Client, Error> {
    let (door, connector) = (bench.door.clone(), ConnectorId::new(name).unwrap());
    let dial = move || {
        let inside = door.join_inside(connector.clone())?;
        Ok(over_channels(inside.to_kernel, inside.from_kernel))
    };
    Client::connect(dial, Entrance::Vouched, settings(name))
}

/// Подключает его двумя трубами, как службу за stdin и stdout.
pub fn come_by_streams(bench: &Bench, name: &str) -> Result<Client, Error> {
    let (door, connector) = (bench.door.clone(), ConnectorId::new(name).unwrap());
    let dial = move || {
        let (from_client, to_kernel) = io::pipe()?;
        let (from_kernel, to_client) = io::pipe()?;
        let (door, connector) = (door.clone(), connector.clone());
        std::thread::spawn(move || door.converse(from_client, to_client, connector));
        Ok(over_bytes(from_kernel, to_kernel, NoHangup))
    };
    Client::connect(dial, Entrance::Vouched, settings(name))
}

pub struct NoHangup;

impl client::line::Hangup for NoHangup {
    fn hang_up(&self) {}
}

pub fn place() -> Place {
    Place::root(VariantId(1))
}

pub fn mark(client: &Client, at: &str) -> Result<Receipt, Error> {
    let revision = client.situation()?.revision;
    let edit = client.edit(place(), revision);
    edit.command("marker.add", Value::from_iter([("at", at)]))
        .send()
}

/// Следующее событие; разрыву и обрыву здесь взяться неоткуда.
pub fn next_event(client: &Client) -> Event {
    match client.next_news(PATIENCE).unwrap() {
        Some(News::Event(event)) => event,
        other => panic!("ждали события: {other:?}"),
    }
}

/// Ничего нового нет: проверяют просьбой, ответ на которую пришёл бы позже новостей.
pub fn is_quiet(client: &Client) -> bool {
    client.situation().unwrap();
    client.next_news(Duration::ZERO).unwrap().is_none()
}

/// Подключается настоящим способом, но даёт вмешаться в каждую новую связь.
pub fn through<D: Dial + 'static>(
    dial: D,
    meddle: impl Fn(Line) -> Line + Send + Sync + 'static,
) -> impl Dial + 'static {
    let dial = Arc::new(dial);
    move || dial.dial().map(&meddle)
}
