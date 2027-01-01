//! Появится ли силуэт или накидка, которых не хватило кадру или расчёту, и если нет, то почему.
use super::known_films::{FilmState, KnownFilms};
use crate::model::ids::ClipId;
use kernel::ProjectTurn;
use media_engine::error::EngineError;
use protocol::{Revision, VariantId};

/// О каком клипе спрашивают и по какому монтажу.
#[derive(Clone, Copy, Debug)]
pub struct AskedClip {
    pub project: ProjectTurn,
    pub variant: VariantId,
    pub revision: Revision,
    pub clip: ClipId,
}

/// Чего ждать.
#[derive(Clone, Debug, PartialEq)]
pub enum Outlook {
    /// Делают или вот-вот возьмутся. Доля — от нуля до единицы.
    Coming(f32),
    /// Сделано всё, что об этом клипе знают.
    Ready,
    /// Сами за это не возьмутся: так выбрано в настройках, человек остановил или нет сетей.
    NotStarted,
    Failed(EngineError),
}

impl KnownFilms {
    /// Что будет с тем, чего на этом клипе не хватает. Из нескольких плёнок отвечает худшая: расчёту нужны все.
    pub fn outlook(&self, asked: AskedClip) -> Outlook {
        let AskedClip {
            project,
            variant,
            revision,
            clip,
        } = asked;
        if !self.has_looked_at(project, (variant, revision)) {
            // Служба ещё не видела этого монтажа: что в нём вырезать, она назовёт следующим кругом.
            return Outlook::Coming(0.0);
        }
        let films = self.shown_on_clip(project, (variant, clip));
        let mut whole = Outlook::Ready;
        for state in &films {
            let own = match state {
                FilmState::Ready => continue,
                FilmState::Queued => Outlook::Coming(0.0),
                FilmState::Working(share) => Outlook::Coming(*share),
                FilmState::Waiting => Outlook::NotStarted,
                FilmState::Failed(error) => Outlook::Failed(error.clone()),
            };
            whole = worse(whole, own);
        }
        if films.is_empty() {
            Outlook::NotStarted
        } else {
            whole
        }
    }
}

/// Отказ важнее ожидания: ждать остальных незачем. Из двух ожиданий показывают то, которое дольше.
fn worse(one: Outlook, other: Outlook) -> Outlook {
    let rank = |own: &Outlook| match own {
        Outlook::Ready => 0,
        Outlook::Coming(_) => 1,
        Outlook::NotStarted => 2,
        Outlook::Failed(_) => 3,
    };
    match (&one, &other) {
        (Outlook::Coming(first), Outlook::Coming(second)) => Outlook::Coming(first.min(*second)),
        _ if rank(&other) > rank(&one) => other,
        _ => one,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        giving_way::Shelf,
        known_films::{FilmOf, Named},
    };
    use super::*;
    use crate::{
        engine::{cache_gate::CacheGates, cache_kind::CacheKind},
        model::ids::MaskId,
    };

    const PROJECT: ProjectTurn = ProjectTurn::FIRST;

    fn asked(revision: u64) -> AskedClip {
        AskedClip {
            project: PROJECT,
            variant: VariantId::MAIN,
            revision: Revision(revision),
            clip: ClipId::from_value(1),
        }
    }

    /// Служба назвала маски этого клипа: чем занята каждая, решает `film`, а возьмутся ли за неё сами — второе.
    fn known(masks: &[(Option<u64>, bool)]) -> KnownFilms {
        let shelf = Shelf::of(&CacheGates::default(), CacheKind::Cutouts);
        let known = KnownFilms::new(shelf, true);
        let named = masks.iter().zip(1..).map(|((film, is_next), mask)| Named {
            of: FilmOf {
                variant: VariantId::MAIN,
                clip: ClipId::from_value(1),
                mask: Some(MaskId::from_value(mask)),
            },
            film: *film,
            is_next: *is_next,
        });
        known.names(PROJECT, named.collect());
        known.has_named(PROJECT, [(VariantId::MAIN, Revision(5))].into_iter());
        known
    }

    /// Монтаж поправили, а служба его ещё не разобрала: молчание — не ответ «никто не возьмётся». Разобрала — отвечает.
    #[test]
    fn a_montage_nobody_has_looked_at_is_waited_for() {
        let known = known(&[]);
        assert_eq!(known.outlook(asked(6)), Outlook::Coming(0.0));
        assert_eq!(known.outlook(asked(5)), Outlook::NotStarted);
        assert_eq!(known.outlook(asked(4)), Outlook::NotStarted);
    }

    /// Выключенная маска никому не нужна, и ждать её нечего. А из нужных отвечает худшая.
    #[test]
    fn the_worst_of_the_needed_masks_answers() {
        assert_eq!(
            known(&[(None, false), (Some(7), true)]).outlook(asked(5)),
            Outlook::Coming(0.0)
        );
        assert_eq!(
            known(&[(Some(7), true), (Some(8), false)]).outlook(asked(5)),
            Outlook::NotStarted
        );
    }
}
