//! То, что о канале знает сам язык: где кончается сообщение и как молчит секрет.
#![allow(clippy::unwrap_used)]
use protocol::{
    ClientMessage, ConnectorId, Knock, Secret,
    lines::{LineError, LineReader, Reading, write_line},
};
use std::io::{self, ErrorKind, Read};

/// Поток, который отдаёт заранее нарезанные куски: `None` — тайм-аут.
struct Portions(Vec<Option<&'static [u8]>>);

impl Read for Portions {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if self.0.is_empty() {
            return Ok(0);
        }
        match self.0.remove(0) {
            Some(portion) => {
                to[..portion.len()].copy_from_slice(portion);
                Ok(portion.len())
            }
            None => Err(ErrorKind::WouldBlock.into()),
        }
    }
}

/// Всё, что поток скажет до конца. Тайм-ауты отмечены отдельно.
fn told(portions: Vec<Option<&'static [u8]>>, most: usize) -> Result<Vec<String>, String> {
    let mut reader = LineReader::new(Portions(portions), most);
    let mut told = Vec::new();
    loop {
        match reader.read_on() {
            Ok(Reading::Line(line)) => told.push(String::from_utf8(line).unwrap()),
            Ok(Reading::Unfinished) => {}
            Ok(Reading::End) => return Ok(told),
            Err(LineError::Io(error)) => told.push(format!("{:?}", error.kind())),
            Err(LineError::TooLong { most }) => return Err(format!("{told:?} и длиннее {most}")),
        }
    }
}

#[test]
fn lines_are_whole_however_the_stream_is_cut() {
    let cut = vec![
        Some(b"{\"a\"".as_slice()),
        None,
        Some(b":1}\r\n\n  \n{\"b\":2}\n{\"c\"".as_slice()),
        Some(b":3}".as_slice()),
    ];
    let expected = ["WouldBlock", "{\"a\":1}", "{\"b\":2}", "{\"c\":3}"];
    assert_eq!(told(cut, 16).unwrap(), expected);
}

/// Длинное отвергают, не дожидаясь его конца: иначе поток без переводов строки занял бы всю память.
#[test]
fn a_line_over_the_limit_ends_the_reading_before_its_end_has_come() {
    let endless = vec![Some(b"12345\n".as_slice()), Some(b"123456".as_slice())];
    assert_eq!(told(endless, 5).unwrap_err(), "[\"12345\"] и длиннее 5");
    let whole = vec![Some(b"123456\n".as_slice())];
    assert!(told(whole, 5).is_err());
}

#[test]
fn a_message_is_one_line_even_when_its_text_has_many() {
    let mut line = Vec::new();
    write_line(&mut line, &serde_json::json!({ "text": "one\ntwo" })).unwrap();
    assert_eq!(line, b"{\"text\":\"one\\ntwo\"}\n");
}

#[test]
fn the_secret_never_shows_in_what_is_printed() {
    let text = "k".repeat(43);
    let knock = ClientMessage::Knock(Knock {
        connector: ConnectorId::new("captions").unwrap(),
        secret: Secret::new(&text).unwrap(),
    });
    let printed = format!("{knock:?}");
    assert!(
        printed.contains("captions") && !printed.contains(&text),
        "{printed}"
    );
    // А на канале он есть: иначе его не сверить.
    let sent = serde_json::to_value(&knock).unwrap();
    assert_eq!(sent["type"], "knock");
    assert_eq!(sent["secret"], text.as_str());
    assert_eq!(
        serde_json::from_value::<ClientMessage>(sent).unwrap(),
        knock
    );
}

/// Ошибку разбора кто-нибудь да напечатает.
#[test]
fn a_refused_secret_is_not_repeated_in_the_error() {
    let sent =
        serde_json::json!({ "type": "knock", "connector": "captions", "secret": "hunter2 " });
    let error = serde_json::from_value::<ClientMessage>(sent).unwrap_err();
    assert!(!error.to_string().contains("hunter2"), "{error}");
}
