//! Отдаёт страницу веб-стенда (`web/index.html`) с этого компьютера этому же компьютеру. Больше ничего она не умеет: с
//! редактором страница говорит сама, по веб-каналу.
//!
//! ```text
//! cargo run -p client --example web_bench -- [порт]
//! ```
//!
//! Открыть файл страницы двойным щелчком нельзя: у неё не было бы адреса, а дверь пускает только названные адреса.
use std::{
    error::Error,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::Duration,
};

const PAGE: &str = include_str!("web/index.html");

/// Порт по умолчанию. Другой называют первым аргументом, ноль — любой свободный.
const USUAL_PORT: u16 = 47_811;

/// Запрос страницы длиннее не бывает.
const LONGEST_REQUEST: u64 = 64 * 1024;

/// Дольше молчащего браузера не ждут.
const PATIENCE: Duration = Duration::from_secs(5);

/// Страница говорит только с редактором на этом компьютере и ничего не грузит со стороны.
const RULES: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
     connect-src ws://127.0.0.1:* ws://[::1]:* ws://localhost:*; base-uri 'none'; form-action 'none'; \
     frame-ancestors 'none'";

fn main() -> Result<(), Box<dyn Error>> {
    let port = std::env::args().nth(1).map(|port| port.parse());
    let listener =
        TcpListener::bind((Ipv4Addr::LOCALHOST, port.transpose()?.unwrap_or(USUAL_PORT)))?;
    let address = listener.local_addr()?;
    println!("http://{address}");
    eprintln!(
        "Let the page in: fasticreator --connectors add \"Web bench\" --page http://{address}"
    );
    for browser in listener.incoming() {
        if let Err(error) = browser.and_then(|browser| answer(&browser)) {
            eprintln!("the page was not sent: {error}");
        }
    }
    Ok(())
}

fn answer(mut browser: &TcpStream) -> std::io::Result<()> {
    browser.set_read_timeout(Some(PATIENCE))?;
    browser.set_write_timeout(Some(PATIENCE))?;
    let mut request = BufReader::new(browser.take(LONGEST_REQUEST));
    let mut line = String::new();
    request.read_line(&mut line)?;
    let is_page = line.starts_with("GET / ");
    // Остаток запроса дочитывают: иначе браузер увидел бы обрыв вместо ответа.
    let mut header = String::new();
    while request.read_line(&mut header)? > 2 {
        header.clear();
    }
    let (status, page) = if is_page {
        ("200 OK", PAGE)
    } else {
        ("404 Not Found", "")
    };
    write!(
        browser,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Content-Security-Policy: {RULES}\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\n\
         Connection: close\r\n\r\n{page}",
        page.len()
    )
}
