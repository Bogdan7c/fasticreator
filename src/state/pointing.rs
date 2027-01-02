//! На что указали человеку чужие программы.
//!
//! Выбранного и открытого им это не касается: клавиши относятся только к тому, что выбрал он сам. Переходит, выбирает и открывает
//! тоже он, кнопкой Show.
use crate::{
    model::{
        difference::DocumentObject,
        ids::{ClipId, MarkerId, TableId, TransitionId},
        time::TimeRange,
    },
    state::{client_view::Seat, key_desk::KeyframeSelection, speech_selection::WordSpan},
};
use protocol::{ConnectorId, window::FindControls};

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
    /// Управление самого окна. `owner` — клип, о котором оно, если назван.
    Control {
        wanted: FindControls,
        object: Option<DocumentObject>,
        owner: Option<ClipId>,
    },
    /// Само место: ветка, монтаж, вид, формат кадра.
    Place,
}

impl Pointed {
    /// Клип, который подсвечен на монтаже.
    pub const fn clip(&self) -> Option<ClipId> {
        match self {
            Self::Object { owner, .. } => *owner,
            // Обведено само управление, а не клип.
            Self::Key(key) => Some(key.clip),
            Self::Words(..) | Self::Span(_) | Self::Control { .. } | Self::Place => None,
        }
    }

    pub const fn span(&self) -> Option<TimeRange> {
        match self {
            Self::Words(_, span) | Self::Span(span) => Some(*span),
            Self::Object { .. } | Self::Key(_) | Self::Control { .. } | Self::Place => None,
        }
    }

    /// Таблица открывается вместо дорожек.
    pub const fn table(&self) -> Option<TableId> {
        match self {
            Self::Object {
                object: DocumentObject::Table(table),
                ..
            } => Some(*table),
            _ => None,
        }
    }
}

/// Подпись о том, на что указали.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// Номер из [`PointingBoard::next_number`]: по нему кнопка узнаёт, что подсветка под ней уже другая.
    pub number: u64,
    /// Подсветка переживает уход программы, поэтому помнят не её, а коннектор.
    pub by: ConnectorId,
    /// Имя, которым владелец назвал программу: её собственным словам о себе верить незачем.
    pub name: String,
    pub what: Pointed,
    /// Где это стоит: номера вещей в другой ветке и в другом монтаже другие.
    pub seat: Seat,
    /// На что указано: «Mask of “Title”».
    pub title: String,
    /// Зачем, словами самой программы.
    pub why: Option<String>,
}

/// Управление, которое обводят в открытом месте.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlNote {
    /// Номер подписи.
    pub number: u64,
    pub wanted: FindControls,
    /// Имя того, кто указал.
    pub by: String,
}

/// Чего хочет человек, глядя на подпись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteWish {
    /// Показать указанное: выбрать и открыть его.
    Show,
    Close,
}

/// Подписи программ, последняя — в конце. Подсветка у каждого коннектора одна.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointingBoard {
    notes: Vec<Note>,
    last_number: u64,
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

    pub const fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    /// Новая подсветка коннектора гасит его прежнюю.
    pub fn add(&mut self, note: Note) {
        self.stop_pointing(&note.by);
        self.notes.push(note);
    }

    /// Программа гасит свою подсветку сама.
    pub fn stop_pointing(&mut self, by: &ConnectorId) {
        self.notes.retain(|known| known.by != *by);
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
        let is_here = |note: &&Note| {
            self.here
                .is_some_and(|here| here.sees_montage_of(note.seat))
        };
        let notes = self.notes.iter().filter(is_here);
        notes.map(|note| (&note.what, note.name.as_str()))
    }

    /// Управление, на которое указали последним. Обведено оно одно: рамки двух рядом стоящих кнопок слились бы.
    pub fn control(&self) -> Option<ControlNote> {
        let here = self.here?;
        let notes = self.notes.iter().rev();
        let mut notes = notes.filter(|note| here.sees_montage_of(note.seat));
        notes.find_map(|note| match &note.what {
            Pointed::Control { wanted, .. } => Some(ControlNote {
                number: note.number,
                wanted: wanted.clone(),
                by: note.name.clone(),
            }),
            _ => None,
        })
    }

    /// Уточняет, на что указано.
    pub fn rename(&mut self, number: u64, title: String) {
        let mut notes = self.notes.iter_mut();
        if let Some(note) = notes.find(|note| note.number == number) {
            note.title = title;
        }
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

    fn note(by: &str, what: Pointed) -> Note {
        Note {
            number: 0,
            by: ConnectorId::new(by).unwrap(),
            name: format!("Program {by}"),
            what,
            seat: seat(),
            title: "Thing".to_owned(),
            why: None,
        }
    }

    fn at(from: i64) -> Pointed {
        Pointed::Span(TimeRange::assume(
            Time::from_ticks(from),
            Time::from_ticks(from + 1),
        ))
    }

    /// Подсветка у коннектора одна, и чужих она не трогает.
    #[test]
    fn a_program_has_one_highlight() {
        let mut board = PointingBoard::default();
        board.look_from(seat());
        for (by, from) in [("one", 0), ("two", 5), ("one", 9)] {
            board.add(note(by, at(from)));
        }
        assert_eq!(board.waiting(), 1);
        let starts = board.spans().map(|(span, _)| span.start().ticks());
        assert_eq!(starts.collect::<Vec<_>>(), [5, 9]);
        board.stop_pointing(&ConnectorId::new("one").unwrap());
        assert_eq!(board.shown().unwrap().name, "Program two");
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
        board.add(note("one", what));
        assert_eq!(board.at_clip(clip), None);
        board.look_from(seat());
        assert_eq!(board.at_clip(clip), Some(("Program one", None)));
        board.look_from(Seat {
            variant: VariantId(2),
            ..seat()
        });
        assert_eq!(board.at_clip(clip), None);
        assert_eq!(board.spans().count(), 0);
    }
}
