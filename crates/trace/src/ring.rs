//! Кольцо записей фиксированного размера: один пишет, сколько угодно читают, никто никого не ждёт.
//!
//! # Почему порванную запись прочитать нельзя
//!
//! Все ячейки — атомики, поэтому гонки данных в смысле Rust нет вовсе, и в крейте нет `unsafe`. Остаётся
//! доказать, что читатель не примет смесь двух записей. У каждого места есть отметка: `writing(p)` — «сюда
//! кладут запись p», `ready(p)` — «запись p лежит целиком». Отметки одного места только растут.
//!
//! Пишущий: отметка `writing(p)` → барьер Release → слова → отметка `ready(p)` с Release. Первая отметка —
//! SeqCst не ради этого, а ради [`Ring::progress`]: см. [`Boundary`](crate::boundary::Boundary).
//! Читатель: отметка с Acquire → слова → барьер Acquire → отметка ещё раз. Принимает, если обе — `ready(p)`.
//!
//! 1. *Слов старее p быть не может.* Первая отметка `ready(p)` прочитана с Acquire и записана с Release:
//!    все слова p случились раньше чтения, значит, видно их или что-то новее.
//! 2. *Слов новее p быть не может.* Пусть слово оказалось от записи q > p. Оно положено после барьера
//!    Release, стоящего за отметкой `writing(q)`, а за чтением слова у читателя стоит барьер Acquire. Барьеры
//!    синхронизируются, поэтому вторая отметка не старше `writing(q)`, то есть не равна `ready(p)`.
//!
//! # Почему счёт потерь точен
//!
//! `written` растёт с Release после отметки `ready(p)`. Кто увидел `written > p` с Acquire, найдёт на месте
//! либо `ready(p)`, либо более позднюю отметку. Поэтому отказ [`Ring::read`] для уже написанной записи
//! означает ровно одно: её вытеснили.
use std::{
    num::NonZeroUsize,
    sync::atomic::{AtomicU64, Ordering, fence},
};

struct Slot<const WORDS: usize> {
    /// Ноль — сюда ещё не писали.
    stamp: AtomicU64,
    words: [AtomicU64; WORDS],
}

const fn writing(position: u64) -> u64 {
    position * 2 + 1
}

const fn ready(position: u64) -> u64 {
    position * 2 + 2
}

/// Как далеко зашёл пишущий.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    /// Столько записей уже лежит целиком.
    pub written: u64,
    /// Следующую кладут прямо сейчас, и её время неизвестно. За ней ещё ничего не начато.
    pub is_writing: bool,
}

pub(crate) struct Ring<const WORDS: usize> {
    slots: Box<[Slot<WORDS>]>,
    /// Сколько записей положено за всё время: столько же и номер следующей.
    written: AtomicU64,
}

impl<const WORDS: usize> Ring<WORDS> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        let empty = || Slot {
            stamp: AtomicU64::new(0),
            words: std::array::from_fn(|_| AtomicU64::new(0)),
        };
        Self {
            slots: std::iter::repeat_with(empty).take(capacity.get()).collect(),
            written: AtomicU64::new(0),
        }
    }

    /// Память под столько записей, без самого кольца.
    pub const fn slots_bytes(capacity: usize) -> usize {
        capacity.saturating_mul(size_of::<Slot<WORDS>>())
    }

    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Acquire)
    }

    /// Сколько записей уже вытеснено новыми.
    pub fn displaced(&self) -> u64 {
        self.written().saturating_sub(self.capacity())
    }

    /// Сколько последних записей здесь помещается.
    pub fn capacity(&self) -> u64 {
        self.slots.len() as u64
    }

    /// Как далеко зашёл пишущий. Ответ верен для границы, сдвинутой до этого вызова: положенное позже
    /// получит время позже неё.
    pub fn progress(&self) -> Progress {
        let mut written = self.written();
        loop {
            let stamp = self.stamp(written);
            if stamp < writing(written) {
                return Progress {
                    written,
                    is_writing: false,
                };
            }
            // Пока смотрели, положили ещё: отметка сама говорит, какую запись застали.
            let position = (stamp - 1) / 2;
            let is_next_begun = self.stamp(position + 1) >= writing(position + 1);
            if stamp == writing(position) && !is_next_begun {
                return Progress {
                    written: position,
                    is_writing: true,
                };
            }
            written = position + 1;
        }
    }

    fn stamp(&self, position: u64) -> u64 {
        self.slot(position).stamp.load(Ordering::SeqCst)
    }

    pub fn push(&self, words: &[u64; WORDS]) -> u64 {
        self.push_with(|| words)
    }

    /// Кладёт запись и возвращает её номер. `compose` зовётся после отметки «кладу»: время, взятое внутри,
    /// читатель пропустить не может. Пишет только один владелец: у дорожки это держатель
    /// [`Tenure`](crate::lane::Tenure), у часов — тот, у кого есть `&mut DeviceClock`.
    #[inline]
    pub fn push_with<'words>(&self, compose: impl FnOnce() -> &'words [u64; WORDS]) -> u64 {
        let position = self.written.load(Ordering::Relaxed);
        let slot = self.slot(position);
        slot.stamp.store(writing(position), Ordering::SeqCst);
        let words = compose();
        fence(Ordering::Release);
        for (cell, word) in slot.words.iter().zip(words) {
            cell.store(*word, Ordering::Relaxed);
        }
        slot.stamp.store(ready(position), Ordering::Release);
        self.written.store(position + 1, Ordering::Release);
        position
    }

    /// Запись целиком. `None` — её вытеснили или ещё не писали.
    pub fn read(&self, position: u64) -> Option<[u64; WORDS]> {
        let slot = self.slot(position);
        if slot.stamp.load(Ordering::Acquire) != ready(position) {
            return None;
        }
        let words = std::array::from_fn(|index| slot.words[index].load(Ordering::Relaxed));
        fence(Ordering::Acquire);
        (slot.stamp.load(Ordering::Relaxed) == ready(position)).then_some(words)
    }

    fn slot(&self, position: u64) -> &Slot<WORDS> {
        &self.slots[(position % self.capacity()) as usize]
    }
}
