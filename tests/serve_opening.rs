//! Программа открыла проект и действует дальше, а человек тем временем открыл другой: дело программы не должно лечь в чужой
//! проект. Настоящие процессы и настоящие файлы; та же проверка библиотекой `client` и своими строками по каналу.
//!
//! «Человек» здесь — вторая программа с правом открывать: для службы смена проекта им и окном одна и та же. Он же
//! перезапускает редактор с другим проектом, пока программа переподключается.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Dial as _, Entrance, Error, Local, Settings,
    protocol::{Place, VERSION, VariantId},
};
use serde_json::{Value, json};
use service::*;
use std::{
    fs,
    io::{BufRead as _, BufReader, Write as _},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Столько дают рассказу о смене проекта дойти до библиотеки. Не дойди он, отказ всё равно обязан быть: сама проверка от
/// этого срока не зависит, а вот поломанное правило без него можно не заметить.
const NEWS_ARRIVE: Duration = Duration::from_millis(500);

/// Служба, два файла и двое: программа и человек.
struct Table {
    machine: Machine,
    mine: PathBuf,
    theirs: PathBuf,
    helper: (String, String),
    person: (String, String),
}

impl Table {
    fn new(name: &str) -> Self {
        let machine = Machine::new(name);
        // Пишут только по просьбе: всё, что окажется в чужом файле, записано действием.
        machine.write_settings("autosave = false\n");
        let film = machine.film();
        let [mine, theirs] = ["mine.fcreator", "theirs.fcreator"].map(|name| {
            let path = machine.0.file(name);
            fs::copy(&film, &path).unwrap();
            path
        });
        let folder = machine.0.path().to_str().unwrap().to_owned();
        let options = ["--level", "edit", "--folder", &folder];
        let helper = machine.connector(&options);
        let person = machine.connector(&options);
        Self {
            machine,
            mine,
            theirs,
            helper,
            person,
        }
    }
}

/// Открывает, соглашаясь потерять то, что в проекте есть сейчас.
fn discarding(client: &Client, path: &Path) -> Value {
    let work = client.situation().unwrap().work;
    json!({ "path": path, "unsaved": "discard", "work": work })
}

fn open(client: &Client, path: &Path) {
    let input = discarding(client, path);
    client.act("project.open", input).unwrap();
}

fn reason<T: std::fmt::Debug>(answer: Result<T, Error>) -> String {
    let error = answer.expect_err("должны отказать");
    error.reason().unwrap_or_default().to_owned()
}

/// Человек открывает свой проект и успевает его поправить, не сохраняя.
fn person_takes_over(person: &Client, theirs: &Path) {
    // Он смотрит на то, что открыто сейчас, и только потом меняет.
    person.situation().unwrap();
    open(person, theirs);
    mark(person, "7s").unwrap();
    std::thread::sleep(NEWS_ARRIVE);
}

#[test]
fn the_library_does_not_act_on_a_project_the_program_never_saw() {
    let table = Table::new("serve-opening-library");
    let service = table.machine.serve(None);
    let client = service.connect(&table.helper).unwrap();
    let person = service.connect(&table.person).unwrap();

    // Обычное «открыл и сохранил» проходит сразу.
    open(&client, &table.mine);
    client.act("project.save", json!({})).unwrap();
    open(&client, &table.mine);
    let read = client.situation().unwrap().revision;
    let before = fs::read(&table.theirs).unwrap();
    person_takes_over(&person, &table.theirs);

    assert_eq!(
        reason(client.act("project.save", json!({}))),
        "project.replaced"
    );
    let edit = client.edit(Place::root(VariantId(1)), read);
    let edit = edit.command("marker.add", json!({ "at": "9s" }));
    assert_eq!(reason(edit.send()), "project.replaced");
    assert_eq!(fs::read(&table.theirs).unwrap(), before, "чужой файл цел");
    // Прочитав положение, программа знает о новом проекте и решает заново.
    client.situation().unwrap();
    client.act("project.save", json!({})).unwrap();
    assert_eq!(markers_in(&table.theirs), 1, "в нём только метка человека");
    drop((client, person));
    assert!(service.stop().status.success());
}

/// Программа решила выбросить несохранённое, увидев один проект, а пока решала, открыли другой, и её же соседний поток это уже
/// прочёл. Решение было о прежнем: чужую несохранённую работу оно не выбрасывает.
#[test]
fn a_decision_to_discard_belongs_to_the_project_it_was_made_about() {
    let table = Table::new("serve-opening-discard");
    let service = table.machine.serve(None);
    let client = service.connect(&table.helper).unwrap();
    let person = service.connect(&table.person).unwrap();

    open(&client, &table.mine);
    mark(&client, "3s").unwrap();
    let decided_at = client.situation().unwrap().event;
    let input = discarding(&client, &table.mine);
    person_takes_over(&person, &table.theirs);
    let theirs = person.situation().unwrap();
    // Соседний поток той же программы читает положение: библиотека считает новый проект увиденным.
    client.situation().unwrap();

    let late = client.act_seeing(decided_at, "project.open", input);
    assert_eq!(reason(late), "project.replaced");
    let now = person.situation().unwrap();
    assert_eq!(
        (now.project, now.revision),
        (theirs.project, theirs.revision),
        "работа человека на месте"
    );
    // Решив заново, по увиденному теперь, программа открывает своё.
    let seen = client.situation().unwrap().event;
    let input = discarding(&client, &table.mine);
    client.act_seeing(seen, "project.open", input).unwrap();
    drop((client, person));
    assert!(service.stop().status.success());
}

/// Своя программа у канала: говорит строками, без библиотеки.
struct Raw {
    socket: BufReader<UnixStream>,
    asked: u64,
}

impl Raw {
    fn come(address: &Path, (connector, secret): &(String, String)) -> Self {
        let socket = UnixStream::connect(address).unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut raw = Self {
            socket: BufReader::new(socket),
            asked: 0,
        };
        raw.say(&json!({ "type": "knock", "connector": connector, "secret": secret }));
        raw.say(&json!({ "type": "hello", "version": VERSION, "name": "By hand" }));
        assert_eq!(raw.hear()["type"], "welcome");
        raw
    }

    fn say(&mut self, message: &Value) {
        writeln!(self.socket.get_mut(), "{message}").unwrap();
    }

    fn hear(&mut self) -> Value {
        let mut line = String::new();
        self.socket.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// Ответ на эту просьбу; новости между ними пропускают: эта программа их не слушает.
    fn ask(&mut self, mut request: Value) -> Value {
        self.asked += 1;
        request["type"] = json!("request");
        request["id"] = json!(self.asked);
        self.say(&request);
        loop {
            let answer = self.hear();
            if answer["id"] == self.asked {
                return answer;
            }
        }
    }

    fn act(&mut self, action: &str, seen: &Value, input: Value) -> Value {
        let operation = format!("by-hand-{}", self.asked);
        self.ask(json!({
            "do": "act", "operation": operation, "seen": seen, "action": action, "input": input,
        }))
    }
}

/// Без библиотеки в `seen` годится то самое число, что пришло в ответе на `project.open`: с ним сохранить можно сразу, а
/// после чужой смены проекта — уже нет.
#[test]
fn the_answer_to_open_names_its_own_event() {
    let table = Table::new("serve-opening-raw");
    let service = table.machine.serve(None);
    let person = service.connect(&table.person).unwrap();
    let mut raw = Raw::come(&service.address, &table.helper);
    let situation = raw.ask(json!({ "do": "situation" }))["situation"].clone();
    let seen = situation["event"].clone();

    let work = situation["work"].clone();
    let input = json!({ "path": table.mine, "unsaved": "discard", "work": work });
    let opened = raw.act("project.open", &seen, input);
    let event = opened["output"]["event"].clone();
    assert!(event.is_u64(), "{opened}");
    let project = opened["output"]["project"].clone();
    let now = raw.ask(json!({ "do": "situation" }))["situation"].clone();
    assert_eq!(now["project"], project, "{opened}");
    let saved = raw.act("project.save", &event, json!({}));
    assert_eq!(saved["type"], "done", "{saved}");

    let before = fs::read(&table.theirs).unwrap();
    person_takes_over(&person, &table.theirs);
    let refused = raw.act("project.save", &event, json!({}));
    assert_eq!(
        refused["refusal"]["reason"], "project.replaced",
        "{refused}"
    );
    assert_eq!(fs::read(&table.theirs).unwrap(), before, "чужой файл цел");
    drop((raw, person));
    assert!(service.stop().status.success());
}

/// Программа, которая после обрыва возвращается сама. Где служба, ей говорят заново: у каждого запуска свой адрес.
struct Staying {
    client: Client,
    address: Arc<Mutex<PathBuf>>,
}

impl Staying {
    fn connect(service: &Service, (connector, secret): &(String, String)) -> Self {
        let address = Arc::new(Mutex::new(service.address.clone()));
        let found = Arc::clone(&address);
        let dial = move || Local::at(found.lock().unwrap().clone()).dial();
        let entrance = Entrance::knock(connector, secret).unwrap();
        let settings = Settings {
            reconnect_for: PATIENCE,
            ..settings()
        };
        let client = Client::connect(dial, entrance, settings).unwrap();
        Self { client, address }
    }

    /// Просит службу закончить, запускает другую с этим проектом и ждёт, пока программа вернётся.
    fn restart(&self, machine: &Machine, service: Service, project: &Path) -> Service {
        self.return_to(machine, project, || {
            assert!(service.stop().status.success());
        })
    }

    /// То же, но служба убита на месте: несохранённое пропадает.
    fn restart_killed(&self, machine: &Machine, service: Service, project: &Path) -> Service {
        self.return_to(machine, project, || service.kill())
    }

    fn return_to(&self, machine: &Machine, project: &Path, end: impl FnOnce()) -> Service {
        let former = self.client.welcome().session;
        end();
        let service = machine.serve(Some(project));
        self.address.lock().unwrap().clone_from(&service.address);
        wait("программа вернулась", || {
            self.client.welcome().session != former
        });
        service
    }
}

/// С прежним проектом после перезапуска программа работает дальше. С другим — ничего не делает, пока не прочтёт, что
/// открыто; а тому, кто говорит своими словами и помнит номер прошлого запуска, отказывает само ядро.
#[test]
fn after_a_restart_with_another_project_nothing_is_done_unseen() {
    let table = Table::new("serve-restart");
    let (machine, mine, theirs) = (&table.machine, &table.mine, &table.theirs);
    let service = machine.serve(Some(mine));
    let staying = Staying::connect(&service, &table.helper);
    let client = &staying.client;
    // Записанный файл помнит, что это за проект: после перезапуска он тот же.
    client.act("project.save", json!({})).unwrap();
    let mut raw = Raw::come(&service.address, &table.helper);
    let seen_before = raw.ask(json!({ "do": "situation" }))["situation"]["event"].clone();

    let service = staying.restart(machine, service, mine);
    client.act("project.save", json!({})).unwrap();
    let read = client.situation().unwrap().revision;

    let service = staying.restart(machine, service, theirs);
    let before = fs::read(theirs).unwrap();
    assert_eq!(
        reason(client.act("project.save", json!({}))),
        "project.replaced"
    );
    let edit = client.edit(Place::root(VariantId(1)), read);
    let edit = edit.command("marker.add", json!({ "at": "9s" }));
    assert_eq!(reason(edit.send()), "project.replaced");
    let mut raw = Raw::come(&service.address, &table.helper);
    // Номер прошлого запуска мог оказаться и больше всех нынешних, поэтому причина одна из двух. Ноль — заведомо не отсюда.
    let refused = raw.act("project.save", &seen_before, json!({}));
    let why = &refused["refusal"]["reason"];
    assert!(
        why == "project.replaced" || why == "event.unknown",
        "{refused}"
    );
    let refused = raw.act("project.save", &json!(0), json!({}));
    assert_eq!(
        refused["refusal"]["reason"], "project.replaced",
        "{refused}"
    );
    assert_eq!(fs::read(theirs).unwrap(), before, "чужой файл цел");

    client.situation().unwrap();
    client.act("project.save", json!({})).unwrap();
    drop((raw, staying));
    assert!(service.stop().status.success());
}

fn old_edit(expected: &Value) -> Value {
    json!({
        "do": "edit", "operation": "old-edit", "place": { "variant": 1 }, "expected": expected,
        "commands": [{ "op": "marker.add", "input": { "at": "9s" } }],
    })
}

/// Редактор убили с несохранённой работой и подняли с тем же файлом. Правка, задуманная по прежней версии, ни на что не
/// ложится, даже когда в новом запуске вышло столько же правок; прочитавшая положение дел программа правит дальше.
#[test]
fn an_edit_for_a_revision_of_a_former_run_is_refused() {
    let table = Table::new("serve-revision");
    let (machine, mine) = (&table.machine, &table.mine);
    machine.write_settings("[project]\nautosave = false\n");
    let service = machine.serve(Some(mine));
    let staying = Staying::connect(&service, &table.helper);
    let client = &staying.client;
    client.act("project.save", json!({})).unwrap();
    let saved = fs::read(mine).unwrap();
    mark(client, "1s").unwrap();
    let read = client.situation().unwrap().revision;

    let service = staying.restart_killed(machine, service, mine);
    assert_eq!(fs::read(mine).unwrap(), saved, "убитая ничего не записала");
    // Номер версии живёт только в запуске: файл того же проекта остаётся тем же байт в байт.
    client.situation().unwrap();
    client.act("project.save", json!({})).unwrap();
    assert_eq!(fs::read(mine).unwrap(), saved);
    // Другой правит, и в новом запуске выходит столько же версий, сколько в прежнем.
    let person = service.connect(&table.person).unwrap();
    mark(&person, "3s").unwrap();
    let before = person.situation().unwrap().revision;

    let stale = client.edit(Place::root(VariantId(1)), read);
    let stale = stale.command("marker.add", json!({ "at": "9s" }));
    assert_eq!(reason(stale.send()), "revision.unknown");
    let mut raw = Raw::come(&service.address, &table.helper);
    let refused = raw.ask(old_edit(&json!(read.0)));
    assert_eq!(
        refused["refusal"]["reason"], "revision.unknown",
        "{refused}"
    );
    assert_eq!(person.situation().unwrap().revision, before, "документ цел");

    mark(client, "9s").unwrap();
    drop((raw, person, staying));
    assert!(service.stop().status.success());
}

/// «Сохранить как» меняет личность открытого проекта. Редактор, поднятый потом с исходным файлом, открыл уже другой проект:
/// пока программа этого не прочла, она ничего не делает — записал ли копию другой её поток или человек в окне.
#[test]
fn a_project_saved_as_a_copy_is_not_taken_for_its_original() {
    let table = Table::new("serve-renamed");
    let (machine, mine) = (&table.machine, &table.mine);
    let [first, second] = ["first.fcreator", "second.fcreator"].map(|name| machine.0.file(name));
    let service = machine.serve(Some(mine));
    let staying = Staying::connect(&service, &table.helper);
    let client = &staying.client;
    // Записанный файл помнит, что это за проект.
    client.act("project.save", json!({})).unwrap();
    std::thread::scope(|scope| {
        let copying = scope.spawn(|| client.act("project.save_as", json!({ "path": first })));
        copying.join().unwrap().unwrap();
    });

    // С копией, под новой личностью, программа работает дальше.
    let service = staying.restart(machine, service, &first);
    client.act("project.save", json!({})).unwrap();
    // А исходный файл для неё теперь чужой.
    let service = staying.restart(machine, service, mine);
    let before = fs::read(mine).unwrap();
    assert_eq!(
        reason(client.act("project.save", json!({}))),
        "project.replaced"
    );
    assert_eq!(fs::read(mine).unwrap(), before, "исходный файл цел");

    // То же, когда копию записал человек: программа знает об этом из события.
    client.situation().unwrap();
    let person = service.connect(&table.person).unwrap();
    person.situation().unwrap();
    person
        .act("project.save_as", json!({ "path": second }))
        .unwrap();
    // Событие идёт следом за ответом на первую из этих просьб, поэтому ко второму ответу оно уже у библиотеки.
    client.capabilities().unwrap();
    client.capabilities().unwrap();
    drop(person);
    let service = staying.restart(machine, service, mine);
    assert_eq!(
        reason(client.act("project.save", json!({}))),
        "project.replaced"
    );
    drop(staying);
    assert!(service.stop().status.success());
}

/// Программа расстаётся с проектом, не теряя его: записывает сама или откладывает копией. Служба — настоящий процесс, файлы тоже.
#[test]
fn a_program_parts_with_the_work_without_losing_it() {
    let table = Table::new("serve-opening-parting");
    let service = table.machine.serve(None);
    let client = service.connect(&table.helper).unwrap();
    open(&client, &table.mine);
    mark(&client, "1s").unwrap();
    let to_theirs = |unsaved: &str| json!({ "path": table.theirs, "unsaved": unsaved });
    client.act("project.open", to_theirs("save")).unwrap();
    assert_eq!(markers_in(&table.mine), 1, "записано перед сменой");
    assert_eq!(copies_of(&table.machine), [] as [PathBuf; 0]);

    mark(&client, "2s").unwrap();
    let back = json!({ "path": table.mine, "unsaved": "keep_copy" });
    let opened = client.act("project.open", back).unwrap();
    assert_eq!(markers_in(&table.theirs), 0, "своего файла не трогали");
    let copies = copies_of(&table.machine);
    assert_eq!(json!(copies), json!([opened["kept_copy"]]));
    assert_eq!(markers_in(&copies[0]), 1);
    // И дальше проектом пользуются как обычно.
    client.act("project.save", json!({})).unwrap();
    drop(client);
    assert!(service.stop().status.success());
}

/// Служба ушла, не зная, куда записать работу. Следующая открывает её по просьбе программы, а получив место, копию за собой убирает.
#[test]
fn work_left_by_one_service_is_opened_in_the_next() {
    let table = Table::new("serve-opening-left-over");
    let service = table.machine.serve(None);
    let client = service.connect(&table.helper).unwrap();
    mark(&client, "1s").unwrap();
    drop(client);
    service.stop();
    assert_eq!(copies_of(&table.machine).len(), 1);

    let service = table.machine.serve(Some(&table.mine));
    let client = service.connect(&table.helper).unwrap();
    let newest = json!({ "copy": "newest" });
    client.act("project.open", newest.clone()).unwrap();
    let nameless = client.act("project.save", json!({}));
    assert_eq!(reason(nameless), "project.not_named");
    let saved = table.machine.0.file("saved.fcreator");
    let input = json!({ "path": saved });
    client.act("project.save_as", input).unwrap();
    assert_eq!(markers_in(&saved), 1);
    assert_eq!(copies_of(&table.machine), [] as [PathBuf; 0]);
    assert_eq!(
        reason(client.act("project.open", newest)),
        "project.no_kept_copy"
    );
    drop(client);
    assert!(service.stop().status.success());
}
