//! `cache.prepare`: то, без чего монтаж играет с заминками, готовят заранее.
//!
//! Служба одна на всех, кто пишет плёнки кеша впрок: помощник у видеокарты один, и порядок дел важнее их числа. Чего не хватает, решают планы
//! ([`KnownFootage`](crate::engine::ahead::KnownFootage), [`KnownProxies`](crate::engine::ahead::KnownProxies), [`KnownFrames`](crate::engine::ahead::KnownFrames)), за что взяться сейчас —
//! [`Choice`]. Сама она берётся за дело, только когда монтаж показывает окно: без него готовое не нужно никому, пока о нём не попросят.
use super::{
    KnownAhead,
    choice::{Choice, pace_of},
    edges::EdgesTally,
    helper::Helper,
    making::{Ended, Taken, do_everything, do_one},
    measure::HAND,
    pieces::Piece,
    postponed::{Lack, Request},
    range::{AskedRange, FramesInput, do_range},
    told::{self, CLIPS, FRAMES, MontageTold, clips_of, frames_of, frames_total, totals_of},
    turns::{Drops, Obstacles, Urgent, Version, Waits},
    unseen::{Look, Unseen, version_told},
};
use crate::{
    engine::to_media_time,
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::objects::ObjectMemory,
        works::{
            craft::{
                About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Telling,
                Wanted,
            },
            standing::Situation,
            tools::Memory,
            underway::Underway,
        },
    },
};
use kernel::{Frozen, Reading, ReadingAsked, reasons};
use media_engine::{films::FilmStyle, steady::EdgePart, time::MediaTime};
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
    /// Монтаж поправили, а окно свёрнуто: планам его показывает сама служба.
    Look(Box<Look>),
    /// Одно дело, за которое взялись сами.
    Own {
        piece: Arc<Piece>,
        document: Arc<Project>,
        /// Куда смотрел человек, когда его выбрали.
        chosen_at: MediaTime,
    },
    /// Попросили приготовить всё, чего не хватает этому монтажу.
    Asked {
        version: Version,
        document: Box<Project>,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
    /// Попросили кадры отрезка.
    Range {
        version: Version,
        /// Монтаж, о котором просили, каким его видно.
        document: Box<Project>,
        range: Box<AskedRange>,
        request: Box<Request>,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
    /// Просьба, которой не хватало места или масок. Монтаж — какой он теперь.
    Again {
        number: u64,
        frozen: Box<Frozen>,
        #[expect(dead_code, reason = "пока поручение живо, работа впрок ему уступает")]
        waits: Waits,
    },
}

pub(super) struct Prepare {
    urgent: Urgent,
    /// Сколько масок и накидок было готово, когда спрашивали в прошлый раз.
    grown: Mutex<[u64; 2]>,
    /// Монтаж, которого окно ещё не показало.
    unseen: Unseen,
}

impl Prepare {
    pub fn beside(urgent: Urgent) -> Self {
        Self {
            urgent,
            grown: Mutex::default(),
            unseen: Unseen::default(),
        }
    }

    /// Просьбы об отрезках, которым теперь есть чем заняться. Их ждёт человек, и идут они раньше всего, что готовят сами; а просьбе, ради которой бросают всё, уступают и они.
    fn postponed<'a>(
        &'a self,
        now: &Situation<'a>,
        is_cache_full: bool,
    ) -> Vec<Wanted<'a, PrepareErrand>> {
        if self.urgent.drops() == Some(Drops::Everything) {
            return Vec::new();
        }
        let known = &now.memory.ahead;
        let masks = now.memory.objects.masks();
        let has_come = |variant, lack| match lack {
            Lack::Room(seen) => !is_cache_full || known.arrivals() != seen,
            // Больше ничего не делают — тоже ответ: просьба кончится и скажет, чего не дождалась.
            Lack::Masks(seen) => {
                !masks.is_any_coming(now.open.project, variant) || masks.grown() != seen
            }
        };
        let postponed = &known.postponed;
        let due = postponed.due(has_come).into_iter().filter_map(|due| {
            let mut documents = now.open.documents.iter();
            let Some(frozen) = documents.find(|own| own.variant == due.variant) else {
                // Ветку убрали вместе с тем, о чём просили.
                postponed.is_over(due.number);
                return None;
            };
            let number = due.number;
            let order = move || {
                let errand = PrepareErrand::Again {
                    number,
                    frozen: Box::new(frozen.clone()),
                    waits: self.urgent.waits(Drops::LightWork),
                };
                Ordered::ahead(frozen.clone(), errand)
            };
            // Продолжают по прежней просьбе — значит, и на праве того, кто просил.
            Some(Wanted::new(due.key, order).on_behalf(due.on_behalf))
        });
        due.collect()
    }

    /// Ушёл ли человек от куска, за который взялись. Выбирают заново, как в `wanted`, но по тому, что видно теперь.
    fn has_left(&self, piece: &Piece, chosen_at: MediaTime, underway: &Underway<'_>) -> bool {
        let tools = underway.tools();
        let known = &tools.ahead.known;
        let rules = underway.settings().ahead;
        let obstacles = known.preparing.obstacles();
        let lacking_edges = lacking_edges(obstacles, tools.objects.memory());
        let choice = Choice {
            known,
            rules,
            obstacles,
            is_cache_full: known.preparing.is_cache_full(&tools.media.memory.cache),
            drops: self.urgent.drops(),
            playhead: to_media_time(tools.attention.looked_at().moment),
            lacking_edges: &lacking_edges,
            style: known.films.trials().map(|trials| rules.style(&trials)),
        };
        choice.has_left(piece, chosen_at)
    }

    /// О каком монтаже говорят планы. `fresh` — ветка, по которой отвечают, и её правка сейчас.
    fn montage_told(&self, known: &KnownAhead, fresh: Version) -> MontageTold {
        let version = version_told(known);
        let newer = self.unseen.newer(known);
        let is_edited = version.is_none_or(|seen| self.unseen.is_edited_since(seen, fresh));
        // Монтаж показали, а план ещё считают: на диск он ходит в своём потоке.
        let plans = [
            known.frames.is_of_shown(),
            known.footage.is_of_shown(),
            known.proxies.is_of_shown(),
        ];
        let is_counted = plans.into_iter().all(|is_of_shown| is_of_shown);
        MontageTold {
            version,
            is_current: newer.is_none() && !is_edited && is_counted,
            not_assembled: newer.and_then(|newer| newer.lost),
        }
    }

    /// Рассказывает планам то, что изменилось не в монтаже: окно могли и свернуть, а кадра от него не дождаться.
    fn keep_plans_fresh(&self, now: &Situation<'_>) -> Option<FilmStyle> {
        let known = &now.memory.ahead;
        // Раньше просьб: отложенный отрезок прежнего проекта иначе заказали бы для нового.
        known.opens(now.open.project);
        known.preparing.limits_cache(now.settings.media.cache.limit);
        let style = known.writes_with(&now.settings.ahead);
        let grown = now.memory.objects.masks().grown();
        let mut before = self.grown.lock().unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *before, grown) != grown {
            known.frames.sources_arrived();
        }
        style
    }
}

/// Ответы о готовности теперь об этом монтаже, если окна, которое показало бы свой, нет.
fn is_asked_about(version: Version, underway: &Underway<'_>) {
    let known = &underway.tools().ahead.known;
    known.hears_of(underway.project(), |known| {
        known.preparing.is_asked_about(version);
    });
}

/// Каких кусков краёв не хватает. Сами за них берутся, только когда монтаж показывает окно.
fn lacking_edges(obstacles: Obstacles, objects: &ObjectMemory) -> Vec<EdgePart> {
    match obstacles.shows {
        Some(_) => objects.steady().lacking_edges(),
        None => Vec::new(),
    }
}

impl Craft for Prepare {
    type Input = PrepareInput;
    type Errand = PrepareErrand;

    fn described(&self) -> Described {
        Described {
            id: PREPARE,
            summary: "Готовит заранее то, без чего монтаж играет с заминками: края кадров, у которых убирают тряску, файлы без шума, с прибавленными деталями и с плавными кадрами, если клипы об этом просили, и лёгкие \
                      копии файлов, которые компьютер разбирает с трудом. С полем frames рисует готовые кадры отрезка. Не хватило места в кеше или масок, которые ещё делают, — работа кончается и говорит об этом в waits_for, а просьба ждёт дальше под номером request: служба вернётся к ней сама (cache.waiting, cache.forget). Открытое окно готовит нужное само, когда рука спокойна; \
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
        let version = (frozen.variant, frozen.revision);
        if let Some(frames) = input.frames {
            let request = Box::new(Request {
                variant: frozen.variant,
                input: frames.clone(),
                begun: None,
            });
            let (document, range) = frames.read(&frozen, asking.settings)?;
            let errand = PrepareErrand::Range {
                version,
                document: Box::new(document),
                range: Box::new(range),
                request,
                waits: self.urgent.waits(Drops::LightWork),
            };
            return Ok(Ordered::about(frozen, errand));
        }
        let errand = PrepareErrand::Asked {
            version,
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
        self.unseen.sees(&now.open.documents);
        let style = self.keep_plans_fresh(now);
        let mut documents = now.open.documents.iter();
        let Some(shown) = documents.find(|own| own.variant == now.open.shown) else {
            return Vec::new();
        };
        let look = self.unseen.look(now, shown).filter(|_| style.is_some());
        // Вместо замолчавшего окна их только что назвали заново.
        let obstacles = known.preparing.obstacles();
        if obstacles
            .shows
            .is_some_and(|project| project != now.open.project)
        {
            return Vec::new();
        }
        let lacking_edges = lacking_edges(obstacles, &now.memory.objects);
        let is_cache_full = known.preparing.is_cache_full(&now.memory.media.cache);
        let again = self.postponed(now, is_cache_full);
        let playhead = to_media_time(attention.looked_at().moment);
        let choice = Choice {
            known,
            rules: now.settings.ahead,
            obstacles,
            is_cache_full,
            drops: self.urgent.drops(),
            playhead,
            lacking_edges: &lacking_edges,
            style,
        };
        let begun = known.preparing.running();
        let begun = begun.map(|running| Piece::clone(&running.piece));
        let begun = begun.filter(|piece| choice.keeps(piece));
        let has_begun = begun.is_some();
        // Планы говорят ещё о прежнем монтаже: нового по ним не начинают.
        let rest = if look.is_none() {
            choice.pieces()
        } else {
            Vec::new()
        };
        let rest = rest.into_iter();
        let rest = rest.filter(|piece| Some(piece) != begun.as_ref());
        // Начатое называют первым: пока за него держатся, остальное лишь ждёт своей очереди.
        let pieces: Vec<_> = begun.iter().cloned().chain(rest).collect();
        let wanted = pieces.into_iter().enumerate().map(|(place, piece)| {
            let key = known.key_of(&piece);
            let piece = Arc::new(piece);
            let order = move || {
                // Кадрам нужен монтаж, каким он на экране: внутри графики, в своём виде и формате. Остальному хватит любого.
                let seen = known.frames.plan().document().map(Arc::clone);
                let document = seen.filter(|_| matches!(*piece, Piece::Frames(_)));
                let errand = PrepareErrand::Own {
                    document: document.unwrap_or_else(|| Arc::new(shown.document.clone())),
                    piece,
                    chosen_at: playhead,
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
        // Ради просьбы уступает и сборка: рука у них одна, а ждать покоя может только она.
        let look = look.filter(|_| self.urgent.drops().is_none());
        let look = look.map(|(key, look)| {
            let order = move || Ordered::ahead(shown.clone(), PrepareErrand::Look(Box::new(look)));
            Wanted::new(key, order)
        });
        again.into_iter().chain(wanted).chain(look).collect()
    }

    fn inputs(&self, _: &PrepareErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none(
            "готовое зависит от файла и от того, как его улучшают, и нужно любому монтажу, где он так виден, а кадры лежат под отпечатком того, что в них нарисовано",
        )
    }

    fn make(&self, errand: &PrepareErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        match errand {
            PrepareErrand::Look(look) => look.shows(&underway.tools().ahead.assembling, underway),
            PrepareErrand::Own {
                piece,
                document,
                chosen_at,
            } => {
                let obstacles = underway.tools().ahead.known.preparing.obstacles();
                let pace = pace_of(piece, obstacles, underway.settings().calm);
                let has_left = || self.has_left(piece, *chosen_at, underway);
                let mut say = |share: f32| underway.report(share);
                let mut helper = Helper::default();
                let how = (pace, Taken::ByItself(&has_left));
                match do_one((piece, document), how, &mut helper, underway, &mut say)? {
                    Ended::Lost(refusal) => Err(refusal),
                    // О такой неудаче не помнят: понадобится — возьмутся снова.
                    Ended::Swept => Err(Refusal::new(RefusalCode::Busy)),
                    // Чего ещё не хватает, скажет план.
                    Ended::Ready | Ended::Empty | Ended::TooEarly => Ok(Made::told(Map::new())),
                }
            }
            PrepareErrand::Asked {
                version, document, ..
            } => {
                is_asked_about(*version, underway);
                do_everything(document, underway)
            }
            PrepareErrand::Range {
                version,
                document,
                range,
                request,
                ..
            } => {
                is_asked_about(*version, underway);
                do_range((document, range), (None, request), underway)
            }
            PrepareErrand::Again { number, frozen, .. } => {
                let postponed = &underway.tools().ahead.known.postponed;
                let Some(request) = postponed.starts(*number) else {
                    // Сняли, пока работа ждала руки.
                    return Ok(Made::told(Map::new()));
                };
                let read = request.input.clone().read(frozen, underway.settings());
                let (document, range) = read.inspect_err(|_| {
                    // Монтаж стал короче или кадры выключили: ждать больше нечего.
                    postponed.is_over(*number);
                })?;
                is_asked_about((frozen.variant, frozen.revision), underway);
                do_range((&document, &range), (Some(*number), &request), underway)
            }
        }
    }

    /// Работа могла упасть посреди дела и ничего о нём не сказать. О кусках скажет план: он и так называет их недостающими.
    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        if !memory.ahead.postponed.is_lost(key) {
            self.unseen.is_lost(key, why);
        }
    }

    fn readings(&self) -> Vec<Telling> {
        vec![told::progress(), told::clips(), told::frames()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let known = &memory.ahead;
        // Раньше самих планов: досчитают их посреди ответа — он назовёт нынешнее прежним, а не наоборот.
        let montage = self.montage_told(known, (asked.frozen.variant, asked.frozen.revision));
        let footage = known.footage.plan();
        let mut items = match asked.query {
            CLIPS => clips_of(&footage, &known.preparing),
            FRAMES => frames_of(&known.frames.plan(), &known.preparing, &memory.media.cache),
            _ => {
                let steady = memory.objects.steady();
                let asked = steady.edges();
                let edges = EdgesTally {
                    undecided: asked.undecided,
                    ..known.edges.tally(&asked.parts, &steady.lacking_edges())
                };
                let mut totals = totals_of(&edges, &footage, &known.proxies.plan());
                totals.push(frames_total(&known.frames.plan()));
                totals
            }
        };
        items.iter_mut().for_each(|row| montage.is_told_in(row));
        Ok(Reading {
            items: Value::Array(items),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::session::works::{
            proof::{self, midst::Files},
            proof_kinds as kinds,
        };
        let film = crate::session::works::fake::spoken_film_with_music();
        let lacks = [
            kinds::PICTURE,
            kinds::NOTES,
            kinds::BESIDE_THE_FILM,
            kinds::SWAPPED_FILE,
            kinds::DRESSED_CLIPS,
            kinds::SPEECH,
            &[kinds::ANSWERS],
        ];
        proof::Stage::of(film, serde_json::json!({}), lacks)
            .reading(Files::OfTheFilm)
            .brought_by(super::trials::waits_for_room)
    }
}
