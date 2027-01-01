//! Служба без окна — настоящим отдельным процессом: чужая программа работает с ней по локальному каналу и через stdin, а
//! работа переживает SIGTERM, закрытый stdin и обрыв посреди правки.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Entrance, Error, Launch, News,
    protocol::{
        EventBody, Place, Right, Topic, VERSION, VariantId,
        window::{PlayerPlay, PointTarget},
    },
};
use document::project_file::load_document;
use serde_json::{Value, json};
use service::*;
use std::{
    io::{BufRead as _, BufReader, PipeReader, Read as _, Write as _},
    path::Path,
    process::Stdio,
    sync::Mutex,
};

/// Две программы правят один проект рядом: каждая слышит другую и отменяет только своё.
#[test]
fn two_programs_work_on_one_project_and_the_file_keeps_it() {
    let machine = Machine::new("serve-two");
    let film = machine.film();
    let before = markers_in(&film);
    let one = machine.connector(&["--level", "edit"]);
    let two = machine.connector(&["--level", "edit"]);
    let service = machine.serve(Some(&film));
    let (ann, bob) = (
        service.connect(&one).unwrap(),
        service.connect(&two).unwrap(),
    );
    bob.subscribe(&[Topic::Document]).unwrap();
    let done = mark(&ann, "1s").unwrap();
    let heard = loop {
        let news = bob.next_news(PATIENCE).unwrap();
        let Some(News::Event(event)) = news else {
            panic!("ждали события: {news:?}");
        };
        if let EventBody::Edited { revision, .. } = event.body {
            break (event.client, revision);
        }
    };
    assert_eq!(heard, (Some(ann.id()), done.revision));
    mark(&bob, "2s").unwrap();
    let revision = ann.situation().unwrap().revision;
    ann.undo(VariantId(1), revision).unwrap();
    bob.act("project.save", json!({})).unwrap();
    assert_eq!(
        markers_in(&film),
        before + 1,
        "осталась метка второй программы"
    );

    // Видеокарты на этой машине нет: правкам это не мешает, а о кадре сказано причиной.
    let main = Place::root(VariantId(1));
    let frame = ann.picture(json!({ "at": "0s" }), main).unwrap_err();
    assert_eq!(frame.reason(), Some("card.not_opened"), "{frame}");

    // То, чего нет в файле, служба запишет сама, когда её попросят закончить.
    mark(&ann, "3s").unwrap();
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(markers_in(&film), before + 2);
}

/// Работа, для которой файла так и не назвали, тоже не пропадает, и служба говорит, где она.
#[test]
fn unnamed_work_is_kept_aside() {
    let machine = Machine::on_disk("serve-unnamed");
    let helper = machine.connector(&["--level", "edit"]);
    // Без единой правки записывать нечего.
    let output = machine.serve(None).stop();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let save = client.act("project.save", json!({})).unwrap_err();
    assert_eq!(save.reason(), Some("project.not_named"));
    mark(&client, "1s").unwrap();
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    let kept = said.trim().rsplit(" in ").next().unwrap();
    load_document(Path::new(kept)).unwrap();
    assert!(Path::new(kept).starts_with(machine.0.path()));
}

/// Программа запустила службу сама и говорит с ней через stdin и stdout: секрета не нужно, прав столько, сколько она
/// назвала при запуске, а закрытый stdin кончает службу и сохраняет проект.
#[test]
fn a_program_that_started_the_service_talks_through_its_streams() {
    let machine = Machine::new("serve-stdin");
    machine.write_settings("autosave = false\n");
    let film = machine.film();
    let before = markers_in(&film);
    // Служба кончилась — кончился и её stderr: так видно, что процесса больше нет.
    let launch = |level: &'static str| {
        let (home, film) = (machine.0.path().to_owned(), film.clone());
        let (said, says) = std::io::pipe().unwrap();
        let says = Mutex::new(Some(says));
        let launch = Launch::new(move || {
            let mut command = command_at(&home);
            command.arg("--serve").arg(&film);
            command.args(["--stdin", "--level", level]);
            command.stderr(says.lock().unwrap().take().unwrap());
            command
        });
        let client = Client::connect(launch, Entrance::Vouched, settings()).unwrap();
        (client, said)
    };
    let ends_quietly = |(client, mut said): (Client, PipeReader)| {
        client.close();
        let mut words = String::new();
        said.read_to_string(&mut words).unwrap();
        assert_eq!(words, "");
    };
    let started = launch("edit");
    mark(&started.0, "1s").unwrap();
    assert_eq!(markers_in(&film), before, "в файле правки ещё нет");
    ends_quietly(started);
    assert_eq!(markers_in(&film), before + 1);
    let started = launch("watch");
    let refused = mark(&started.0, "2s").unwrap_err();
    let missing = refused.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::EditDirectly));
    ends_quietly(started);
}

/// Так зовут службу из сценария оболочки: узнали версию, прислали все правки разом и закрыли stdin. Ответы приходят все,
/// проект сохранён, процесса больше нет — автосохранение здесь ни при чём, оно выключено.
#[test]
fn a_closed_stdin_ends_the_service_after_the_last_answer() {
    let machine = Machine::new("serve-pipe");
    machine.write_settings("autosave = false\n");
    let film = machine.film();
    let before = markers_in(&film);
    let mut command = machine.command();
    command.arg("--serve").arg(&film).arg("--stdin");
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut program = command.stderr(Stdio::piped()).spawn().unwrap();
    let mut stdin = program.stdin.take().unwrap();
    let hello = json!({ "type": "hello", "version": VERSION, "name": "Shell" });
    let situation = json!({ "type": "request", "id": 0, "do": "situation" });
    writeln!(stdin, "{hello}\n{situation}").unwrap();
    // Пока правки не посланы, в трубе только эти два ответа: лишнего этот читатель не заберёт.
    let mut first = BufReader::new(program.stdout.as_mut().unwrap()).lines();
    assert!(first.next().unwrap().unwrap().contains("welcome"));
    let now: Value = serde_json::from_str(&first.next().unwrap().unwrap()).unwrap();
    // Все три правки решены по одной версии: друг другу они не мешают.
    let revision = &now["situation"]["revision"];
    for id in 1..=3 {
        let line = json!({
            "type": "request", "id": id, "do": "edit", "operation": format!("line-{id}"),
            "place": { "variant": 1 }, "expected": revision,
            "commands": [{ "op": "marker.add", "input": { "at": format!("{id}s") } }],
        });
        writeln!(stdin, "{line}").unwrap();
    }
    drop(stdin);
    let output = ended(program);
    assert!(output.status.success(), "{output:?}");
    let answers = String::from_utf8(output.stdout).unwrap();
    assert_eq!(answers.lines().count(), 3, "{answers}");
    assert_eq!(answers.matches("\"receipt\"").count(), 6, "{answers}");
    assert_eq!(markers_in(&film), before + 3);
}

/// Служба ждёт следующей просьбы из stdin, а система просит её закончить. Закрытия stdin она не дожидается, и правка, на
/// которую есть квитанция, лежит в файле — автосохранение ни при чём, оно выключено.
#[test]
fn a_signal_ends_a_service_that_reads_its_stdin() {
    let machine = Machine::new("serve-signal");
    machine.write_settings("autosave = false\n");
    let film = machine.film();
    let before = markers_in(&film);
    let mut command = machine.command();
    command.arg("--serve").arg(&film).arg("--stdin");
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut program = command.stderr(Stdio::piped()).spawn().unwrap();
    let mut stdin = program.stdin.take().unwrap();
    let mut answers = BufReader::new(program.stdout.take().unwrap()).lines();
    let mut ask = |line: Value| {
        writeln!(stdin, "{line}").unwrap();
        let answer = answers.next().unwrap().unwrap();
        serde_json::from_str::<Value>(&answer).unwrap()
    };
    let hello = json!({ "type": "hello", "version": VERSION, "name": "Shell" });
    assert_eq!(ask(hello)["type"], "welcome");
    let now = ask(json!({ "type": "request", "id": 0, "do": "situation" }));
    let receipt = ask(json!({
        "type": "request", "id": 1, "do": "edit", "operation": "only-one",
        "place": { "variant": 1 }, "expected": now["situation"]["revision"],
        "commands": [{ "op": "marker.add", "input": { "at": "1s" } }],
    }));
    assert_eq!(receipt["type"], "receipt", "{receipt}");
    assert_eq!(markers_in(&film), before, "в файле правки ещё нет");
    let pid = rustix::process::Pid::from_child(&program);
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    let output = ended(program);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(markers_in(&film), before + 1);
    // До этого мига stdin был открыт.
    drop(stdin);
}

/// Секрета нет нигде, кроме ответа, в котором его показали: ни в файле коннекторов, ни в журнале на диске, ни в том, что
/// служба сказала.
#[test]
fn the_secret_leaves_no_trace() {
    let machine = Machine::new("serve-secret");
    let film = machine.film();
    // Журнал пишет на диск всё, что умеет.
    machine.write_settings("[black_box.disk]\nenabled = true\n");
    let helper = machine.connector(&["--level", "edit"]);
    let service = machine.serve(Some(&film));
    let wrong = format!("{}-but-wrong", helper.1);
    let refused = service.connect(&(helper.0.clone(), wrong));
    let shown = format!("{:?}", refused.err().unwrap());
    let client = service.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    client.act("project.save", json!({})).unwrap();
    let output = service.stop();
    let secret = helper.1.as_bytes();
    let has_secret = |bytes: &[u8]| bytes.windows(secret.len()).any(|part| part == secret);
    assert!(!has_secret(shown.as_bytes()));
    assert!(!has_secret(&output.stdout) && !has_secret(&output.stderr));
    let kept = machine.everything_kept();
    let journal = |path: &Path| path.to_string_lossy().contains("diagnostics");
    assert!(
        kept.iter()
            .any(|(path, bytes)| journal(path) && !bytes.is_empty()),
        "журнала на диске нет, и проверка ничего не проверила"
    );
    assert!(
        kept.iter()
            .any(|(path, _)| path.ends_with("connectors.json"))
    );
    for (path, bytes) in kept {
        assert!(!has_secret(&bytes), "секрет лежит в {}", path.display());
    }
}

/// Список один на все программы, и заводят коннекторы они в один и тот же миг. Каждый, кому показали секрет, в списке есть.
#[test]
fn connectors_made_at_the_same_moment_are_all_kept() {
    let machine = Machine::new("serve-many");
    let programs: Vec<_> = (0..12)
        .map(|_| {
            let mut command = machine.command();
            command.args(["--connectors", "add", "Helper"]);
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            command.spawn().unwrap()
        })
        .collect();
    let made = programs.into_iter().map(|program| {
        let output = ended(program);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    });
    let made: Vec<_> = made.collect();
    let list = run(machine.command().arg("--connectors"));
    for said in made {
        let id = said
            .lines()
            .find_map(|line| line.strip_prefix("connector:"));
        let id = id.unwrap().trim();
        assert!(list.contains(id), "{id} потерян: {list}");
    }
}

/// Список коннекторов ведут из командной строки: завели, отключили, вернули, убрали.
#[test]
fn connectors_are_managed_without_a_window() {
    let machine = Machine::new("serve-connectors");
    let list = || run(machine.command().arg("--connectors"));
    assert!(list().contains("Nobody may connect"));
    let (id, _) = machine.connector(&["--for", "agent", "--page", "http://localhost:5173"]);
    let line = list();
    for words in [&*id, "Helper", "agent", "suggest", "http://localhost:5173"] {
        assert!(line.contains(words), "нет «{words}» в: {line}");
    }
    // По каждому праву — ответ ядра и причина, по строке на право.
    let shown = run(machine.command().args(["--connectors", "show", &id]));
    let said = |right: &str| {
        let line = shown
            .lines()
            .find(|line| line.starts_with(&format!("{right}  ")));
        line.unwrap_or_else(|| panic!("нет права {right}: {shown}"))
            .to_owned()
    };
    assert!(
        said("read_project").contains("yes  right.granted"),
        "{shown}"
    );
    assert!(
        said("run_programs").contains("no  right.not_granted"),
        "{shown}"
    );
    run(machine.command().args(["--connectors", "off", &id]));
    assert!(list().contains("disconnected"));
    run(machine.command().args(["--connectors", "on", &id]));
    assert!(!list().contains("disconnected"));
    let secret = run(machine.command().args(["--connectors", "secret", &id]));
    assert!(secret.starts_with("secret: fcreator_"));
    run(machine.command().args(["--connectors", "remove", &id]));
    assert!(list().contains("Nobody may connect"));
    // Непонятная просьба — отказ с подсказкой, а не догадка.
    let mut wrong = machine.command();
    let wrong = wrong.args(["--connectors", "add", "X", "--level", "god"]);
    let output = wrong.output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("watch, suggest, edit")
    );
    assert!(list().contains("Nobody may connect"));
}

/// Окна у службы нет: в списке его чтения и действий не видно, а на прямую просьбу она отвечает причиной, а не «не знаю такого».
#[test]
fn a_service_says_it_has_no_window() {
    let machine = Machine::new("no-window");
    let helper = machine.connector(&["--level", "edit"]);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let known = client.capabilities().unwrap();
    let ids = known.list.iter().map(|own| own.id.as_str());
    let of_window = ids.filter(|id| id.starts_with("window.") || id.starts_with("player."));
    assert_eq!(of_window.collect::<Vec<_>>(), [""; 0]);
    let absent = |error: Error| assert_eq!(error.reason(), Some("window.absent"));
    absent(client.window().unwrap_err());
    absent(client.point_at(PointTarget::Nothing, None).unwrap_err());
    absent(client.play(&PlayerPlay::default()).unwrap_err());
    absent(client.pause().unwrap_err());
    absent(client.seek("1s").unwrap_err());
    let unknown = client.act("window.dance", json!({})).unwrap_err();
    assert_ne!(unknown.reason(), Some("window.absent"));
}
