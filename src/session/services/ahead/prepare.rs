//! `cache.prepare`: то, без чего монтаж играет с заминками, готовят заранее.
//!
//! Служба одна на всех, кто пишет плёнки кеша впрок: помощник у видеокарты один, и порядок дел важнее их числа. Чего не хватает, решают планы
//! ([`KnownFootage`](crate::engine::ahead::KnownFootage), [`KnownProxies`](crate::engine::ahead::KnownProxies), [`KnownFrames`](crate::engine::ahead::KnownFrames)), за что взяться сейчас —
//! [`Choice`]. Сама она берётся за дело, только когда монтаж показывает окно: без него готовое не нужно никому, пока о нём не попросят.
use super::{
    choice::{Choice, pace_of},
    making::{Ended, do_everything, do_one},
    measure::HAND,
    pieces::Piece,
    range::{AskedRange, FramesInput, do_range},
    told::{self, CLIPS, FRAMES, clips_of, frames_of, frames_total, totals_of},
    turns::{Drops, Urgent, Waits},
};
use crate::{
    engine::to_media_time,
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
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Map;
use std::sync::{Arc, Mutex, PoisonError};

pub const PREPARE: &str = "cache.prepare";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrepareInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<VariantId>,
    /// Готовые кадры отрезка вместо файлов всего монтажа. Файлы, по которым эти кадры рисуют, готовят тоже. Не названы — кадры не рисуют.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<FramesInput>,
}

pub enum PrepareErrand {
    /// Одно дело, за которое взялись сами.
    Own {
        piece: Arc<Piece>,
        document: Arc<Project>,
    },
    /// Попросили приготовить всё, чего не хватает этому монтажу.
    Asked {
        document: Box<Project>,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
    /// Попросили кадры отрезка.
    Range {
        /// Монтаж, о котором просили, каким его видно.
        document: Box<Project>,
        range: AskedRange,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
}

pub(super) struct Prepare {
    urgent: Urgent,
    /// Сколько масок и накидок было готово, когда спрашивали в прошлый раз.
    grown: Mutex<[u64; 2]>,
}

impl Prepare {
    pub const fn beside(urgent: Urgent) -> Self {
        Self {
            urgent,
            grown: Mutex::new([0; 2]),
        }
    }

    /// Рассказывает планам то, что изменилось не в монтаже: окно могли и свернуть, а кадра от него не дождаться.
    fn keep_plans_fresh(&self, now: &Situation<'_>) {
        let known = &now.memory.ahead;
        known.opens(now.open.project);
        known.preparing.limits_cache(now.settings.media.cache.limit);
        known.writes_with(&now.settings.ahead);
        let grown = now.memory.objects.masks().grown();
        let mut before = self.grown.lock().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *before, grown) != grown {
            known.frames.sources_arrived();
        }
    }
}

impl Craft for Prepare {
    type Input = PrepareInput;
    type Errand = PrepareErrand;

    fn described(&self) -> Described {
        Described {
            id: PREPARE,
            summary: "Готовит заранее то, без чего монтаж играет с заминками: файлы без шума, с прибавленными деталями и с плавными кадрами, если клипы об этом просили, и лёгкие \
                      копии файлов, которые компьютер разбирает с трудом. С полем frames рисует готовые кадры отрезка и, если кеш полон, ждёт места на паузе. Открытое окно готовит нужное само, когда рука спокойна; \
                      просят об этом, чтобы дождаться конца, и там, где окна нет. То, что не вышло, работы не срывает: сколько осталось, говорит итог.",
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
                reasons::PIECE_NOT_WRITTEN,
                reasons::FRAMES_ARE_OFF,
                reasons::MOMENT_OUTSIDE,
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
        input: PrepareInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<PrepareErrand>, Refusal> {
        let frozen = asking.frozen()?;
        if let Some(frames) = input.frames {
            let (document, range) = frames.read(&frozen, asking.settings)?;
            let errand = PrepareErrand::Range {
                document: Box::new(document),
                range,
                waits: self.urgent.waits(Drops::LightWork),
            };
            return Ok(Ordered::about(frozen, errand));
        }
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
        self.keep_plans_fresh(now);
        let mut documents = now.open.documents.iter();
        let Some(shown) = documents.find(|own| own.variant == now.open.shown) else {
            return Vec::new();
        };
        let obstacles = known.preparing.obstacles();
        if obstacles
            .shows
            .is_some_and(|project| project != now.open.project)
        {
            return Vec::new();
        }
        let choice = Choice {
            known,
            rules: now.settings.ahead,
            obstacles,
            is_cache_full: known.preparing.is_cache_full(&now.memory.media.cache),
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
            let piece = Arc::new(piece);
            let order = move || {
                // Кадрам нужен монтаж, каким он на экране: внутри графики, в своём виде и формате. Остальному хватит любого.
                let seen = known.frames.plan().document().map(Arc::clone);
                let document = seen.filter(|_| matches!(*piece, Piece::Frames(_)));
                let errand = PrepareErrand::Own {
                    document: document.unwrap_or_else(|| Arc::new(shown.document.clone())),
                    piece,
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
            "готовое зависит от файла и от того, как его улучшают, и нужно любому монтажу, где он так виден, а кадры лежат под отпечатком того, что в них нарисовано",
        )
    }

    fn make(&self, errand: &PrepareErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        match errand {
            PrepareErrand::Own { piece, document } => {
                let obstacles = underway.tools().ahead.known.preparing.obstacles();
                let pace = pace_of(piece, obstacles, underway.settings().calm);
                let mut say = |share: f32| underway.report(share);
                match do_one(piece, document, pace, underway, &mut say)? {
                    Ended::Lost(refusal) => Err(refusal),
                    // О такой неудаче не помнят: понадобится — возьмутся снова.
                    Ended::Swept => Err(Refusal::new(RefusalCode::Busy)),
                    // Чего ещё не хватает, скажет план.
                    Ended::Ready | Ended::Empty | Ended::TooEarly => Ok(Made::told(Map::new())),
                }
            }
            PrepareErrand::Asked { document, .. } => do_everything(document, underway),
            PrepareErrand::Range {
                document, range, ..
            } => do_range(document, range, underway),
        }
    }

    fn readings(&self) -> Vec<Telling> {
        vec![told::progress(), told::clips(), told::frames()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let known = &memory.ahead;
        let footage = known.footage.plan();
        let items = match asked.query {
            CLIPS => clips_of(&footage, &known.preparing),
            FRAMES => frames_of(&known.frames.plan(), &known.preparing, &memory.media.cache),
            _ => {
                let mut totals = totals_of(&footage, &known.proxies.plan());
                totals.push(frames_total(&known.frames.plan()));
                totals
            }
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
