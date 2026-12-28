//! Веб-стенд в настоящем браузере против настоящей службы: страница подключается, читает снимок, видит чужую правку, делает
//! разрешённое и слышит отказ на запрещённое. Наружу браузер ничего не открывает.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#[path = "service/browser.rs"]
mod browser;
mod service;

use service::*;
use std::{
    io::{Read as _, Write as _},
    net::{Ipv4Addr, TcpListener},
};

const PAGE: &str = include_str!("../crates/client/examples/web/index.html");

/// Придерживает ответ на следующее чтение: он уже пришёл и состояние в нём прежнее, а страница получит его позже.
const HOLD_THE_NEXT_READ: &str = "
    window.held = [];
    const hear = editor.hear.bind(editor);
    editor.hear = (message) => {
      if (message.type === 'page' && held.length === 0) held.push(message); else hear(message);
    };
    window.letGo = () => { editor.hear = hear; hear(held[0]); return 'gone'; };
    'ready'";

/// Отдаёт страницу с этого адреса, пока идёт проверка.
fn hosted() -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for browser in listener.incoming() {
            let mut browser = browser.unwrap();
            let mut request = [0; 4096];
            let _ = browser.read(&mut request);
            let length = PAGE.len();
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8";
            let answer =
                format!("{head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{PAGE}");
            // Браузер мог просить и значок, которого не ждёт.
            let _ = browser.write_all(answer.as_bytes());
        }
    });
    format!("http://{address}")
}

fn connect(page: &mut browser::Page<'_>, web: &str, (connector, secret): &(String, String)) {
    page.fill("address", web);
    page.fill("connector", connector);
    page.fill("secret", secret);
    page.click("connect");
}

#[test]
fn the_web_bench_works_in_a_real_browser() {
    let mut browser = browser::open();
    let machine = Machine::new("web-bench");
    let film = machine.film();
    let before = markers_in(&film);
    machine.let_the_web_in();
    let home = hosted();
    let on_page = machine.connector(&["--level", "edit", "--page", &home]);
    let beside = machine.connector(&["--level", "edit"]);
    let service = machine.serve_through(2, Some(&film));
    let web = service.web.clone().unwrap();

    let mut page = browser.page(&home);
    let guess = "not-the-secret-not-the-secret-not-the-secret";
    connect(&mut page, &web, &(on_page.0.clone(), guess.to_owned()));
    page.wait_for_words("status", "Not connected: connection.not_admitted");
    connect(&mut page, &web, &on_page);
    page.wait_for_words("status", "Connected as client");
    assert_eq!(page.text("markers"), before.to_string());
    assert_eq!(page.text("file"), "saved");
    assert!(page.text("rights").contains("edit_directly"));
    // Секрет ушёл по каналу и больше нигде не остался.
    let kept = "[location.href, document.cookie, localStorage.length, sessionStorage.length, history.length > 2].join()";
    assert_eq!(page.run(kept), format!("{home}/,,0,0,false"));

    // Чужая правка видна без единого нажатия.
    let helper = service.connect(&beside).unwrap();
    mark(&helper, "7s").unwrap();
    page.wait_for_words("events", "edited by someone else");
    page.wait_for_words("markers", &(before + 1).to_string());

    // Правка вышла, пока страница читает прежнее состояние: ответ на чтение её ещё не знает, и страница читает ещё раз.
    // Ответ придерживают, пока не придёт событие.
    page.run(HOLD_THE_NEXT_READ);
    mark(&helper, "8s").unwrap();
    page.wait_for("String(held.length)", "1");
    let known = page.text("revision");
    page.run("byId('events').replaceChildren()");
    mark(&helper, "9s").unwrap();
    page.wait_for_words("events", "edited by someone else");
    assert_eq!(page.text("revision"), known, "ответ ещё придержан");
    page.run("letGo()");
    page.wait_for_words("markers", &(before + 3).to_string());
    let undone = helper.situation().unwrap().revision;
    let undone = helper.undo(client::protocol::VariantId(1), undone).unwrap();
    helper
        .undo(client::protocol::VariantId(1), undone.revision)
        .unwrap();
    page.wait_for_words("markers", &(before + 1).to_string());

    page.click("mark");
    page.wait_for_words("answer", "Done: version");
    page.wait_for_words("events", "edited by me: Marker from the web");
    page.wait_for_words("markers", &(before + 2).to_string());
    page.click("undo");
    page.wait_for_words("answer", "Undone: version");
    page.wait_for_words("markers", &(before + 1).to_string());
    // Отменять больше нечего: чужое цело.
    page.click("undo");
    page.wait_for_words("answer", "Refused: history.nothing_left");
    page.click("forbidden");
    page.wait_for_words("answer", "Refused: right.not_granted (needs write_files)");

    // Ушла и вернулась на своё место: пропущенное дочитано.
    let status = page.text("status");
    page.click("disconnect");
    page.wait_for_words("status", "Disconnected");
    helper
        .undo(
            client::protocol::VariantId(1),
            helper.situation().unwrap().revision,
        )
        .unwrap();
    page.click("connect");
    page.wait_for_words("status", "Connected as client");
    assert_eq!(page.text("status"), status, "клиент тот же");
    page.wait_for_words("events", "undone by someone else");
    page.wait_for_words("markers", &before.to_string());

    // Владелец отключил коннектор — страница узнаёт сразу и больше не войдёт.
    run(machine.command().args(["--connectors", "off", &on_page.0]));
    page.wait_for_words("status", "Disconnected");
    page.click("connect");
    page.wait_for_words("status", "this page is not let in");
}

/// Та же страница с другого адреса — чужая, хотя секрет у неё верный: браузеру отказывают раньше, чем он его пошлёт.
#[test]
fn a_page_from_another_address_is_turned_away() {
    let mut browser = browser::open();
    let machine = Machine::new("web-foreign");
    machine.let_the_web_in();
    let on_page = machine.connector(&["--level", "edit", "--page", &hosted()]);
    let service = machine.serve_through(2, None);
    let mut page = browser.page(&hosted());
    connect(&mut page, service.web.as_ref().unwrap(), &on_page);
    page.wait_for_words("status", "this page is not let in");
}
