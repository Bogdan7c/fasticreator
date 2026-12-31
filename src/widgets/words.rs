//! Подменённые слова на кнопках и в меню — только для проверок: программа обязана пережить смену подписей, а щелчки по
//! прежним словам — честно не найти кнопку.
use std::cell::Cell;

thread_local! {
    // Окно проверки шагает на её же потоке, поэтому соседние проверки подмены не видят.
    static ARE_OTHER: Cell<bool> = const { Cell::new(false) };
}

/// Пока жив, окна этого потока подписаны другими словами.
pub struct OtherWords(());

impl OtherWords {
    pub fn put_on() -> Self {
        ARE_OTHER.set(true);
        Self(())
    }
}

impl Drop for OtherWords {
    fn drop(&mut self) {
        ARE_OTHER.set(false);
    }
}

/// Что написано там, где обычно написано `label`.
pub fn said(label: &str) -> String {
    match ARE_OTHER.get() {
        true => format!("«{label}» по-новому"),
        false => label.to_owned(),
    }
}
