//! Форма: вид фигуры по имени или путь, поставленный рукой.
//!
//! Между двумя формами всегда есть ход: как именно одна становится другой, решает тот, кто рисует. Ручка
//! хранит лишь обе и пройденную долю, поэтому разрезанный посередине ход остаётся собой.
use crate::{Choice, Id};
use std::sync::Arc;

/// Точка пути. Усы отсчитываются от неё самой.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FormPoint {
    pub at: [f32; 2],
    pub before: [f32; 2],
    pub after: [f32; 2],
}

essence::essence! {
    struct FormPoint { at, before, after }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Form {
    /// Вид из списка ручки.
    Named(Id),
    Drawn(Arc<[FormPoint]>),
    Between(Arc<Passage>),
}

essence::essence! {
    enum Form { Named(part), Drawn(part), Between(part) }
}

/// Место на пути от одной формы к другой.
#[derive(Debug, Clone, PartialEq)]
pub struct Passage {
    pub from: Form,
    pub to: Form,
    /// Пройденная доля. Пружина уводит её за единицу.
    pub share: f32,
}

essence::essence! {
    struct Passage { from, to, share }
}

impl Form {
    /// Форма на пути от этой к `next`.
    #[must_use]
    pub fn blended(&self, next: &Self, progress: f32) -> Self {
        if self == next || progress == 0.0 {
            return self.clone();
        }
        if progress == 1.0 {
            return next.clone();
        }
        // Ход, разрезанный ключом, идёт той же дорогой: у частей одни и те же концы.
        match (self, next) {
            (Self::Between(own), Self::Between(other))
                if own.from == other.from && own.to == other.to =>
            {
                own.at(own.share + (other.share - own.share) * progress)
            }
            (Self::Between(own), _) if own.to == *next => {
                own.at(own.share + (1.0 - own.share) * progress)
            }
            (_, Self::Between(other)) if other.from == *self => other.at(other.share * progress),
            _ => Self::Between(Arc::new(Passage {
                from: self.clone(),
                to: next.clone(),
                share: progress,
            })),
        }
    }

    pub fn is_finite(&self) -> bool {
        match self {
            Self::Named(_) => true,
            Self::Drawn(points) => points.iter().all(|point| {
                let parts = [point.at, point.before, point.after];
                parts.as_flattened().iter().all(|part| part.is_finite())
            }),
            Self::Between(passage) => {
                passage.share.is_finite() && passage.from.is_finite() && passage.to.is_finite()
            }
        }
    }

    /// Все виды по именам, которые в форме участвуют.
    pub fn names(&self) -> Vec<Id> {
        match self {
            Self::Named(name) => vec![*name],
            Self::Drawn(_) => Vec::new(),
            Self::Between(passage) => [passage.from.names(), passage.to.names()].concat(),
        }
    }

    /// К какой из форм ближе: по ней показывают ручки и имя.
    pub fn nearest(&self) -> &Self {
        match self {
            Self::Between(passage) if passage.share < 0.5 => passage.from.nearest(),
            Self::Between(passage) => passage.to.nearest(),
            _ => self,
        }
    }
}

impl Passage {
    fn at(&self, share: f32) -> Form {
        let mut moved = self.clone();
        moved.share = share;
        Form::Between(Arc::new(moved))
    }
}

/// Ручка формы.
#[derive(Debug, Clone, PartialEq)]
pub enum FormKnob {
    /// Вид из списка.
    Named(Choice),
    /// Свои точки. Внутри — путь, с которого начинают.
    Drawn(Form),
}

impl FormKnob {
    pub fn default(&self) -> Form {
        match self {
            Self::Named(choice) => Form::Named(choice.default),
            Self::Drawn(usual) => usual.clone(),
        }
    }

    /// Бывает ли у ручки такая форма.
    pub fn takes(&self, form: &Form) -> bool {
        match (self, form) {
            (Self::Named(choice), Form::Named(name)) => choice.option(*name).is_some(),
            (Self::Drawn(_), Form::Drawn(points)) => points.len() > 1,
            (_, Form::Between(passage)) => self.takes(&passage.from) && self.takes(&passage.to),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Form {
        Form::Named(Id::new(name).unwrap())
    }

    /// Ход, разрезанный на две части, в каждый момент такой же, как целый.
    #[test]
    fn a_passage_cut_in_two_goes_the_same_way() {
        let (circle, star) = (named("circle"), named("star"));
        let cut = circle.blended(&star, 0.4);
        let whole = |share| match circle.blended(&star, share) {
            Form::Between(passage) => passage.share,
            other => panic!("{other:?}"),
        };
        let share = |form: Form| match form {
            Form::Between(passage) => {
                assert_eq!((&passage.from, &passage.to), (&circle, &star));
                passage.share
            }
            other => panic!("{other:?}"),
        };
        assert!((share(cut.blended(&star, 0.5)) - whole(0.7)).abs() < 1e-6);
        assert!((share(circle.blended(&cut, 0.5)) - whole(0.2)).abs() < 1e-6);
        let later = circle.blended(&star, 0.8);
        assert!((share(cut.blended(&later, 0.5)) - whole(0.6)).abs() < 1e-6);
        assert_eq!(cut.blended(&star, 1.0), star);
        assert_eq!(circle.blended(&circle, 0.5), circle);
        assert_eq!(cut.nearest(), &circle);
        assert_eq!(later.nearest(), &star);
        assert_eq!(cut.names().len(), 2);
    }
}
