//! Что человек может сделать прямо из сообщения в нижней полосе.
use crate::model::ids::MediaId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeOffer {
    /// Найти заново пути предметов в этих видео: их подменили, а пути остались от прежних.
    TrackAgain(Vec<MediaId>),
}

impl NoticeOffer {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::TrackAgain(_) => "Track again",
        }
    }

    /// Имена языка, до которых доводит согласие.
    pub const fn leads_to(&self) -> &'static [&'static str] {
        match self {
            Self::TrackAgain(_) => &["tracking.object.track_again"],
        }
    }

    pub const fn hint(&self) -> &'static str {
        match self {
            Self::TrackAgain(_) => {
                "Find the same objects in the new video. What follows them stays in place until then"
            }
        }
    }
}
