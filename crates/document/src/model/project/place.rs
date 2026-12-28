//! Место: в каком монтаже, виде графики и формате кадра читают документ и правят его.
//!
//! Место — адрес, а не содержимое. Хранимый документ ни на что не «смотрит»: он всегда стоит в начале, и у каждого, кто
//! его читает, место своё. Чтобы исполнить правку или показать содержимое, берут копию документа и ставят её на место:
//! дальше [`Project::tracks`] и все правки говорят о том монтаже, который там открыт.
use super::{Look, Project, SequenceId, compound::Montage};
use crate::model::{knowledge::Knowledge, labour, shared::Shared};
use property::Id;

/// Адрес правки и чтения. Ветка документа добавится сюда же.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    pub sequence: SequenceId,
    /// Вид графики, которая открыта в `sequence`. `None` — первый; назвать его по номеру тоже можно.
    pub look: Option<Id>,
    /// Формат кадра; `None` — основной. Содержимое составных клипов живёт в кадре материала, поэтому внутри них формат
    /// ничего не меняет и только ждёт возвращения в главный монтаж.
    pub format: Option<Id>,
}

impl Place {
    /// Главный монтаж в основном кадре: здесь стоит хранимый документ.
    pub const MAIN: Self = Self::of(SequenceId::Root);

    /// Монтаж `sequence` в первом виде и основном кадре.
    pub const fn of(sequence: SequenceId) -> Self {
        Self {
            sequence,
            look: None,
            format: None,
        }
    }
}

/// Места больше нет: названное здесь убрали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceGone {
    Sequence(SequenceId),
    Look(Id),
    Format(Id),
}

/// Где стоит эта копия документа. Содержимым не считается: ни в сравнение, ни в файл не входит.
#[derive(Debug, Clone, Default)]
pub(super) struct Standing {
    pub(super) place: Place,
    /// Правка идёт в отдельной копии одного вида: до остальных её донесёт тот, кто копию завёл.
    pub(super) is_one_look: bool,
    /// Клипы уже стоят так, как в открытом формате: второй раз раскладывать их нельзя.
    pub(super) is_laid_out: bool,
    /// Каким открытый монтаж был бы без своего у показанного вида или формата. Есть только у чтения.
    pub(super) beneath: Option<Shared<Montage>>,
}

impl Project {
    /// Откуда смотрит это чтение. У хранимого документа — [`Place::MAIN`].
    pub fn place(&self) -> Place {
        Place {
            sequence: self.open_sequence(),
            look: self.worn_look().map(Look::id),
            format: self.standing.place.format,
        }
    }

    /// Есть ли такое место в документе.
    pub fn check_place(&self, place: Place) -> Result<(), PlaceGone> {
        if !self.has_sequence(place.sequence) {
            return Err(PlaceGone::Sequence(place.sequence));
        }
        let mut looks = self.looks_of(place.sequence).iter();
        if let Some(look) = place.look
            && !looks.any(|known| known.id() == look)
        {
            return Err(PlaceGone::Look(look));
        }
        match place.format {
            Some(format) if self.formats().get(format).is_none() => Err(PlaceGone::Format(format)),
            _ => Ok(()),
        }
    }

    /// Место `place`, а если оно пропало — ближайшее к нему: без убранного формата или вида, без убранного монтажа —
    /// главный.
    pub fn nearest_place(&self, place: Place) -> Place {
        let mut nearest = place;
        while let Err(gone) = self.check_place(nearest) {
            match gone {
                PlaceGone::Sequence(_) => {
                    nearest = Place {
                        format: nearest.format,
                        ..Place::MAIN
                    };
                }
                PlaceGone::Look(_) => nearest.look = None,
                PlaceGone::Format(_) => nearest.format = None,
            }
        }
        nearest
    }

    /// Документ, каким его видно из места `place`: под звуком, в виде и формате. Это самостоятельная копия: изменённая, она
    /// в документ не вернётся.
    pub fn seen_from(&self, place: Place, knowledge: &Knowledge) -> Result<Self, PlaceGone> {
        labour::note();
        let mut stood = knowledge.hear(self);
        stood.stand_at(place)?;
        Ok(stood.seen(knowledge).unwrap_or(stood))
    }

    /// Ставит эту копию на место. Отказ оставляет её там, где она стояла.
    pub(crate) fn stand_at(&mut self, place: Place) -> Result<(), PlaceGone> {
        self.check_place(place)?;
        let entered = self.enter_sequence(place.sequence);
        entered.map_err(|_| PlaceGone::Sequence(place.sequence))?;
        self.wear_look(place.look);
        self.wear_format(place.format);
        Ok(())
    }

    /// Возвращает копию в начало: таким документ и хранят.
    pub(crate) fn stand_back(&mut self) {
        let entered = self.enter_sequence(SequenceId::Root);
        debug_assert!(entered.is_ok(), "главный монтаж есть всегда");
        self.standing = Standing::default();
    }

    /// Одна ли это версия документа в памяти. Снимки делят неизменённое, поэтому сверяют указатели; `false` у равных
    /// документов бывает и означает только, что их делали порознь.
    pub fn is_same(&self, other: &Self) -> bool {
        self.settings == other.settings
            && self.formats == other.formats
            && self.montage.is_same(&other.montage)
            && self.compounds.is_same(&other.compounds)
            && self.media.is_same(&other.media)
            && self.speech_fixes.is_same(&other.speech_fixes)
            && self.objects.is_same(&other.objects)
            && self.tables.is_same(&other.tables)
            && self.band.is_same(&other.band)
            && self.music == other.music
            && self.place() == other.place()
    }
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
