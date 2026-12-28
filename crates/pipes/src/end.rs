//! Один конец разговора: читает и пишет, как сокет.
use crate::{
    driver,
    name::PipeName,
    sign,
    waiting::{Cut, Waited},
};
use interprocess::os::windows::named_pipe::{pipe_mode::Bytes, tokio::DuplexPipeStream};
use std::{
    collections::VecDeque,
    fs::OpenOptions,
    future::poll_fn,
    io::{self, ErrorKind, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::OwnedHandle},
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Сколько байт читать вперёд, выясняя, не ушёл ли собеседник. Не настройка: предел памяти на одно подключение.
const MOST_AHEAD: usize = 64 * 1024;

/// Сколько ждать, пока редактор освободит место для ещё одного подключения. Не настройка: он делает это сразу или не делает вовсе.
const ROOM_WITHIN: Duration = Duration::from_secs(5);
const ROOM_LOOKS_EVERY: Duration = Duration::from_millis(5);

/// `FILE_FLAG_OVERLAPPED`: без него чтение и запись одного канала ждали бы друг друга.
const TWO_WAYS_AT_ONCE: u32 = 0x4000_0000;
/// `SECURITY_IDENTIFICATION`: тот, кто держит канал, узнает, кто пришёл, но действовать от его имени не сможет.
const ONLY_TELL_WHO: u32 = 0x0001_0000;
/// `ERROR_PIPE_BUSY`: все открытые места канала заняты.
const NO_ROOM_YET: i32 = 231;

/// Копия — тот же конец: один поток читает, другой пишет, третий обрывает.
#[derive(Clone)]
pub struct PipeEnd(Arc<Line>);

struct Line {
    stream: DuplexPipeStream<Bytes>,
    cut: Cut,
    limits: Mutex<Limits>,
    /// Держит его тот, кто читает, всё время, пока читает.
    ahead: Mutex<Ahead>,
}

impl Drop for Line {
    fn drop(&mut self) {
        // Иначе библиотека отдала бы канал потоку, который ждёт, пока собеседник всё прочтёт, а глухой не прочтёт никогда.
        // Посланное и так не пропадает: система отдаст его и после закрытия.
        self.stream.assume_flushed();
    }
}

#[derive(Clone, Copy, Default)]
struct Limits {
    reading: Option<Duration>,
    writing: Option<Duration>,
}

/// Прочитанное раньше, чем об этом попросили.
#[derive(Default)]
struct Ahead {
    bytes: VecDeque<u8>,
    /// После этих байтов ничего не будет.
    is_over: bool,
}

fn lock<Inner>(mutex: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl PipeEnd {
    pub(crate) fn over(stream: DuplexPipeStream<Bytes>) -> Self {
        Self(Arc::new(Line {
            stream,
            cut: Cut::default(),
            limits: Mutex::default(),
            ahead: Mutex::default(),
        }))
    }

    /// Сколько ждать каждого чтения. `None` — сколько понадобится. Вышедший срок — [`ErrorKind::TimedOut`].
    pub fn set_read_timeout(&self, limit: Option<Duration>) {
        lock(&self.0.limits).reading = limit;
    }

    /// Сколько ждать каждой записи. Система берёт сообщение целиком и сразу, а ждать начинает следующее: пока не прочтут прежнего.
    pub fn set_write_timeout(&self, limit: Option<Duration>) {
        lock(&self.0.limits).writing = limit;
    }

    /// Рвёт связь из любого потока: и ждущие, и будущие чтения кончаются, а записи отказывают. Когда отпустят последнюю копию,
    /// канал закроется, и собеседник, дочитав посланное, узнает о конце.
    pub fn cut(&self) {
        self.0.cut.cut();
    }

    /// Ушёл ли собеседник или кончилась ли связь, даже если присланное ещё не прочитано. Не ждёт. Зовёт тот же поток, что читает.
    ///
    /// О конце Windows говорит только после последнего байта, поэтому сюда читают вперёд, но не больше [`MOST_AHEAD`]. Прислал
    /// больше — о его уходе узнают, когда дочитают.
    pub fn is_left(&self) -> bool {
        let mut ahead = lock(&self.0.ahead);
        let mut piece = [0; 4096];
        while !ahead.is_over && ahead.bytes.len() < MOST_AHEAD {
            match self.0.receive(&mut piece, Some(Instant::now())) {
                Err(error) if error.kind() == ErrorKind::TimedOut => break,
                Ok(0) | Err(_) => ahead.is_over = true,
                Ok(count) => ahead.bytes.extend(&piece[..count]),
            }
        }
        ahead.is_over
    }
}

impl Line {
    fn receive(&self, to: &mut [u8], until: Option<Instant>) -> io::Result<usize> {
        let mut buffer = ReadBuf::new(to);
        let reading =
            poll_fn(|context| Pin::new(&mut &self.stream).poll_read(context, &mut buffer));
        match self.cut.wait(until, reading) {
            Waited::Done(read) => read.map(|()| buffer.filled().len()),
            Waited::Late => Err(ErrorKind::TimedOut.into()),
            // Как у сокета, закрытого с этой стороны: больше ничего не придёт.
            Waited::Cut => Ok(0),
        }
    }
}

fn until(limit: Option<Duration>) -> Option<Instant> {
    limit.and_then(|limit| Instant::now().checked_add(limit))
}

impl Read for PipeEnd {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        if to.is_empty() {
            return Ok(0);
        }
        let limit = lock(&self.0.limits).reading;
        let mut ahead = lock(&self.0.ahead);
        if !ahead.bytes.is_empty() {
            return ahead.bytes.read(to);
        }
        if ahead.is_over {
            return Ok(0);
        }
        let count = self.0.receive(to, until(limit))?;
        ahead.is_over = count == 0;
        Ok(count)
    }
}

impl Write for PipeEnd {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        // Пустую запись собеседник принял бы за конец.
        if from.is_empty() {
            return Ok(0);
        }
        let limit = lock(&self.0.limits).writing;
        let writing = poll_fn(|context| Pin::new(&mut &self.0.stream).poll_write(context, from));
        match self.0.cut.wait(until(limit), writing) {
            Waited::Done(written) => written,
            Waited::Late => Err(ErrorKind::TimedOut.into()),
            Waited::Cut => Err(ErrorKind::BrokenPipe.into()),
        }
    }

    /// Система берёт записанное сразу, и ждать здесь нечего.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Подключается к редактору, который положил файл `sign`.
///
/// Имя канала из файла само по себе ничего не доказывает: редактор мог упасть, а под его именем — сесть кто угодно. Поэтому, уже
/// подключившись, смотрят, держат ли файл до сих пор и то же ли в нём имя. Канал живёт дольше, чем держат файл, значит, соединились
/// с редактором. Секрет называют только после этого.
pub fn connect(sign: &Path) -> io::Result<PipeEnd> {
    let name = sign::name_in(sign)?;
    let end = open(&name)?;
    if sign::is_held(sign) && sign::name_in(sign)? == name {
        return Ok(end);
    }
    Err(io::Error::new(
        ErrorKind::ConnectionRefused,
        "the editor that left this file is gone",
    ))
}

fn open(name: &PipeName) -> io::Result<PipeEnd> {
    let give_up = Instant::now() + ROOM_WITHIN;
    let opened = loop {
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(TWO_WAYS_AT_ONCE)
            .security_qos_flags(ONLY_TELL_WHO)
            .open(name.as_str());
        match opened {
            Err(error) if error.raw_os_error() == Some(NO_ROOM_YET) && Instant::now() < give_up => {
                thread::sleep(ROOM_LOOKS_EVERY);
            }
            opened => break opened?,
        }
    };
    let _driver = driver::enter()?;
    let stream = DuplexPipeStream::try_from(OwnedHandle::from(opened))?;
    Ok(PipeEnd::over(stream))
}
