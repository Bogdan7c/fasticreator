//! Полный круг чужой программы: открыть проект, узнать, что с ним можно делать, прочитать свойство, поправить его, услышать о
//! своей правке, получить кадр и вывести отрезок в файл, видя ход.
//!
//! Собрана программа только из библиотеки `client`: ни одной части редактора внутри нет. Говорит она с любым редактором, в том
//! числе со службой без окна.
//!
//! ```text
//! fasticreator --connectors add "My tour" --level edit --folder ~/Videos --export
//! fasticreator --serve
//! FASTICREATOR_SECRET=fcreator_… cargo run -p client --example tour -- my-tour-1a2b3c ~/Videos/film.fcreator --export ~/Videos [сокет]
//! ```
//!
//! В проекте нужна хотя бы одна фигура: её программа и притушит. Без `--export` всё, кроме вывода видео, то же самое.
use client::{
    Client, Entrance, Local, News, Picture, Settings,
    protocol::{Ask, Availability, EventBody, JobState, Place, Topic, VariantId},
};
use serde_json::{Value, json};
use std::{error::Error, path::PathBuf, time::Duration};

/// Сколько ждать рассказа о своей же правке.
const NEWS_WITHIN: Duration = Duration::from_secs(10);
/// Так эта программа называет свою правку: это видит человек в истории и слышат другие программы.
const LABEL: &str = "Dim the shape";
/// Насколько притушить фигуру, в процентах.
const DIMMED: f64 = 50.0;

/// Что назвали при запуске.
struct Asked {
    connector: String,
    project: PathBuf,
    /// Куда вывести отрезок. Не названо — не выводить.
    export_to: Option<PathBuf>,
    /// Адрес редактора. Не назван — самый недавний из открытых.
    socket: Option<String>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let asked = read_arguments(std::env::args().skip(1))?;
    // Секрет берут из окружения, а не из аргументов: аргументы видны в списке процессов.
    let secret = std::env::var("FASTICREATOR_SECRET")?;
    let editor = asked
        .socket
        .as_ref()
        .map_or_else(Local::newest, |path| Ok(Local::at(path)))?;
    let entrance = Entrance::knock(&asked.connector, &secret)?;
    let client = Client::connect(editor, entrance, Settings::named("Tour example")?)?;
    let place = Place::root(VariantId(1));

    open(&client, &asked.project)?;
    let shape = first_shape(&client, &place)?;
    discover(&client, &place, &shape)?;
    show_frame(&client, &place, "before")?;
    dim(&client, &place, &shape)?;
    show_frame(&client, &place, "after")?;
    match asked.export_to {
        Some(folder) => export_range(&client, &place, folder)?,
        None => println!("export: not asked"),
    }
    client.close();
    Ok(())
}

fn read_arguments(mut args: impl Iterator<Item = String>) -> Result<Asked, Box<dyn Error>> {
    let connector = args.next().ok_or("name the connector")?;
    // Пути нужны целиком: редактор живёт в другой папке.
    let project = PathBuf::from(args.next().ok_or("name the project file")?).canonicalize()?;
    let (mut export_to, mut socket) = (None, None);
    while let Some(argument) = args.next() {
        if argument == "--export" {
            let folder = args.next().ok_or("name the folder for the video")?;
            export_to = Some(PathBuf::from(folder).canonicalize()?);
        } else {
            socket = Some(argument);
        }
    }
    Ok(Asked {
        connector,
        project,
        export_to,
        socket,
    })
}

/// Проект открывает сама программа: права на это проверяет редактор, и несохранённого он не выбросит.
fn open(client: &Client, project: &PathBuf) -> Result<(), Box<dyn Error>> {
    client.act("project.open", json!({ "path": project }))?;
    println!("opened: version {}", client.situation()?.revision);
    Ok(())
}

/// Что редактор умеет вообще и что из нужного этой программе можно сейчас с этой фигурой: доступность спрашивают, а не угадывают.
fn discover(client: &Client, place: &Place, shape: &Value) -> Result<(), Box<dyn Error>> {
    let known = client.capabilities()?;
    println!("actions: {}", known.list.len());
    let wanted = ["clip.set_look", "project.frame", "export.video"];
    let (_, answers) = client.availability(Ask {
        place: place.clone(),
        operations: wanted.map(str::to_owned).to_vec(),
        objects: vec![serde_json::from_value(shape.clone())?],
        at: None,
    })?;
    for operation in wanted {
        let ready = answers.get(operation) == Some(&Availability::Ready);
        println!("{operation}: {}", if ready { "ready" } else { "not now" });
    }
    Ok(())
}

/// Первая фигура монтажа и её нынешняя непрозрачность.
fn first_shape(client: &Client, place: &Place) -> Result<Value, Box<dyn Error>> {
    let filter = json!({ "kind": "shape" });
    let mut pages = client.pages("clip.list", filter, place.clone());
    let page = pages.next().ok_or("the editor told nothing")??;
    let shape = page.items[0]["clip"].clone();
    if shape.is_null() {
        return Err("there is no shape in the project".into());
    }
    println!(
        "shape: {shape}, opacity {}",
        opacity(client, place, &shape)?
    );
    Ok(shape)
}

fn opacity(client: &Client, place: &Place, clip: &Value) -> Result<f64, Box<dyn Error>> {
    let input = json!({ "object": clip });
    let mut pages = client.pages("object.get", input, place.clone());
    let page = pages.next().ok_or("the editor told nothing")??;
    let found = page.items["look"]["opacity"].as_f64();
    Ok(found.ok_or("the shape has no opacity")?)
}

/// Правка от прочитанной версии и ожидание рассказа о ней: так программа видит ход общего проекта.
fn dim(client: &Client, place: &Place, shape: &Value) -> Result<(), Box<dyn Error>> {
    let now = client.situation()?;
    // Подписка с прочитанной версии: между чтением и подпиской ничего не потеряется.
    client.subscribe_after(&[Topic::Document], now.event)?;
    let receipt = client
        .edit(place.clone(), now.revision)
        .command(
            "clip.set_look",
            json!({ "clip": shape, "look": { "opacity": DIMMED } }),
        )
        .labelled(LABEL)
        .send()?;
    println!("edited: version {}", receipt.revision);
    loop {
        let news = client.next_news(NEWS_WITHIN)?.ok_or("heard nothing")?;
        if let News::Event(event) = news
            && let EventBody::Edited { label, .. } = &event.body
        {
            println!("heard: “{label}”");
            break;
        }
    }
    println!("opacity now: {}", opacity(client, place, shape)?);
    Ok(())
}

/// Кадр подтверждённой версии. Что на нём, программа называет по точке посередине.
fn show_frame(client: &Client, place: &Place, when: &str) -> Result<(), Box<dyn Error>> {
    let input = json!({ "at": "1s", "within": { "width": 320, "height": 180 } });
    let picture: Picture = client.picture(input, place.clone())?;
    let middle = (picture.height / 2 * picture.width + picture.width / 2) as usize * 4;
    let point = picture.pixels.get(middle..middle + 3);
    let point = point.ok_or("the frame is shorter than its size")?;
    println!(
        "frame {when}: {}x{}, version {}, middle {} {} {}",
        picture.width, picture.height, picture.lease.revision, point[0], point[1], point[2]
    );
    Ok(())
}

/// Отрезок проекта в файл: заказ, ход и готовый файл на диске.
fn export_range(client: &Client, place: &Place, folder: PathBuf) -> Result<(), Box<dyn Error>> {
    let output = folder.join("tour.mp4");
    let range = json!({ "start": "0.5s", "end": "1.5s" });
    let job = client.export(json!({
        "path": output,
        "range": range,
        "variant": place.variant,
    }))?;
    println!("export: ordered");
    let done = client.wait_for_job(job, |job| match job.state {
        JobState::Queued { .. } => println!("export: waiting"),
        JobState::Running { progress } => {
            println!("export: {:.0} %", progress.unwrap_or_default() * 100.0);
        }
        _ => {}
    })?;
    match done.state {
        JobState::Done { .. } => println!("export: done"),
        // Причина названа постоянным именем; пути и слова системы видит только владелец редактора.
        other => return Err(format!("the export did not finish: {other:?}").into()),
    }
    let size = std::fs::metadata(&output)?.len();
    println!("file: {} bytes in {}", size, output.display());
    Ok(())
}
