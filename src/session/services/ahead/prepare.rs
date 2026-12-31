//! `cache.prepare`: то, без чего монтаж играет с заминками, готовят заранее.
//!
//! Служба одна на всех, кто пишет плёнки кеша впрок: помощник у видеокарты один, и порядок дел важнее их числа. Чего не хватает, решают планы
//! ([`KnownFootage`](crate::engine::ahead::KnownFootage), [`KnownProxies`](crate::engine::ahead::KnownProxies)), а здесь — за что взяться сейчас. Сама она берётся за дело, только
//! когда монтаж показывает окно: без него готовые кадры не нужны никому, пока о них не попросят.
use super::{
    KnownAhead,
    helper::Pace,
    making::{do_everything, do_one},
    measure::HAND,
    pieces::Piece,
    told::{self, CLIPS, clips_of, totals_of},
    turns::{Drops, Obstacles, Urgent, Waits},
};
use crate::{
    engine::{ahead::AheadRules, to_media_time},
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::Underway,
    },
};
use kernel::{Reading, ReadingAsked, reasons};
use media_engine::{films::FilmStyle, time::MediaTime};
use protocol::{ActsOn, HistoryEffect, Refusal, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::{sync::Arc, time::Duration};

pub const PREPARE: &str = "cache.prepare";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrepareInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

pub enum PrepareErrand {
    /// Одно дело, за которое взялись сами.
    Own {
        piece: Arc<Piece>,
        document: Box<Project>,
    },
    /// Попросили приготовить всё, чего не хватает этому монтажу.
    Asked {
        document: Box<Project>,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
}

pub(super) struct Prepare {
    pub urgent: Urgent,
}

impl Craft for Prepare {
    type Input = PrepareInput;
    type Errand = PrepareErrand;

    fn described(&self) -> Described {
        Described {
            id: PREPARE,
            summary: "Готовит заранее то, без чего монтаж играет с заминками: файлы без шума, с прибавленными деталями и с плавными кадрами, если клипы об этом просили, и лёгкие \
                      копии файлов, которые компьютер разбирает с трудом. Открытое окно делает это само, когда рука спокойна; просят об этом, чтобы дождаться конца, и там, где \
                      окна нет. То, что не вышло, работы не срывает: сколько осталось, говорит итог.",
            doing: "Preparing the montage",
            occupation: HAND,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::Engineering],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::PROXY_NOT_WRITTEN,
                reasons::CARD_NOT_OPENED,
                reasons::HELPER_NOT_STARTED,
            ],
        }
    }

    fn variant_of(&self, input: &PrepareInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        _: PrepareInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<PrepareErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let errand = PrepareErrand::Asked {
            document: Box::new(frozen.document.clone()),
            waits: self.urgent.waits(Drops::LightWork),
        };
        Ok(Ordered::about(frozen, errand))
    }

    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, PrepareErrand>> {
        let Memory {
            ahead: known,
            attention,
            ..
        } = now.memory;
        self.urgent.tells(attention);
        let mut documents = now.open.documents.iter();
        let Some(shown) = documents.find(|own| own.variant == now.open.shown) else {
            return Vec::new();
        };
        let choice = Choice {
            known,
            rules: now.settings.ahead,
            obstacles: known.preparing.obstacles(),
            drops: self.urgent.drops(),
            playhead: to_media_time(attention.looked_at().moment),
        };
        let begun = known.preparing.running();
        let begun = begun.map(|running| Piece::clone(&running.piece));
        let begun = begun.filter(|piece| choice.keeps(piece));
        let has_begun = begun.is_some();
        // Начатое называют первым: пока за него держатся, остальное лишь ждёт своей очереди.
        let rest = choice.pieces().into_iter();
        let rest = rest.filter(|piece| Some(piece) != begun.as_ref());
        let pieces: Vec<_> = begun.iter().cloned().chain(rest).collect();
        let wanted = pieces.into_iter().enumerate().map(|(place, piece)| {
            let key = piece.key();
            let order = move || {
                let errand = PrepareErrand::Own {
                    piece: Arc::new(piece),
                    document: Box::new(shown.document.clone()),
                };
                Ordered::ahead(shown.clone(), errand)
            };
            let wanted = Wanted::new(key, order);
            // Помощник за прежнее ещё не взялся, а человек уже смотрит на другое место: начинают оттуда.
            if place == 0 && !has_begun {
                wanted.overtaking()
            } else {
                wanted
            }
        });
        wanted.collect()
    }

    fn inputs(&self, _: &PrepareErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none(
            "готовое зависит от файла и от того, как его улучшают, и нужно любому монтажу, где он так виден",
        )
    }

    fn make(&self, errand: &PrepareErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        match errand {
            PrepareErrand::Own { piece, document } => {
                let obstacles = underway.tools().ahead.known.preparing.obstacles();
                let pace = pace_of(piece, obstacles, underway.settings().calm);
                let mut say = |share: f32| underway.report(share);
                do_one(piece, document, pace, underway, &mut say)??;
                Ok(Made::told(Map::new()))
            }
            PrepareErrand::Asked { document, .. } => do_everything(document, underway),
        }
    }

    fn readings(&self) -> Vec<Telling> {
        vec![told::progress(), told::clips()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let known = &memory.ahead;
        let footage = known.footage.plan();
        let items = if asked.query == CLIPS {
            clips_of(&footage, &known.preparing)
        } else {
            totals_of(&footage, &known.proxies.plan())
        };
        Ok(Reading {
            items: Value::Array(items),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::session::works::{proof, proof_kinds as kinds};
        let film = crate::session::works::fake::spoken_film_with_music();
        let lacks = [
            kinds::PICTURE,
            kinds::NOTES,
            kinds::BESIDE_THE_FILM,
            kinds::DRESSED_CLIPS,
            kinds::SPEECH,
            &[kinds::ANSWERS],
        ];
        proof::Stage::of(film, serde_json::json!({}), lacks)
    }
}

/// Улучшенный файл дорог, и начатый кусок доделывают, что бы ни делала рука. А копия уступает ей и посреди дела. Отрезок проверяют по исходникам — улучшенное нужно сейчас.
const fn pace_of(piece: &Piece, obstacles: Obstacles, calm: Duration) -> Pace {
    if piece.is_light() {
        Pace {
            before: calm,
            during: calm,
        }
    } else if obstacles.checks_originals {
        Pace::ASKED
    } else {
        Pace {
            before: calm,
            during: Duration::ZERO,
        }
    }
}

/// За что взяться сейчас. Порядок сложился живыми проверками: пробы форматов, края, улучшенные файлы, проверка по исходникам, копии, готовые кадры.
struct Choice<'a> {
    known: &'a KnownAhead,
    rules: AheadRules,
    obstacles: Obstacles,
    drops: Option<Drops>,
    playhead: MediaTime,
}

impl Choice<'_> {
    /// Доделывать ли начатое.
    fn keeps(&self, begun: &Piece) -> bool {
        let known = self.known;
        match begun {
            Piece::Footage(job, _) => {
                let plan = known.footage.of_shown();
                self.drops != Some(Drops::Everything)
                    && plan.is_some_and(|plan| plan.still_wants(job))
            }
            Piece::Proxy(job) => {
                let plan = known.proxies.of_shown();
                self.drops.is_none()
                    && !self.obstacles.window_cannot_wait
                    && plan.is_some_and(|plan| plan.still_wants(job))
            }
        }
    }

    /// Всё новое, по срочности.
    fn pieces(&self) -> Vec<Piece> {
        let obstacles = self.obstacles;
        // От проб форматов зависит, чем писать остальное.
        let has_to_wait = self.drops.is_some()
            || self.known.films.is_in_doubt()
            || obstacles.window_needs_helper
            || obstacles.is_cache_full;
        if has_to_wait {
            return Vec::new();
        }
        let mut pieces = self.footage();
        // Копии раньше готовых кадров, но позже проверки: её ждут сейчас, и помощник понадобится окну.
        if !obstacles.window_cannot_wait && !obstacles.is_being_set_up {
            pieces.extend(self.copies());
        }
        pieces
    }

    fn footage(&self) -> Vec<Piece> {
        let is_allowed = self.rules.in_background || self.obstacles.checks_originals;
        let plan = self.known.footage.of_shown().filter(|_| is_allowed);
        let Some((plan, format)) = plan.and_then(|plan| {
            let format = plan.format()?;
            Some((plan, format))
        }) else {
            return Vec::new();
        };
        let style = FilmStyle {
            format,
            quality: self.rules.quality,
        };
        let jobs = plan.in_order(self.playhead).into_iter();
        jobs.map(|job| Piece::Footage(job, style)).collect()
    }

    fn copies(&self) -> Vec<Piece> {
        let Some(plan) = self.known.proxies.of_shown() else {
            return Vec::new();
        };
        let jobs = plan.in_order(self.playhead).into_iter();
        let jobs = jobs.filter(|job| !(self.obstacles.reads_files && job.is_measuring()));
        jobs.map(Piece::Proxy).collect()
    }
}
