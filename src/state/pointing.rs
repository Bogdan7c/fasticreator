//! Что показали человеку чужие программы: на что они указывают и какое место открыли вместо него.
//!
//! Выбранного человеком это не касается: Delete, стрелки и вставка относятся только к тому, что выбрал он сам. Выбирает и открывает
//! указанное тоже он, кнопкой Show.
use crate::{
    model::{
        difference::DocumentObject,
        ids::{ClipId, MarkerId, TableId, TransitionId},
        time::TimeRange,
    },
    state::{client_view::Seat, key_desk::KeyframeSelection, speech_selection::WordSpan},
};
use protocol::ClientId;

/// На что указала программа.
#[derive(Debug, Clone, PartialEq)]
pub enum Pointed {
    /// `owner` — клип, которому это принадлежит, или он сам.
    Object {
        object: DocumentObject,
        owner: Option<ClipId>,
    },
    Key(KeyframeSelection),
    /// Слова и отрезок, где они звучат.
    Words(WordSpan, TimeRange),
    Span(TimeRange),
}

impl Pointed {
    /// Клип, который подсвечен на монтаже.
    pub const fn clip(&self) -> Option<ClipId> {
        match self {
            Self::Object { owner, .. } => *owner,
            Self::Key(key) => Some(key.clip),
            Self::Words(..) | Self::Span(_) => None,
        }
    }

    pub const fn span(&self) -> Option<TimeRange> {
        match self {
            Self::Words(_, span) | Self::Span(span) => Some(*span),
            Self::Object { .. } | Self::Key(_) => None,
        }
    }
}

/// Место, где человек был до программы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormerPlace {
    pub seat: Seat,
    pub table: Option<TableId>,
}

/// Что сделала программа.
#[derive(Debug, Clone, PartialEq)]
pub enum Deed {
    /// `seat` — где это стоит: номера вещей в другой ветке и в другом монтаже другие.
    PointsAt { what: Pointed, seat: Seat },
    /// `opened` — место, которое она открыла. Ушёл человек оттуда сам — возвращаться уже незачем.
    Opened {
        opened: FormerPlace,
        former: FormerPlace,
    },
}

/// Подпись о том, что сделала программа. Словами её пишет окно.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub by: ClientId,
    /// Имя, которым владелец назвал программу: её собственным словам о себе верить незачем.
    pub name: String,
    /// На что указано или что открыто: «Mask of “Title”».
    pub title: String,
    /// Зачем, словами самой программы.
    pub why: Option<String>,
    pub deed: Deed,
}

/// Чего хочет человек, глядя на подпись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteWish {
    /// Показать указанное: выбрать и открыть его.
    Show,
    GoBack,
    Close,
}

/// Подписи программ, последняя — в конце. Подсветка у каждой программы одна, а место у окна одно на всех.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointingBoard {
    notes: Vec<Note>,
    /// Откуда окно смотрит сейчас: подсвечено только то, что стоит здесь.
    here: Option<Seat>,
}

impl PointingBoard {
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Подпись, которую видно: последняя.
    pub fn shown(&self) -> Option<&Note> {
        self.notes.last()
    }

    /// Сколько подписей ждёт под ней.
    pub fn waiting(&self) -> usize {
        self.notes.len().saturating_sub(1)
    }

    /// Новая подсветка программы гасит её прежнюю, новое место — подпись о прежнем.
    pub fn add(&mut self, note: Note) {
        let is_replaced = |known: &Note| match note.is_pointing() {
            true => known.is_pointing() && known.by == note.by,
            false => !known.is_pointing(),
        };
        self.notes.retain(|known| !is_replaced(known));
        self.notes.push(note);
    }

    /// Где человек был до того, как его привели в `opened`. `None` — пришёл он сам.
    pub fn place_before(&self, opened: FormerPlace) -> Option<FormerPlace> {
        self.notes.iter().find_map(|note| match &note.deed {
            Deed::Opened {
                opened: known,
                former,
            } if *known == opened => Some(*former),
            _ => None,
        })
    }

    /// Программа гасит свою подсветку сама.
    pub fn stop_pointing(&mut self, by: ClientId) {
        self.notes
            .retain(|known| known.by != by || !known.is_pointing());
    }

    /// Подпись, которую видно, больше не нужна: видна станет предыдущая.
    pub fn close_shown(&mut self) {
        self.notes.pop();
    }

    pub fn retain(&mut self, keep: impl FnMut(&Note) -> bool) {
        self.notes.retain(keep);
    }

    pub const fn look_from(&mut self, here: Seat) {
        self.here = Some(here);
    }

    /// Указанное в открытом монтаже и имя того, кто указал.
    fn here(&self) -> impl Iterator<Item = (&Pointed, &str)> {
        self.notes.iter().filter_map(|note| match &note.deed {
            Deed::PointsAt { what, seat } => {
                let is_here = self.here.is_some_and(|here| here.sees_montage_of(*seat));
                is_here.then_some((what, note.name.as_str()))
            }
            Deed::Opened { .. } => None,
        })
    }

    /// Кто указывает на этот клип или на что-нибудь на нём, и ключ, если указали на ключ.
    pub fn at_clip(&self, clip: ClipId) -> Option<(&str, Option<KeyframeSelection>)> {
        let (what, name) = self.here().find(|(what, _)| what.clip() == Some(clip))?;
        let key = match what {
            Pointed::Key(key) => Some(*key),
            _ => None,
        };
        Some((name, key))
    }

    pub fn at_transition(&self, transition: TransitionId) -> Option<&str> {
        self.at_object(DocumentObject::Transition(transition))
    }

    pub fn at_marker(&self, marker: MarkerId) -> Option<&str> {
        self.at_object(DocumentObject::Marker(marker))
    }

    fn at_object(&self, wanted: DocumentObject) -> Option<&str> {
        let mut here = self.here();
        let found = here
            .find(|(what, _)| matches!(what, Pointed::Object { object, .. } if *object == wanted));
        found.map(|(_, name)| name)
    }

    /// Отрезки времени, на которые указали.
    pub fn spans(&self) -> impl Iterator<Item = (TimeRange, &str)> {
        self.here()
            .filter_map(|(what, name)| Some((what.span()?, name)))
    }
}

impl Note {
    pub const fn is_pointing(&self) -> bool {
        matches!(self.deed, Deed::PointsAt { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{ids::IdAllocator, time::Time},
        test_support::DirectIds as _,
    };
    use protocol::VariantId;

    fn seat() -> Seat {
        Seat {
            variant: VariantId::MAIN,
            place: Default::default(),
        }
    }

    fn note(by: u64, deed: Deed) -> Note {
        Note {
            by: ClientId(by),
            name: format!("Program {by}"),
            title: "Thing".to_owned(),
            why: None,
            deed,
        }
    }

    fn at(from: i64) -> Deed {
        let span = TimeRange::new(Time::from_ticks(from), Time::from_ticks(from + 1)).unwrap();
        Deed::PointsAt {
            what: Pointed::Span(span),
            seat: seat(),
        }
    }

    /// Подсветка у программы одна, а место, которое она открыла, помнят рядом с ней. Чужих подсветок это не трогает.
    #[test]
    fn a_program_has_one_highlight_and_one_opened_place() {
        let mut board = PointingBoard::default();
        board.look_from(seat());
        let place = FormerPlace {
            seat: seat(),
            table: None,
        };
        board.add(note(1, at(0)));
        board.add(note(2, at(5)));
        board.add(note(
            1,
            Deed::Opened {
                opened: place,
                former: place,
            },
        ));
        board.add(note(1, at(9)));
        assert_eq!(board.waiting(), 2);
        let starts: Vec<_> = board
            .spans()
            .map(|(span, _)| span.start().ticks())
            .collect();
        assert_eq!(starts, [5, 9]);
        board.stop_pointing(ClientId(1));
        assert_eq!(board.waiting(), 1);
        assert!(!board.shown().unwrap().is_pointing());
        board.stop_pointing(ClientId(2));
        assert_eq!(board.waiting(), 0);
        board.close_shown();
        assert!(board.is_empty());
    }

    /// Подсвечено только то, что стоит в открытом монтаже: в другой ветке под тем же номером лежит другое.
    #[test]
    fn only_what_stands_here_is_lit() {
        let clip = IdAllocator::default().clip();
        let mut board = PointingBoard::default();
        let what = Pointed::Object {
            object: DocumentObject::Clip(clip),
            owner: Some(clip),
        };
        board.add(note(1, Deed::PointsAt { what, seat: seat() }));
        assert_eq!(board.at_clip(clip), None);
        board.look_from(seat());
        assert_eq!(board.at_clip(clip), Some(("Program 1", None)));
        board.look_from(Seat {
            variant: VariantId(2),
            ..seat()
        });
        assert_eq!(board.at_clip(clip), None);
        assert_eq!(board.spans().count(), 0);
    }
}
