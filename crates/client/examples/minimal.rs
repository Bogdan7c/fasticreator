//! Самая маленькая чужая программа: узнала, что ей можно, прочитала, поправила, дождалась события и отменила своё.
//!
//! ```text
//! fasticreator --connectors add "My helper" --level edit
//! FASTICREATOR_SECRET=fcreator_… cargo run -p client --example minimal -- my-helper-1a2b3c [сокет]
//! ```
//!
//! Секрет берут из окружения, а не из аргументов: аргументы видны в списке процессов.
use client::{
    Client, Entrance, Local, News, Settings,
    protocol::{Ask, Availability, EventBody, Place, Topic, VariantId},
};
use serde_json::json;
use std::{error::Error, time::Duration};

/// Сколько ждать рассказа о своей же правке.
const NEWS_WITHIN: Duration = Duration::from_secs(10);

const MAIN: VariantId = VariantId(1);

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let connector = args.next().ok_or("name the connector")?;
    let secret = std::env::var("FASTICREATOR_SECRET")?;
    // Адрес сокета называют, когда открыто несколько редакторов.
    let editor = args
        .next()
        .map_or_else(Local::newest, |path| Ok(Local::at(path)))?;
    let entrance = Entrance::knock(&connector, &secret)?;
    let client = Client::connect(editor, entrance, Settings::named("Minimal example")?)?;
    let place = Place::root(MAIN);

    let known = client.capabilities()?;
    println!("the editor can do {} things", known.list.len());
    let now = client.situation()?;
    println!("version {}, rights: {}", now.revision, now.grants.len());
    // Доступность спрашивают, а не угадывают: ответ тот же, что дала бы сама правка.
    let (_, availability) = client.availability(Ask {
        place: place.clone(),
        operations: vec!["marker.add".to_owned()],
        objects: Vec::new(),
        at: None,
    })?;
    let can_mark = availability.get("marker.add");
    if can_mark != Some(&Availability::Ready) {
        println!("not allowed to edit: {can_mark:?}");
        return Ok(());
    }

    let markers = client.pages("marker.list", json!({}), place.clone());
    let mut count = 0;
    for page in markers {
        count += page?.items.as_array().map_or(0, Vec::len);
    }
    println!("{count} markers");

    // Подписка с версии, которую уже прочитали: между чтением и подпиской ничего не потеряется.
    client.subscribe_after(&[Topic::Document], now.event)?;
    let receipt = client
        .edit(place, now.revision)
        .command("marker.add", json!({ "at": "2s" }))
        .labelled("Mark the beat")
        .send()?;
    println!("edited: version {}", receipt.revision);

    while let Some(news) = client.next_news(NEWS_WITHIN)? {
        match news {
            News::Event(event) => {
                if let EventBody::Edited { label, .. } = &event.body {
                    println!("heard: “{label}”");
                    break;
                }
            }
            // Часть событий выброшена: состояние перечитывают, а не досчитывают.
            News::Gap(_) => println!("missed something, reading again"),
            // Возвращения и прореженные показания ждать не мешают.
            _ => {}
        }
    }

    let undone = client.undo(MAIN, client.situation()?.revision)?;
    println!("undone: version {}", undone.revision);
    client.close();
    Ok(())
}
