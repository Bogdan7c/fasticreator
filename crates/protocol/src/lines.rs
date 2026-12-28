//! Сообщения поверх потока байтов: одно сообщение — одна строка JSON в UTF-8, в конце `\n`. Так говорят локальный канал и
//! stdin/stdout, поэтому подключиться можно и без библиотеки. Внутри JSON перевода строки не бывает: он записан как `\n`.
use serde::Serialize;
use std::io::{self, ErrorKind, Read, Write};

/// Сколько читать за раз. Не настройка: от числа зависит только количество обращений к системе.
const PORTION: usize = 16 * 1024;

/// Собирает строки из потока. Недочитанное переживает тайм-аут: следующий вызов продолжит с того же места.
#[derive(Debug)]
pub struct LineReader<From> {
    from: From,
    read: Vec<u8>,
    /// Начало ещё не отданного.
    start: usize,
    /// До какого места перевод строки уже искали.
    searched: usize,
    most: usize,
    is_over: bool,
}

/// Что вышло из одного обращения к потоку.
#[derive(Debug, PartialEq, Eq)]
pub enum Reading {
    Line(Vec<u8>),
    /// Строка ещё не кончилась.
    Unfinished,
    /// Собеседник всё сказал.
    End,
}

#[derive(Debug)]
pub enum LineError {
    /// Строка длиннее предела. Дальше по этому потоку читать нельзя: где начнётся следующая, неизвестно.
    TooLong {
        most: usize,
    },
    Io(io::Error),
}

impl<From: Read> LineReader<From> {
    pub fn new(from: From, most: usize) -> Self {
        Self {
            from,
            read: Vec::new(),
            start: 0,
            searched: 0,
            most,
            is_over: false,
        }
    }

    /// Предел меняется, когда подключение представилось.
    pub fn set_most(&mut self, most: usize) {
        self.most = most;
    }

    /// Строка начата, но не кончена.
    pub fn is_mid_line(&self) -> bool {
        self.start < self.read.len()
    }

    pub fn source_mut(&mut self) -> &mut From {
        &mut self.from
    }

    /// Отдаёт готовую строку, а если её ещё нет — обращается к потоку один раз. Пустые строки пропускает.
    pub fn read_on(&mut self) -> Result<Reading, LineError> {
        loop {
            match self.take_line()? {
                Some(line) if line.is_empty() => {}
                Some(line) => return Ok(Reading::Line(line)),
                None if self.is_over => return Ok(self.take_rest()),
                None => break,
            }
        }
        self.compact();
        let known = self.read.len();
        self.read.resize(known + PORTION, 0);
        let count = self.from.read(&mut self.read[known..]);
        self.read
            .truncate(known + count.as_ref().copied().unwrap_or(0));
        match count {
            Ok(0) => self.is_over = true,
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(LineError::Io(error)),
        }
        Ok(Reading::Unfinished)
    }

    fn take_line(&mut self) -> Result<Option<Vec<u8>>, LineError> {
        let rest = &self.read[self.searched..];
        let end = rest.iter().position(|byte| *byte == b'\n');
        let end = end.map(|at| self.searched + at);
        let length = end.unwrap_or(self.read.len()) - self.start;
        if length > self.most {
            return Err(LineError::TooLong { most: self.most });
        }
        let Some(end) = end else {
            self.searched = self.read.len();
            return Ok(None);
        };
        let line = trimmed(&self.read[self.start..end]);
        self.start = end + 1;
        self.searched = self.start;
        Ok(Some(line))
    }

    /// Последняя строка вправе остаться без перевода строки: оборванного JSON за целый не принять.
    fn take_rest(&mut self) -> Reading {
        let rest = trimmed(&self.read[self.start..]);
        self.read.clear();
        self.start = 0;
        self.searched = 0;
        if rest.is_empty() {
            Reading::End
        } else {
            Reading::Line(rest)
        }
    }

    /// Отданное забывают, только когда нужно место: иначе пачка коротких строк сдвигала бы хвост на каждой.
    fn compact(&mut self) {
        if self.start > 0 {
            self.read.drain(..self.start);
            self.searched -= self.start;
            self.start = 0;
        }
    }
}

fn trimmed(line: &[u8]) -> Vec<u8> {
    line.trim_ascii().to_vec()
}

/// Пишет сообщение строкой, одним обращением: две половины строки не разойдутся.
pub fn write_line(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}
