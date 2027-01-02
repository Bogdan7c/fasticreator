//! `tracking.surface.cover`: узнаёт, что проходит перед поверхностью, на которой лежит клип, чтобы рука или прохожий закрыли и его.
//!
//! Устроена как [`masks.cut_out`](super::cut_out): документа не меняет, берётся за дело сама и уступает показу. Нейросеть ей не нужна, поэтому и рука у неё своя.
use super::{
    super::replaced::Rest,
    asks::{Ask, Asks},
    cut_out::failed,
    film_of,
    giving_way::giving_way,
    is_replaced,
    known_films::{FilmOf, Lack, Named},
    survey::{Covering, Surveys},
};
use crate::{
    engine::{cutouts::CutoutRecipe, ports::input},
    model::{ids::ClipId, knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
            Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, Reading, ReadingAsked, reasons};
use media_engine::error::EngineError;
use operations::{
    reasons::CLIP_NOT_FOUND,
    wire::{
        Around,
        ids::{Numbered as _, Ref},
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{collections::HashSet, sync::Arc, time::Instant};

pub const COVER: &str = "tracking.surface.cover";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CoverInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
    /// Клип, который лежит на поверхности и уходит за проходящих или перенимает свет съёмки.
    clip: Ref<ClipId>,
}

pub struct CoverErrand {
    variant: VariantId,
    clip: ClipId,
    covering: Arc<Covering>,
    recipe: Arc<CutoutRecipe>,
    /// Просьба, если велели. `None` — служба взялась сама.
    ask: Option<Ask>,
    ordered: Instant,
}

pub(super) struct Cover {
    surveys: Arc<Surveys>,
    asks: Asks,
}

impl Cover {
    pub(super) fn new(surveys: Arc<Surveys>) -> Self {
        Self {
            surveys,
            asks: Asks::default(),
        }
    }
}

impl Craft for Cover {
    type Input = CoverInput;
    type Errand = CoverErrand;

    fn described(&self) -> Described {
        Described {
            id: COVER,
            summary: "Узнаёт, что проходит перед поверхностью, на которой лежит клип: рука, прохожий, ветка. Без этого клип остался бы поверх них. Само это начинается без просьб; как \
                      идёт, говорит tracking.surface.progress.",
            doing: "Studying a surface",
            occupation: Occupation::Ahead("veils"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                reasons::TRACKING_NOTHING_TO_COVER,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &CoverInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: CoverInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<CoverErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let clip = input::field(input.clip, &around, "clip")?;
        let recipe = asking
            .settings
            .objects
            .cutting
            .recipe_by_names(asking.models);
        let survey = self.surveys.of(frozen.variant, &frozen.document, &recipe);
        let covering = survey.cover(clip).and_then(|own| own.covering.clone());
        let covering = covering.ok_or_else(|| {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::TRACKING_NOTHING_TO_COVER);
            refusal.in_field("clip").with("clip", clip.name())
        })?;
        let ask = self.asks.take(covering.print);
        let errand = CoverErrand {
            variant: frozen.variant,
            clip,
            covering,
            recipe: Arc::new(recipe),
            ask: Some(ask),
            ordered: Instant::now(),
        };
        Ok(Ordered::about(frozen, errand))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, CoverErrand>> {
        let films = &now.memory.objects.masks().covers;
        self.asks.wakes(&now.memory.afresh);
        let replaced = films.replaced();
        replaced.wakes(&now.memory.afresh);
        let has_card = !films.lacks_card();
        let models = now.memory.models.catalogue();
        let recipe = now.settings.objects.cutting.recipe_by_names(models);
        let recipe = Arc::new(recipe);
        let mut documents: Vec<&'a Frozen> = now.open.documents.iter().collect();
        documents.sort_by_key(|frozen| frozen.variant != now.open.shown);
        let (mut named, mut wanted) = (Vec::new(), Vec::new());
        let (mut known, mut sources) = (HashSet::new(), Vec::new());
        for frozen in documents {
            let survey = self.surveys.of(frozen.variant, &frozen.document, &recipe);
            for own in &survey.covers {
                named.push(Named {
                    of: FilmOf {
                        variant: frozen.variant,
                        clip: own.clip,
                        mask: None,
                    },
                    film: own.covering.as_ref().map(|covering| covering.print),
                    is_next: own.covering.is_some() && has_card,
                });
                let Some(covering) = own.covering.as_ref().filter(|_| has_card) else {
                    continue;
                };
                let print = covering.print;
                let is_ours = !self.asks.is_asked(print) && !films.is_left_to_ask(print);
                if !known.insert(print) || !is_ours {
                    continue;
                }
                let source = film_of(&frozen.document, covering.source);
                sources.extend(source);
                let rest = source.map_or(Rest::Untouched, |source| replaced.rest_of(source));
                // Ролик ещё меняют: возьмутся, как только перестанут.
                let Some(mark) = rest.mark() else {
                    continue;
                };
                let (clip, covering) = (own.clip, Arc::clone(covering));
                let recipe = Arc::clone(&recipe);
                let key = format!("{print:016x}-{}{mark}", films.turn_of(print));
                wanted.push(Wanted::new(key, move || {
                    let errand = CoverErrand {
                        variant: frozen.variant,
                        clip,
                        covering,
                        recipe,
                        ask: None,
                        ordered: Instant::now(),
                    };
                    Ordered::ahead(frozen.clone(), errand)
                }));
            }
        }
        films.names(now.open.project, named);
        let seen = now.open.documents.iter();
        let seen = seen.map(|frozen| (frozen.variant, frozen.revision));
        films.has_named(now.open.project, seen);
        replaced.only(
            sources.into_iter(),
            now.settings.objects.files_checked_every,
        );
        wanted
    }

    /// О плёнке, на которой упали, говорит она сама: её счёт кончается и тогда, когда рушится его поток.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Вход — сама накидка: где поверхность на каждом кадре и в каком файле.
    fn inputs(&self, errand: &CoverErrand, document: &Project, _: &Knowledge) -> Inputs {
        let survey = self.surveys.of(errand.variant, document, &errand.recipe);
        let known = survey.cover(errand.clip);
        let covering = known.and_then(|own| own.covering.as_ref());
        let covering = covering.map(|own| ("surface".to_owned(), own.print));
        Inputs::of(covering).with_files(document.media_source(errand.covering.source))
    }

    fn make(&self, errand: &CoverErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let own = &underway.tools().objects;
        let covers = &own.memory.masks.covers;
        let print = errand.covering.print;
        let visit = covers.card_visit();
        let cover_up = (own.means.masks.cover_up)(underway);
        let cover_up = cover_up.inspect_err(|_| covers.lacks(print, Lack::Card(visit)))?;
        let failure = covers.failure_since(print, errand.ordered);
        if let Some(error) = failure {
            return Err(failed(&error, errand.covering.source));
        }
        let film = covers.begin(print, Ask::cause(errand.ask.as_ref()));
        let veil = &errand.covering.veil;
        let outcome = giving_way(underway, covers.shelf(), |is_wanted| {
            cover_up(veil, &mut |share| {
                film.report(share);
                underway.report_in_loop(share);
                is_wanted()
            })
        });
        if outcome.as_ref().err() == Some(&EngineError::Cancelled) {
            return Err(left());
        }
        if is_replaced(covers, &outcome, underway) {
            film.leaves();
        } else {
            film.end(outcome.as_ref());
        }
        // О готовом сказали, и полка снова свободна.
        drop(outcome.map_err(|error| {
            eprintln!("Накидка не вышла: {error}");
            failed(&error, errand.covering.source)
        })?);
        // Плёнка весит много: пора посмотреть, умещается ли кеш в предел.
        underway.tools().media.memory.cache.has_grown();
        let mut told = Map::new();
        told.insert("frames".to_owned(), json!(veil.frames.len()));
        Ok(Made::told(told))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![super::progress::of_covers()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        super::progress::read(asked, &memory.objects.masks().covers, &memory.attention)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::services::objects::trials::cover()
    }
}
