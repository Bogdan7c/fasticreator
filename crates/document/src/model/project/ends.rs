//! Защищённые края: клип меняет длину, а ключи появления и ухода сохраняют свою скорость.
//!
//! Ключи появления держатся за начало клипа, ключи ухода — за конец, а середина между ними
//! тянется. У съёмки ключи остаются на своих кадрах: там движение привязано к тому, что снято.
use super::{Clip, ClipContent, ClipEdge, ClipMotion, ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    inherit::inherits,
    keyframe::{RepeatedKeys, Retime},
    media::MediaKind,
    settings::KeepEnds,
    time::Time,
};

/// Что делать с ключами клипа, когда меняется его длина.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipEnds {
    /// Как принято в проекте у клипов этого вида.
    #[default]
    ByKind,
    /// Ключи остаются на своих кадрах.
    Loose,
    Kept(EndMarks),
}

essence::essence! {
    enum ClipEnds { ByKind, Loose, Kept(part) }
}

/// Где кончается появление и начинается уход.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndMarks {
    /// По самим ключам: между появлением и уходом клип дольше всего стоит без ключей.
    Auto,
    /// Поставлено рукой.
    Placed(EndLengths),
}

essence::essence! {
    enum EndMarks { Auto, Placed(part) }
}

/// Сколько длятся появление и уход.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EndLengths {
    pub entrance: Time,
    pub exit: Time,
}

essence::essence! {
    struct EndLengths { entrance, exit }
}

inherits!(EndLengths { entrance, exit; });

impl EndLengths {
    /// Клипу короче обоих они достаются ужатыми одинаково.
    pub(super) fn fitted(self, clip: Time) -> Self {
        let both = i128::from(self.entrance.ticks()) + i128::from(self.exit.ticks());
        let length = i128::from(clip.ticks());
        if both <= length {
            return self;
        }
        // Доля меньше единицы, поэтому результат помещается обратно.
        let part = |time: Time| (i128::from(time.ticks()) * length / both) as i64;
        let entrance = Time::from_ticks(part(self.entrance));
        Self {
            entrance,
            exit: Time::from_ticks(clip.ticks() - entrance.ticks()),
        }
    }
}

/// Перевод времени ключей из клипа прежней длины в новую.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stretch {
    before: Time,
    after: Time,
    old: EndLengths,
    new: EndLengths,
}

impl Stretch {
    pub(super) fn new(ends: EndLengths, before: Time, after: Time) -> Self {
        let old = ends.fitted(before);
        Self {
            before,
            after,
            old,
            new: old.fitted(after),
        }
    }

    /// Обратный перевод: из новой длины в прежнюю.
    pub(super) const fn undone(self) -> Self {
        Self {
            before: self.after,
            after: self.before,
            old: self.new,
            new: self.old,
        }
    }

    pub(super) fn moved(&self, at: Time) -> Time {
        let left = self.before.ticks() - at.ticks();
        let ticks = if at <= self.old.entrance {
            scaled(at.ticks(), self.old.entrance, self.new.entrance)
        } else if left <= self.old.exit.ticks() {
            self.after.ticks() - scaled(left, self.old.exit, self.new.exit)
        } else {
            let middle = |length: Time, ends: EndLengths| {
                Time::from_ticks(length.ticks() - ends.entrance.ticks() - ends.exit.ticks())
            };
            let from = middle(self.before, self.old);
            let to = middle(self.after, self.new);
            self.new.entrance.ticks() + scaled(at.ticks() - self.old.entrance.ticks(), from, to)
        };
        Time::from_ticks(ticks.clamp(0, self.after.ticks()))
    }
}

/// Часть отрезка `from`, ставшая частью отрезка `to`.
fn scaled(ticks: i64, from: Time, to: Time) -> i64 {
    if from == to || from.ticks() == 0 {
        return ticks;
    }
    let whole = i128::from(ticks) * i128::from(to.ticks()) / i128::from(from.ticks());
    i64::try_from(whole).unwrap_or(ticks)
}

/// Что видно в клипе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picture {
    /// Графика: всё внутри нарисовал сам редактор.
    Drawn,
    /// Судить нужно по самому клипу.
    Other,
}

impl Project {
    /// Появление и уход клипа, которые сохранят свою скорость, когда он сменит длину. `None` — его ключи
    /// остаются на своих кадрах или их нет.
    pub fn kept_ends(&self, clip: &Clip) -> Option<EndLengths> {
        let is_drawn = clip
            .compound()
            .is_some_and(|inside| self.is_graphic(inside));
        let picture = if is_drawn {
            Picture::Drawn
        } else {
            Picture::Other
        };
        clip.kept_ends(self.settings.keep_ends(), picture)
    }
}

impl Clip {
    pub fn ends(&self) -> ClipEnds {
        self.ends
    }

    /// Появление и уход, которые сохранят свою скорость. `None` — ключи клипа остаются на своих
    /// кадрах или их нет.
    fn kept_ends(&self, habit: KeepEnds, picture: Picture) -> Option<EndLengths> {
        let marks = match self.ends {
            ClipEnds::Loose => return None,
            ClipEnds::Kept(marks) => marks,
            ClipEnds::ByKind => {
                let suits = match habit {
                    KeepEnds::Nothing => false,
                    KeepEnds::Graphics => picture == Picture::Drawn || self.has_no_footage(),
                    KeepEnds::Everything => self.stream == MediaKind::Video,
                };
                if !suits {
                    return None;
                }
                EndMarks::Auto
            }
        };
        match marks {
            EndMarks::Placed(lengths) => Some(lengths.fitted(self.duration())),
            EndMarks::Auto => self.ends_by_keys(),
        }
    }

    /// Титр, слой, фото и стоп-кадр: на картинке ничего не происходит само, поэтому ключам не за
    /// что держаться, кроме краёв клипа.
    fn has_no_footage(&self) -> bool {
        match self.content {
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Group { .. }
            | ClipContent::Force => true,
            ClipContent::Adjustment => self.stream == MediaKind::Video,
            ClipContent::Media(_) => {
                self.stream == MediaKind::Video && self.motion == ClipMotion::Hold
            }
            // У частиц ключ стоит на своей секунде расчёта: уехал бы он, сменился бы и кадр после него.
            ClipContent::Compound(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Instrument(_) => false,
        }
    }

    /// Самый долгий промежуток без ключей. Он середина, только если длиннее и появления, и ухода:
    /// у ключей, которые идут подряд по всему клипу, спокойной середины нет.
    pub fn ends_by_keys(&self) -> Option<EndLengths> {
        let length = self.duration();
        let mut moments: Vec<Time> = self
            .animated_parameters()
            .into_iter()
            .filter_map(|parameter| self.keyframe_track(parameter))
            // Повтор заполняет клип любой длины: появления и ухода у него нет.
            .filter(|track| track.cycle().is_none())
            .flat_map(|track| track.keys())
            .map(|key| key.at)
            .collect();
        if moments.is_empty() {
            return None;
        }
        moments.extend([Time::ZERO, length]);
        moments.sort_unstable();
        let gaps = moments.windows(2);
        let gaps = gaps.map(|pair| (pair[1].ticks() - pair[0].ticks(), pair[0], pair[1]));
        // Из равных промежутков берётся первый.
        let (gap, from, to) = gaps.reduce(|best, gap| if gap.0 > best.0 { gap } else { best })?;
        let exit = Time::from_ticks(length.ticks() - to.ticks());
        let is_calm = gap >= from.ticks() && gap >= exit.ticks();
        is_calm.then_some(EndLengths {
            entrance: from,
            exit,
        })
    }

    /// Переставляет ключи после подрезки края: клип был длиной `before`.
    pub(super) fn stretch_between_ends(&mut self, ends: EndLengths, before: Time) {
        let stretch = Stretch::new(ends, before, self.duration());
        self.retime_animation(&Retime {
            moved: &|at| stretch.moved(at),
            repeated: RepeatedKeys::StayWithin(self.duration()),
        });
        // Отметки, поставленные рукой, остаются на своих ключах и у клипа, который их ужал.
        if let ClipEnds::Kept(EndMarks::Placed(lengths)) = &mut self.ends {
            *lengths = stretch.new;
        }
    }

    /// Делит отметки с правой половиной разрезанного клипа: появление остаётся слева, уход справа.
    pub(super) fn divide_ends(&mut self, right: &mut Self) {
        if let ClipEnds::Kept(EndMarks::Placed(lengths)) = self.ends {
            let placed = |lengths| ClipEnds::Kept(EndMarks::Placed(lengths));
            self.ends = placed(EndLengths {
                exit: Time::ZERO,
                ..lengths
            });
            right.ends = placed(EndLengths {
                entrance: Time::ZERO,
                ..lengths
            });
        }
    }
}

impl Project {
    pub(crate) fn set_clip_ends(
        &mut self,
        clip: ClipId,
        ends: ClipEnds,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        let ends = match ends {
            ClipEnds::Kept(EndMarks::Placed(lengths)) => {
                let lengths = EndLengths {
                    entrance: lengths.entrance.max(Time::ZERO),
                    exit: lengths.exit.max(Time::ZERO),
                };
                ClipEnds::Kept(EndMarks::Placed(lengths.fitted(clip.duration())))
            }
            other => other,
        };
        if clip.ends == ends {
            return Ok(EditOutcome::Unchanged);
        }
        clip.ends = ends;
        Ok(EditOutcome::Changed)
    }
}

/// Насколько начало клипа ушло от прежнего места: слова титра остаются на своём звуке.
pub(super) fn start_shift(edge: ClipEdge, before: Time, after: Time) -> Time {
    match edge {
        ClipEdge::Start => Time::from_ticks(before.ticks().saturating_sub(after.ticks())),
        ClipEdge::End => Time::ZERO,
    }
}

#[cfg(test)]
#[path = "ends_tests.rs"]
mod tests;
