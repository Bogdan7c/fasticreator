//! Настоящие неисправности для проверок чёрного ящика: их вносят в сам движок, а не рисуют поддельными записями. По тому, что движок
//! после этого расскажет о себе сам, и ищут причину.
//!
//! Есть они только в проверочной сборке. Неисправность живёт, пока жив её [`Broken`], и действует на весь процесс.
use std::sync::{
    Condvar, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};

/// Кеш кадров файла теряет готовое: картинку, которая лежит в видеопамяти, везут туда заново каждый кадр.
static FORGETS_PICTURES: AtomicBool = AtomicBool::new(false);
/// Поток, открывающий файлы впрок, стоит и не берётся за заказ.
static OPENER_IDLES: Mutex<bool> = Mutex::new(false);
static OPENER_GOES: Condvar = Condvar::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    ForgottenPictures,
    IdleOpener,
}

/// Внесённая неисправность. Уходит вместе с этой рукояткой.
#[derive(Debug)]
#[must_use = "неисправность кончится сразу, если её не удержать"]
pub struct Broken(Fault);

impl Drop for Broken {
    fn drop(&mut self) {
        match self.0 {
            Fault::ForgottenPictures => FORGETS_PICTURES.store(false, Ordering::SeqCst),
            Fault::IdleOpener => {
                *opener() = false;
                OPENER_GOES.notify_all();
            }
        }
    }
}

/// Кеш кадров файла с этого мига промахивается всегда.
pub fn forget_pictures() -> Broken {
    FORGETS_PICTURES.store(true, Ordering::SeqCst);
    Broken(Fault::ForgottenPictures)
}

/// Заказы на открытие файлов с этого мига принимают, но не исполняют.
pub fn idle_opener() -> Broken {
    *opener() = true;
    Broken(Fault::IdleOpener)
}

fn opener() -> MutexGuard<'static, bool> {
    OPENER_IDLES.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn forgets_pictures() -> bool {
    FORGETS_PICTURES.load(Ordering::SeqCst)
}

/// Стоит, пока неисправность не уберут.
pub(crate) fn idle_before_opening() {
    let idles = opener();
    let gone = OPENER_GOES.wait_while(idles, |idles| *idles);
    drop(gone.unwrap_or_else(PoisonError::into_inner));
}
