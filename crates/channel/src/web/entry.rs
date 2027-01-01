//! Рукопожатие HTTP. Страницу и имя хоста проверяют до первого сообщения: секрет чужой странице даже не дадут прислать.
use super::frames;
use crate::{
    book::Way,
    door::Shared,
    limits::STRANGER_BYTES,
    pass::Origin,
    patience::{Patience, Socket},
    pipe::Pipe,
    turned::Why,
};
use std::{
    io::{ErrorKind, Write},
    net::TcpStream,
    time::Instant,
};
use tungstenite::{
    HandshakeError,
    handshake::server::{ErrorResponse, Request, Response},
    http::{HeaderName, StatusCode, header},
};

pub(super) const CROWDED: &[u8] =
    b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";

/// Ответ тому, кто пришёл не за WebSocket: чаще всего это человек, открывший адрес в браузере.
const NOT_A_PAGE: &str = "This address is for programs that use WebSocket.";

/// Почему страницу не пустили. Наружу уходит только код: подробности видит владелец.
struct Foreign {
    status: StatusCode,
    why: Why,
    page: Option<Origin>,
}

/// `None` — не пустили или говорить уже не с кем.
pub(super) fn shake_hands(
    door: &Shared,
    socket: TcpStream,
    (port, until): (u16, Instant),
) -> Option<(Option<Origin>, Pipe)> {
    let limits = door.limits();
    socket.set_writing_limit(Some(limits.stalled_after)).ok()?;
    let mut answering = socket.twin().ok()?;
    let mut half = frames::Half::reading(socket).ok()?;
    half.wait(Patience::Until(until));
    let mut checked = Ok(None);
    let check = |request: &Request, response: Response| {
        checked = page_of(door, request, port);
        match &checked {
            Ok(_) => Ok(response),
            Err(foreign) => Err(closing(foreign.status)),
        }
    };
    let config = frames::config(STRANGER_BYTES);
    let shaken = tungstenite::accept_hdr_with_config(half, check, Some(config));
    let shaken = shaken.map_err(|error| match error {
        HandshakeError::Failure(error) => error,
        // Сокет ждёт сам, поэтому прерваться рукопожатию не на чем.
        HandshakeError::Interrupted(_) => tungstenite::Error::ConnectionClosed,
    });
    let turn_away = |why, page| door.turn_away(why, Way::Web, page, None);
    match (shaken, checked) {
        (Ok(socket), Ok(page)) => Some((page, frames::pipe(socket))),
        (_, Err(foreign)) => {
            turn_away(foreign.why, foreign.page);
            None
        }
        (Err(tungstenite::Error::Io(error)), _) => {
            if error.kind() == ErrorKind::TimedOut {
                turn_away(Why::Late, None);
            }
            None
        }
        (Err(_), _) => {
            turn_away(Why::NotOurs, None);
            // Не прочитает — его дело.
            let _ = write!(
                answering,
                "HTTP/1.1 426 Upgrade Required\r\nUpgrade: websocket\r\nConnection: close\r\n\
                 Content-Type: text/plain\r\nContent-Length: {}\r\n\r\n{NOT_A_PAGE}",
                NOT_A_PAGE.len()
            );
            None
        }
    }
}

fn closing(status: StatusCode) -> ErrorResponse {
    let mut response = ErrorResponse::new(None);
    *response.status_mut() = status;
    let close = header::HeaderValue::from_static("close");
    response.headers_mut().insert(header::CONNECTION, close);
    response
}

/// Откуда пришёл браузер. `None` — это не браузер: он страницу называет всегда.
fn page_of(door: &Shared, request: &Request, port: u16) -> Result<Option<Origin>, Foreign> {
    let foreign = |status, why| Foreign {
        status,
        why,
        page: None,
    };
    // Имя хоста чужое — значит, чужой сайт показал своё имя на этот компьютер. Страница при этом назвалась бы «своей».
    let host = only(request, &header::HOST);
    if !host.is_ok_and(|host| host.is_some_and(|host| is_own_name(host, port))) {
        return Err(foreign(StatusCode::FORBIDDEN, Why::ForeignHost));
    }
    // Строка запроса попадает в чужие журналы и историю браузера: секрету там не место, и дверь её не принимает вовсе.
    if request.uri().path() != "/" || request.uri().query().is_some() {
        return Err(foreign(StatusCode::NOT_FOUND, Why::NotOurs));
    }
    let Ok(named) = only(request, &header::ORIGIN) else {
        return Err(foreign(StatusCode::FORBIDDEN, Why::ForeignPage));
    };
    let Some(named) = named else {
        return Ok(None);
    };
    let page = Origin::new(named).ok();
    if page
        .as_ref()
        .is_some_and(|page| door.is_expected(|passes| passes.knows_page(page)))
    {
        return Ok(page);
    }
    Err(Foreign {
        page,
        ..foreign(StatusCode::FORBIDDEN, Why::ForeignPage)
    })
}

/// Заголовка нет, есть один или — ошибка — несколько: которому из них верить, неизвестно.
fn only<'a>(request: &'a Request, name: &HeaderName) -> Result<Option<&'a str>, ()> {
    let mut named = request.headers().get_all(name).iter();
    let first = named.next();
    if named.next().is_some() {
        return Err(());
    }
    first.map(|value| value.to_str().map_err(drop)).transpose()
}

fn is_own_name(host: &str, port: u16) -> bool {
    let name = host.strip_suffix(&format!(":{port}"));
    name.is_some_and(|name| {
        ["127.0.0.1", "[::1]"].contains(&name) || name.eq_ignore_ascii_case("localhost")
    })
}
