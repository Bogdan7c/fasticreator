//! Одна дорога со своей копией проекта. Всё, что о ней известно, она рассказала сама: своему клиенту и своему файлу.
use super::super::{
    numbers::{Numbers, Requests, Senders},
    process::{PATIENCE, Served, connector},
    speaker::{Direct, Speaker},
    stand::{Bare, bare_kernel_at, direct},
    without_marks,
};
use super::beside::{film_of, first_identity};
use crate::{
    model::project::Project, serve::Headless, test_support::TempDir, workspace::WorkspaceStore,
};
use client::{Client, Entrance, Local, News, Settings};
use media_engine::recording::sign_of;
use protocol::{
    ClientId, EventBody, EventNumber, Page, Place, Read, Refusal, Request, Right, ServerMessage,
    Subscribe, Topic, VariantId,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Instant,
};

/// О чём слушают. Доля работ и кадры сюда не входят: сколько раз о них скажут, решают часы.
const TOPICS: [Topic; 4] = [
    Topic::Document,
    Topic::Clients,
    Topic::Settings,
    Topic::Shelves,
];
/// Сколько свежих записей истории сверяют на каждом шаге: сделанная, отменённая и соседние. Всю историю сверяют в конце.
const FRESH: u32 = 4;
/// Здесь лежит проект дороги и всё, что она пишет по просьбам.
const OUT: &str = "out";
pub(super) const FILM: &str = "film.fcreator";
/// Каждый шаг кончается записью проекта: рассказ о ней приходит последним.
const LAST: &str = "project.save";
/// Об этом рассказывает чужой поток, и среди остальных новостей место у них случайное.
const LATE: [&str; 2] = ["settings_changed", "shelf_changed"];
/// Под этим именем в файле стоит тот, кто просил: коннекторы у дорог зовутся по-своему.
const AUTHOR: &str = "программа";

/// Права сверх правки монтажа: у службы рядом и у прямого вызова есть и инженерное, иначе прогонов и чистки кеша не сверить.
const MORE: [Right; 11] = [
    Right::CompileShaders,
    Right::ReadSettings,
    Right::ChangeSettings,
    Right::ChangeShelves,
    Right::Export,
    Right::Network,
    Right::ReadDeep,
    Right::ReadFiles,
    Right::WriteFiles,
    // Без него не тронуть и записей голоса, которые уже лежат на диске.
    Right::Microphone,
    Right::Engineering,
];
/// Те же права ключами, которыми их даёт человек, когда заводит коннектор. Инженерного среди них нет: ключа для него не бывает. Папка названа любая.
const KEYS: [&str; 8] = [
    "--own-effects",
    "--change-settings",
    "--change-shelves",
    "--export",
    "--network",
    "--diagnostics",
    "--folder",
    "/",
];

/// О чём просят: второе — папка дороги.
pub(super) type Asks<'a> = dyn Fn(&mut dyn Speaker, &Path) -> Result<Value, Refusal> + 'a;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    /// Прямой вызов: ни канала, ни библиотеки клиента.
    Kernel,
    /// Служба в этом же процессе, за настоящим каналом.
    Service,
    /// Служба отдельной программой, за тем же каналом.
    Process,
}

pub(super) const ROUTES: [Route; 3] = [Route::Kernel, Route::Service, Route::Process];

/// Кто исполняет просьбы. Второе в каждой паре держит его живым.
enum Doer {
    Kernel(Direct, #[expect(dead_code)] Box<Bare>),
    Service(Client, #[expect(dead_code)] Box<Headless>),
    Process(Client, #[expect(dead_code)] Served),
}

pub(super) struct Road {
    doer: Doer,
    file: PathBuf,
    /// Имя, под которым дорогу знает ядро.
    author: String,
    client: ClientId,
    requests: Requests,
    /// Файл проекта, личные папки дороги и всё, что она пишет.
    folder: TempDir,
}

/// Что осталось после одного шага. Свои у каждой дороги номера уже переведены.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Traces {
    /// Ответ или отказ целиком.
    pub(super) told: Value,
    pub(super) events: Vec<Value>,
    pub(super) history: Value,
    /// Файл проекта, как он лёг на диск.
    pub(super) file: String,
}

impl Traces {
    /// Отказ, если шаг кончился им.
    pub(super) fn refused(&self) -> Option<&Value> {
        self.told.get("refused")
    }
}

/// Сама программа пишет в файл раз в полминуты, и просьба сохранить, пришедшая в этот самый миг, получает `file.busy`. Дорог это не касается: идут они шаг в шаг, а её запись — по
/// часам.
fn saves_only_when_asked(home: &Path) {
    let folder = home.join("config/fasticreator");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("workspace.toml");
    std::fs::write(&file, "version = 2\nautosave = false\n").unwrap();
    // Незнакомый ключ отвергает весь файл, и служба молча живёт по умолчаниям: так запись по часам уже возвращалась.
    let read = WorkspaceStore::at(file).load();
    assert!(!read.contents.settings.autosave, "{read:?}");
}

/// В примету входит сам файл, а он у каждой дороги свой: сравнивать приметы между собой нечего. Зато каждая обязана быть приметой того файла, о котором ответ, и проверяют здесь это.
fn name_the_sign(answer: &mut serde_json::Map<String, Value>) {
    let file = answer
        .get("file")
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let Some(file) = file.filter(|file| file.exists()) else {
        return;
    };
    let Some(sign) = answer.get_mut("sign") else {
        return;
    };
    if *sign == json!(sign_of(&file)) {
        *sign = json!("примета этого файла");
    }
}

impl Road {
    pub(super) fn open(route: Route, film: &[u8]) -> Self {
        let folder = TempDir::new("road");
        let file = folder.file(OUT).join(FILM);
        std::fs::create_dir(folder.file(OUT)).unwrap();
        std::fs::write(&file, film).unwrap();
        let (doer, author) = match route {
            Route::Kernel => {
                let (host, bare) = bare_kernel_at(&file, &folder.file("shelves"));
                let name = "driver";
                let driver = direct(&host, name);
                (Doer::Kernel(driver, Box::new(bare)), name.to_owned())
            }
            Route::Service => {
                let service = Headless::open(&file, &folder.file("shelves"), &MORE);
                let client = joined(&service.address, &service.connector, &service.secret);
                let name = service.connector.clone();
                (Doer::Service(client, Box::new(service)), name)
            }
            Route::Process => {
                let home = folder.path();
                saves_only_when_asked(home);
                let (name, secret) = connector(home, &KEYS);
                let (served, address) = Served::start(home, &file);
                let client = joined(&address, &name, &secret);
                (Doer::Process(client, served), name)
            }
        };
        let mut road = Self {
            doer,
            file,
            author,
            client: ClientId(0),
            requests: Requests {
                prefixes: Vec::new(),
                after: None,
            },
            folder,
        };
        road.introduce_itself();
        road
    }

    /// Одна дорога с этим проектом.
    pub(super) fn beside(route: Route, project: &Project) -> Self {
        Self::open(route, &film_of(project))
    }

    /// Всё, что ей предлагают: описания возможностей и словарь причин.
    pub(super) fn offers(&mut self) -> Value {
        match &mut self.doer {
            Doer::Kernel(driver, _) => match driver.ask(Request::Capabilities) {
                Ok(ServerMessage::Capabilities { list, reasons, .. }) => {
                    json!({ "list": list, "reasons": reasons })
                }
                other => panic!("ждали описание возможностей: {other:?}"),
            },
            Doer::Service(client, _) | Doer::Process(client, _) => {
                let told = client.capabilities().unwrap();
                json!({ "list": told.list, "reasons": told.reasons })
            }
        }
    }

    /// Узнаёт, кем её зовут и как называются её операции, и начинает слушать.
    fn introduce_itself(&mut self) {
        let (client, prefix) = match &mut self.doer {
            Doer::Kernel(driver, _) => {
                let subscribe = Subscribe {
                    topics: TOPICS.to_vec(),
                    after: None,
                };
                let begun = driver.ask(Request::Subscribe(subscribe)).unwrap();
                assert!(
                    matches!(begun, ServerMessage::Subscribed { .. }),
                    "{begun:?}"
                );
                (driver.parts().1.client(), "stand-".to_owned())
            }
            Doer::Service(client, _) | Doer::Process(client, _) => {
                let place = Place::root(VariantId::MAIN);
                let revision = client.situation().unwrap().revision;
                // Примерка ничего не меняет, а в ответе — имя операции.
                let tried = client
                    .edit(place, revision)
                    .command("marker.add", json!({ "at": "1s" }));
                let tried = tried.try_on().unwrap();
                let (launch, _) = tried.operation.as_str().rsplit_once('-').unwrap();
                client.subscribe(&TOPICS).unwrap();
                (client.id(), format!("{launch}-"))
            }
        };
        self.client = client;
        self.requests.prefixes = vec![prefix];
    }

    /// Дальше проект живёт в этом файле её папки.
    pub(super) fn moves_to(&mut self, name: &str) {
        self.file = self.out().join(name);
    }

    /// `what` получает папку дороги: туда и пишут. `awaited` — новости, без которых шаг не кончен: о настройках и полках рассказывают чужие потоки, и приходит это чуть позже перемены.
    pub(super) fn step(&mut self, what: &Asks<'_>, awaited: &[&str]) -> Traces {
        let base = self.speak(|speaker| speaker.revision(VariantId::MAIN));
        let folder = self.out();
        let told = self.speak(|speaker| what(speaker, &folder));
        let saved = self.speak(|speaker| speaker.does(LAST, json!({})));
        let saved = saved.unwrap_or_else(|refusal| panic!("проект не записан: {refusal:?}"));
        let saved = EventNumber(saved["event"].as_u64().unwrap());
        let mut told = match told {
            Ok(done) => json!({ "done": done }),
            Err(refusal) => json!({ "refused": refusal }),
        };
        let mut events = self.events_of_the_step(saved, awaited);
        let mut history = self.page("history.list", FRESH);
        let mut numbers = Numbers::of(Senders {
            actor: self.client,
            watcher: self.client,
            requests: self.requests.clone(),
            base,
        });
        numbers.translate(&mut told);
        events.iter_mut().for_each(|event| numbers.translate(event));
        numbers.translate(&mut history);
        self.unname(&mut told);
        self.unname(&mut history);
        Traces {
            told,
            events,
            history,
            file: self.written(),
        }
    }

    /// Папка и имя у каждой дороги свои, и в ответах вместо них стоят слова. Примета записи голоса — тоже: [`name_the_sign`].
    fn unname(&self, told: &mut Value) {
        match told {
            Value::String(text) if *text == self.author => AUTHOR.clone_into(text),
            Value::String(text) => {
                *text = text.replace(self.folder.path().to_str().unwrap(), "папка");
            }
            Value::Array(items) => {
                for item in items {
                    self.unname(item);
                }
            }
            Value::Object(fields) => {
                name_the_sign(fields);
                for value in fields.values_mut() {
                    self.unname(value);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }

    /// Папка, куда дорога пишет то, о чём просили.
    fn out(&self) -> PathBuf {
        self.folder.file(OUT)
    }

    /// Всё, что дорога написала сама: имена и содержимое. Проекты сверяют отдельно.
    pub(super) fn wrote(&self) -> BTreeMap<String, String> {
        let (mut folders, mut wrote) = (vec![self.out()], BTreeMap::new());
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_none_or(|kind| kind != "fcreator") {
                    let name = path.strip_prefix(self.out()).unwrap();
                    let bytes = std::fs::read(&path).unwrap();
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    wrote.insert(name.display().to_string(), text);
                }
            }
        }
        wrote
    }

    /// Файл проекта. Кто завёл ветку, у каждой дороги записано её именем, отметки работы у неё свои, а личность, которую дают копии и новому проекту, случайна.
    pub(super) fn written(&self) -> String {
        let text = without_marks(&std::fs::read_to_string(&self.file).unwrap());
        let own = format!("\"made_by\": \"{}\"", self.author);
        let text = text.replace(&own, &format!("\"made_by\": \"{AUTHOR}\""));
        let file: Value = serde_json::from_str(&text).unwrap();
        let identity = file["identity"]["id"].as_str().unwrap();
        if identity == first_identity().id.to_string() {
            text
        } else {
            text.replace(identity, "новая личность")
        }
    }

    /// Первые `most` строк списка.
    pub(super) fn page(&mut self, query: &str, most: u32) -> Value {
        let read = Read {
            query: query.to_owned(),
            input: json!({}),
            place: Place::root(VariantId::MAIN),
            state: Default::default(),
            at: None,
            page: Some(Page { most, after: None }),
        };
        match &mut self.doer {
            Doer::Kernel(driver, _) => match driver.ask(Request::Read(read)) {
                Ok(ServerMessage::Page { page, .. }) => page.items,
                other => panic!("ждали страницу {query}: {other:?}"),
            },
            Doer::Service(client, _) | Doer::Process(client, _) => client.read(read).unwrap().items,
        }
    }

    fn speak<Told>(&mut self, how: impl FnOnce(&mut dyn Speaker) -> Told) -> Told {
        match &mut self.doer {
            Doer::Kernel(driver, _) => how(driver),
            Doer::Service(client, _) | Doer::Process(client, _) => how(&mut &*client),
        }
    }

    /// Всё, что рассказано о шаге. Номера у событий свои, и сверяют порядок, а не их. `saved` — событие, к которому проект записан: раньше него могла быть и своя запись самого шага.
    fn events_of_the_step(&mut self, saved: EventNumber, awaited: &[&str]) -> Vec<Value> {
        let until = Instant::now() + PATIENCE;
        let (mut told, mut late) = (Vec::new(), Vec::new());
        let mut is_over = false;
        while !is_over || awaited.iter().any(|kind| !is_told(&late, kind)) {
            assert!(
                Instant::now() < until,
                "конца шага не дождались: {told:?} {late:?}"
            );
            for news in self.news() {
                let event = match news {
                    News::Event(event) => event,
                    // Открыли другой проект: прежнее надо перечитать. Личности проектов у дорог свои.
                    News::Gap(gap) => {
                        told.push(json!({ "gap": gap.topics }));
                        continue;
                    }
                    other => panic!("ждали события: {other:?}"),
                };
                is_over |= event.number > saved
                    && matches!(&event.body, EventBody::Acted { action, .. } if action == LAST);
                let mut event = serde_json::to_value(event).unwrap();
                event.as_object_mut().unwrap().remove("number");
                let is_late = LATE.iter().any(|kind| event["event"] == *kind);
                if is_late { &mut late } else { &mut told }.push(event);
            }
        }
        told.extend(late);
        told
    }

    fn news(&mut self) -> Vec<News> {
        match &mut self.doer {
            Doer::Kernel(driver, _) => {
                let (session, link) = driver.parts();
                let batch = session.read_events(link, usize::MAX).unwrap();
                let events = batch.events.iter();
                let events = events.map(|event| News::Event(protocol::Event::clone(event)));
                batch.gap.map(News::Gap).into_iter().chain(events).collect()
            }
            Doer::Service(client, _) | Doer::Process(client, _) => {
                let news = client.next_news(PATIENCE).unwrap();
                vec![news.expect("события не дождались")]
            }
        }
    }
}

fn is_told(events: &[Value], kind: &str) -> bool {
    events.iter().any(|event| event["event"] == kind)
}

fn joined(address: impl AsRef<Path>, connector: &str, secret: &str) -> Client {
    let settings = Settings {
        answer_within: PATIENCE,
        ..Settings::named("Helper").unwrap()
    };
    let entrance = Entrance::knock(connector, secret).unwrap();
    Client::connect(Local::at(address.as_ref()), entrance, settings).unwrap()
}
