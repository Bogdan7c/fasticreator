//! Печатает описание языка: `cargo xtask language` сверяет его с `docs/core/language.json`.
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let text = operations::language::description_text();
    io::stdout().lock().write_all(text.as_bytes())
}
