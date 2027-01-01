//! Вопросы к расчётам и то, насколько точен ответ.
use crate::model::{
    ear::SoundKey,
    ids::{ClipId, MediaId},
    time::{Time, TimeSpan},
};
use std::{
    fmt,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// Что именно хотели узнать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// Где в этот момент тело клипа, его части или то, за что он держится.
    Fall { clip: ClipId, at: Time },
    /// Куда стабилизация сдвигает кадры этого отрезка файла.
    Camera { source: MediaId, span: TimeSpan },
    /// Что слышно в файле или у инструмента.
    Sound(SoundKey),
}

/// Ответ расчёта на один вопрос.
#[derive(Debug, Clone, PartialEq)]
pub enum Told<T> {
    /// Окончательный ответ на этот самый вопрос. `None` — отвечать не о чем: клип не падает, файл не читается.
    Exact(Option<T>),
    /// Ответ на прошлый вопрос или ещё не окончательный: показать можно, подтверждать по нему нельзя.
    Rough(T),
    NotReady,
}

impl<T> Told<T> {
    /// То, что показывают, пока точного ответа нет.
    pub fn shown(self) -> Option<T> {
        match self {
            Self::Exact(answer) => answer,
            Self::Rough(answer) => Some(answer),
            Self::NotReady => None,
        }
    }

    /// То же, не забирая ответа.
    pub const fn peek(&self) -> Option<&T> {
        match self {
            Self::Exact(Some(answer)) | Self::Rough(answer) => Some(answer),
            Self::Exact(None) | Self::NotReady => None,
        }
    }

    /// Часть ответа. `None` — об этом расчёт ничего не сказал: точный ответ становится точным «отвечать не о чем», а
    /// прошлый не значит ничего.
    pub fn and_then<U>(self, part: impl FnOnce(T) -> Option<U>) -> Told<U> {
        match self {
            Self::Exact(answer) => Told::Exact(answer.and_then(part)),
            Self::Rough(answer) => part(answer).map_or(Told::NotReady, Told::Rough),
            Self::NotReady => Told::NotReady,
        }
    }
}

/// Кому нужен ответ.
#[derive(Clone, Default)]
pub(super) enum Reading {
    /// Показу: пока точного ответа нет, годится прошлый.
    #[default]
    AsShown,
    /// Правке, которую подтверждают: годится только окончательный. Чего не хватило, записывают сюда.
    Final(Arc<Unanswered>),
}

impl Reading {
    pub(super) fn admit<T>(&self, told: Told<T>, question: impl FnOnce() -> Question) -> Seen<T> {
        let Self::Final(log) = self else {
            return Seen::known(told.shown());
        };
        log.was_asked.store(true, Ordering::Relaxed);
        match told {
            Told::Exact(answer) => Seen::known(answer),
            Told::Rough(_) | Told::NotReady => Seen {
                answer: None,
                missing: Some((question(), log.clone())),
            },
        }
    }
}

/// Вопросы без окончательного ответа, каждый один раз.
#[derive(Default)]
pub(super) struct Unanswered {
    questions: Mutex<Vec<Question>>,
    /// Спрашивали ли о чём-нибудь вообще: с ответом или без.
    was_asked: AtomicBool,
}

impl Unanswered {
    fn note(&self, question: Question) {
        // Паника соседа список не портит.
        let mut questions = self
            .questions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !questions.contains(&question) {
            questions.push(question);
        }
    }

    pub(super) fn was_asked(&self) -> bool {
        self.was_asked.load(Ordering::Relaxed)
    }

    pub(super) fn questions(&self) -> Vec<Question> {
        let questions = self
            .questions
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        questions.clone()
    }
}

/// Взятый ответ. Отсутствие окончательного запоминают не заранее, а когда ответ и правда понадобился: правке, которой
/// он ни к чему, ждать расчёта незачем.
#[derive(Clone)]
pub struct Seen<T> {
    answer: Option<T>,
    missing: Option<(Question, Arc<Unanswered>)>,
}

impl<T> Seen<T> {
    const fn known(answer: Option<T>) -> Self {
        Self {
            answer,
            missing: None,
        }
    }

    pub fn get(&self) -> Option<&T> {
        if let Some((question, log)) = &self.missing {
            log.note(*question);
        }
        self.answer.as_ref()
    }

    pub fn take(self) -> Option<T> {
        self.get();
        self.answer
    }

    /// Есть ли ответ. Вопросом это не считается: ответом ещё никто не воспользовался.
    pub const fn peek(&self) -> Option<&T> {
        self.answer.as_ref()
    }
}

impl<T> Default for Seen<T> {
    fn default() -> Self {
        Self::known(None)
    }
}

impl<T: PartialEq> PartialEq for Seen<T> {
    fn eq(&self, other: &Self) -> bool {
        self.answer == other.answer && self.missing.is_some() == other.missing.is_some()
    }
}

/// Ответ описан так, будто обёртки нет.
impl<T: fmt::Debug> fmt::Debug for Seen<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.answer.fmt(formatter)
    }
}

/// Чего ответу не хватило и кто о нём спрашивал, к самому ответу не относится.
impl<T: essence::Essence> essence::Essence for Seen<T> {
    fn tell(&self, words: &mut essence::Words<'_>) {
        let Self { answer, missing: _ } = self;
        answer.tell(words);
    }

    fn is_absent(&self) -> bool {
        self.answer.is_none()
    }
}
