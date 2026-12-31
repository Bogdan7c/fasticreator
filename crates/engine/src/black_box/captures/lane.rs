//! Кто читает снятое. Потоков два: снимок ждёт, пока видеокарта его отдаст, и занята она бывает сколько угодно, а лента звука пишется дальше
//! и беды скоро уже не помнит. Поэтому звук читают отдельно от снимков, и ждать ему приходится только своего срока.
use super::desk::{Shown, Wanted};
use media_engine::snaps::SoundTape;
use recorder::FragmentId;
use std::sync::Arc;
use trace::Moment;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Lane {
    /// Снимки кадров.
    Frames,
    Sound,
}

impl Lane {
    pub const ALL: [Self; 2] = [Self::Frames, Self::Sound];

    pub const fn thread_name(self) -> &'static str {
        match self {
            Self::Frames => "black-box-captures",
            Self::Sound => "black-box-sound",
        }
    }
}

/// Что осталось сделать потокам съёмки.
pub(super) enum Errand {
    Frame {
        shown: Shown,
        of: Vec<Wanted>,
    },
    /// Ленту читает поток съёмки, а не тот, кто съёмку кончил: копировать её долго, а это бывает и поток окна.
    Sound {
        tape: Arc<SoundTape>,
        of: FragmentId,
        fired: Moment,
    },
    /// Поток съёмки падает: проверка смотрит, что будет дальше.
    #[cfg(test)]
    Crash,
}

impl Errand {
    pub const fn lane(&self) -> Lane {
        match self {
            Self::Frame { .. } => Lane::Frames,
            Self::Sound { .. } => Lane::Sound,
            #[cfg(test)]
            Self::Crash => Lane::Frames,
        }
    }
}
