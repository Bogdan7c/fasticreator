//! О конце чтения и записи Windows сообщает в порт завершений. Слушает его один поток на всю программу: своих потоков у
//! разговоров хватает, и сами они спят, пока этот их не разбудит.
use std::{io, sync::LazyLock, thread};
use tokio::runtime::{Builder, EnterGuard, Handle};

static DRIVER: LazyLock<io::Result<Handle>> = LazyLock::new(|| {
    let runtime = Builder::new_current_thread().enable_io().build()?;
    let handle = runtime.handle().clone();
    thread::Builder::new()
        .name("pipes".to_owned())
        // Кончается вместе с программой: каналы открывают и закрывают, а он один на всех.
        .spawn(move || runtime.block_on(std::future::pending::<()>()))?;
    Ok(handle)
});

/// Пока ответ жив, каналы, заведённые в этом потоке, слушает общий порт.
pub(crate) fn enter() -> io::Result<EnterGuard<'static>> {
    let driver = DRIVER.as_ref();
    let driver = driver.map_err(|error| io::Error::new(error.kind(), error.to_string()))?;
    Ok(driver.enter())
}
