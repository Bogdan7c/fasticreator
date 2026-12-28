//! Печатает описание сообщений: `cargo xtask language` сверяет его с `docs/core/protocol.json`.
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let text = kernel::description_text();
    io::stdout().lock().write_all(text.as_bytes())
}
