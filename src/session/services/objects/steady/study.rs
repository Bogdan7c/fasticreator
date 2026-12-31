//! `stabilize.study`: измеряет, как шла камера, и придумывает по этому плавный путь.
//!
//! Берётся за это сама: тряску убирают у клипа, а не нажимают кнопку. Документа не меняет, а рассказывает ему, что узнала: по пути едут титры, маски и рамки, поэтому ответ
//! нужен всем.
//!
//! Дела у неё два. Измерить движение долго, зато зависит оно только от файла. Придумать по замеру путь — мгновение, и делают это на каждый шаг ползунка. Поэтому у замера своё
//! имя, и ползунок его не бросает: сменилась сила — сменилось только второе.
//!
//! Показу она не уступает: без пути клип не показать таким, каким он выйдет.
use super::{
    KnownSteady, Student,
    known::{OwnStudy, Print},
    progress::PathNumbers,
};
use crate::{
    engine::{
        ports::input,
        steady_making::{SteadyAsk, picture_of},
    },
    model::{
        ids::{ClipId, MediaId},
        knowledge::{Knowledge, Question, Told},
        project::Project,
        steadiness::{SteadyOrder, SteadyQuestion},
    },
    session::works::{
        craft::{
            About, Answers, Asking, Craft, Described, Inputs, Made, Occupation, Ordered,
            SignsOfLife, Telling, Wanted,
        },
        standing::Situation,
        tools::Memory,
        underway::{Underway, left},
    },
};
use kernel::{Frozen, Reading, ReadingAsked, reasons};
use media_engine::{
    error::EngineError,
    steady::{Filmed, Steadied, SteadyBy, Studied},
};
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
use serde_json::{Map, Value, json};
use std::{collections::HashSet, sync::Arc};

pub const STUDY: &str = "stabilize.study";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StudyInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
    /// Клип, у которого убирают тряску. У кусков одного ролика, которые стоят вплотную, путь один.
    clip: Ref<ClipId>,
}

pub struct StudyErrand {
    ask: SteadyAsk,
    task: Task,
    frozen: Frozen,
    whose: Whose,
}

/// Что сделать.
enum Task {
    /// Только измерить это движение: путь придумают следующим делом.
    Measure(Print, Filmed),
    Answer,
}

/// Кому это понадобилось.
enum Whose {
    /// Просила программа: прежней неудаче не верят и пробуют снова.
    Asked,
    /// Служба взялась сама. Вместе с ответом она забывает те, о которых больше никто не спрашивает.
    Own {
        /// Просит то, что под рукой: в документе этой просьбы ещё нет.
        is_in_hand: bool,
        every: Arc<[SteadyQuestion]>,
    },
}

pub(in crate::session) struct Study;

/// Просьба этого клипа, в каком бы монтаже он ни стоял. Внешнее `None` — клипа нет, внутреннее — тряску у него не убирают.
fn order_of(document: &Project, clip: ClipId) -> Option<Option<SteadyOrder>> {
    let montages = document.sequences();
    let mut tracks = montages.flat_map(|(_, montage)| montage.tracks());
    tracks.find_map(|track| Some(track.steady_order_of(track.clip(clip)?)))
}

/// Просьба этого клипа для движка. Внешний отказ — клип назван не так, внутренний — считать у него нечего.
pub(super) fn ask_of(
    frozen: &Frozen,
    clip: Ref<ClipId>,
) -> Result<Result<SteadyAsk, Refusal>, Refusal> {
    let names = input::no_names();
    let around = Around::new(&frozen.document, &names, &frozen.knowledge);
    let clip = input::field(clip, &around, "clip")?;
    let refused = |code, reason: &str| {
        let refusal = Refusal::new(code).because(reason).in_field("clip");
        refusal.with("clip", clip.name())
    };
    let order = order_of(&frozen.document, clip);
    let order = order.ok_or_else(|| refused(RefusalCode::NotFound, CLIP_NOT_FOUND))?;
    let Some(order) = order else {
        return Ok(Err(refused(
            RefusalCode::NotAllowedHere,
            reasons::CLIP_NOT_STEADIED,
        )));
    };
    let ask = SteadyAsk::of(&frozen.document, &order);
    Ok(ask.ok_or_else(|| {
        let refusal = refused(RefusalCode::NotFound, reasons::MEDIA_FILE_MISSING);
        refusal.with("media", order.source.name())
    }))
}

/// Чья очередь: сначала те, без кого чужая правка не пройдёт, потом то, что видно.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    Awaited,
    InHand,
    Shown,
    Elsewhere,
}

struct Need<'a> {
    turn: Turn,
    frozen: &'a Frozen,
    ask: SteadyAsk,
    print: Print,
}

impl Craft for Study {
    type Input = StudyInput;
    type Errand = StudyErrand;

    fn described(&self) -> Described {
        Described {
            id: STUDY,
            summary: "Изучает, как шла камера, и убирает тряску у клипа, у которого это включено. Само это начинается без просьб; просьба ставит клип первым и пробует снова, если в \
                      прошлый раз не вышло. Как идёт каждый, говорит stabilize.progress. Итог — вышло ли и насколько пришлось приблизить картинку, чтобы не было видно краёв: не за что было \
                      зацепиться — тоже ответ, клип тогда показывают, как он снят.",
            doing: "Studying the camera",
            occupation: Occupation::Ahead("steady"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                reasons::CLIP_NOT_STEADIED,
                reasons::MEDIA_FILE_MISSING,
                reasons::ENGINE_NOT_HERE,
            ],
        }
    }

    fn variant_of(&self, input: &StudyInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: StudyInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<StudyErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let errand = StudyErrand {
            ask: ask_of(&frozen, input.clip)??,
            task: Task::Answer,
            frozen: frozen.clone(),
            whose: Whose::Asked,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сначала пути, которым осталось мгновение, потом замеры. И в тех и в других первыми — те, которых ждёт чья-то правка, за ними то, что под рукой и на экране.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, StudyErrand>> {
        let steady = now.memory.objects.steady();
        let needs = needs_now(now);
        let asks: Vec<_> = needs.iter().map(|need| &need.ask).collect();
        steady.names(now.open.project, &asks);
        if steady.lacks_card() {
            return Vec::new();
        }
        let every: Arc<[_]> = asks.iter().map(|ask| ask.question.clone()).collect();
        let era = steady.era();
        let (mut answers, mut motions) = (Vec::new(), Vec::new());
        let mut measured = HashSet::new();
        for need in needs {
            let known = need.frozen.knowledge.steady_pictures();
            let told = known.settled(&need.ask.question);
            if told.is_some_and(|told| steady.is_fresh(need.print, told)) {
                continue;
            }
            let motion = need.ask.motion().zip(filmed(&need.ask));
            let motion = motion.filter(|(motion, _)| !steady.is_measured(*motion));
            let whose = Whose::Own {
                is_in_hand: need.turn == Turn::InHand,
                every: Arc::clone(&every),
            };
            if let Some((motion, filmed)) = motion {
                // Одно и то же движение ждут и разные просьбы: мерят его один раз.
                if measured.insert(motion) {
                    let key = format!("measure-{motion:016x}-{era}");
                    let task = Task::Measure(motion, filmed);
                    motions.push(need.wanted(key, task, whose));
                }
            } else {
                let turn = steady.turn_of(need.print);
                let key = format!("answer-{:016x}-{era}-{turn}", need.print);
                answers.push(need.wanted(key, Task::Answer, whose));
            }
        }
        answers.extend(motions);
        answers
    }

    /// Вход — сама просьба вместе с путём предмета, который держат, и файл. Остальной монтаж вправе меняться.
    fn inputs(&self, errand: &StudyErrand, document: &Project, _: &Knowledge) -> Inputs {
        let StudyErrand { ask, whose, .. } = errand;
        // Того, что под рукой, в документе и не искали: отпустят не там — ответ не понадобится, и только.
        let is_in_hand = matches!(
            whose,
            Whose::Own {
                is_in_hand: true,
                ..
            }
        );
        let is_asked = is_in_hand || document.steady_questions().contains(&ask.question);
        let own = is_asked.then(|| ("path".to_owned(), ask.print()));
        Inputs::of(own).with_files(document.media_source(ask.question.order.source))
    }

    fn make(&self, errand: &StudyErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let own = &underway.tools().objects;
        let steady = own.memory.steady();
        let student = (own.means.steady)(underway);
        let mut student = student.inspect_err(|_| steady.has_no_card())?;
        let print = errand.ask.print();
        let (path, told) = match &errand.task {
            Task::Measure(motion, filmed) => {
                let mut work = steady.begin(*motion);
                let measured = measure(&mut *student, (*motion, filmed), &mut work, underway);
                is_over(&measured)?;
                return Ok(Made::told(errand.told(measured.err().as_ref())));
            }
            Task::Answer => {
                let mut work = steady.begin(print);
                let studied = errand.studied(&mut *student, (steady, &mut work), underway);
                is_over(&studied)?;
                let mut told = errand.told(studied.as_ref().err());
                let path = studied.as_ref().ok().map(|own| Arc::clone(&own.steadied));
                if let Some(path) = &path {
                    told.insert("path".to_owned(), json!(numbers_of(path)));
                }
                work.answered(print, studied);
                (path, told)
            }
        };
        Ok(errand.learned(path, told))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![super::progress::described()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        super::progress::read(asked, memory.objects.steady())
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::services::objects::trials::study()
    }
}

/// Всё, о чём просят открытые ветки и рука, каждое один раз и по очереди.
fn needs_now<'a>(now: &Situation<'a>) -> Vec<Need<'a>> {
    let documents = &now.open.documents;
    let is_shown = |frozen: &Frozen| frozen.variant == now.open.shown;
    let of_document = |frozen: &'a Frozen| {
        let turn = if is_shown(frozen) {
            Turn::Shown
        } else {
            Turn::Elsewhere
        };
        let asks = SteadyAsk::all_of(&frozen.document).into_iter();
        asks.map(move |ask| (turn, frozen, ask))
    };
    let held = now.memory.objects.steady().in_hand(now.open.project);
    let shown = documents.iter().find(|frozen| is_shown(frozen));
    let in_hand = shown.into_iter().flat_map(|frozen| {
        let asks = held.iter().cloned();
        asks.map(move |ask| (Turn::InHand, frozen, ask))
    });
    let is_awaited = |ask: &SteadyAsk| {
        let own = &ask.question.order;
        now.open.awaited.iter().any(|question| {
            matches!(question, Question::Camera { source, span }
                if (*source, *span) == (own.source, own.span))
        })
    };
    // То, что есть и в документе, рука не присваивает: его входы сверяют с документом.
    let needs = documents.iter().flat_map(of_document).chain(in_hand);
    let needs = needs.map(|(turn, frozen, ask)| Need {
        turn: if turn != Turn::InHand && is_awaited(&ask) {
            Turn::Awaited
        } else {
            turn
        },
        frozen,
        print: ask.print(),
        ask,
    });
    let mut known = HashSet::new();
    let mut needs: Vec<_> = needs.filter(|need| known.insert(need.print)).collect();
    // Сортировка устойчивая: остальные остаются в порядке монтажа.
    needs.sort_by_key(|need| need.turn);
    needs
}

impl<'a> Need<'a> {
    fn wanted(self, key: String, task: Task, whose: Whose) -> Wanted<'a, StudyErrand> {
        let Self { frozen, ask, .. } = self;
        Wanted::new(key, move || {
            let errand = StudyErrand {
                ask,
                task,
                frozen: frozen.clone(),
                whose,
            };
            Ordered::ahead(frozen.clone(), errand)
        })
    }
}

impl StudyErrand {
    /// Придумывает путь. Своё дело служба начинает с готовым замером, удался он или нет, а просьба пришла и без него: прежней неудаче не верят и мерят снова.
    fn studied(
        &self,
        student: &mut dyn Student,
        (steady, work): (&KnownSteady, &mut OwnStudy),
        underway: &Underway<'_>,
    ) -> Result<Studied, EngineError> {
        let motion = self.ask.motion().zip(filmed(&self.ask));
        match (motion, &self.whose) {
            (Some((motion, filmed)), Whose::Asked) => {
                measure(student, (motion, &filmed), work, underway)?;
            }
            (Some((motion, _)), Whose::Own { .. }) => {
                if let Some(failure) = steady.why_not_measured(motion) {
                    return Err(failure);
                }
            }
            (None, _) => {}
        }
        let mut watch = |share| goes_on(work, underway, share);
        let studied = student.answer(&self.ask.need, &mut watch);
        tell_owner(studied.as_ref().err());
        studied
    }

    /// Рассказ: о каком файле речь и вышло ли.
    fn told(&self, failure: Option<&EngineError>) -> Map<String, Value> {
        let source: MediaId = self.ask.question.order.source;
        let mut told = Map::from_iter([
            ("media".to_owned(), json!(source.name())),
            ("studied".to_owned(), json!(failure.is_none())),
        ]);
        let refusal =
            failure.map(|error| ("refusal".to_owned(), json!(input::engine_failed(error))));
        told.extend(refusal);
        told
    }

    /// Ответ, который узнаёт документ. `None` — убрать тряску не вышло: клип показывают, как он снят.
    fn learned(&self, path: Option<Arc<Steadied>>, told: Map<String, Value>) -> Made {
        let seen = &self.frozen.knowledge;
        let answer = Told::Exact(path.map(picture_of));
        let pictures = seen.steady_pictures();
        let pictures = pictures.with(self.ask.question.clone(), answer);
        let pictures = match &self.whose {
            // О том, что нужно остальным, просьба не знает.
            Whose::Asked => pictures,
            Whose::Own { every, .. } => pictures.only_for(every),
        };
        Made::learned(Answers {
            seen: seen.clone(),
            known: seen.with_steady_pictures(pictures),
            told,
        })
    }
}

/// Измеряет движение и запоминает, вышло ли: неудача — тоже итог, и её узнают все, кто этого движения ждал.
fn measure(
    student: &mut dyn Student,
    (motion, filmed): (Print, &Filmed),
    work: &mut OwnStudy,
    underway: &Underway<'_>,
) -> Result<(), EngineError> {
    let measured = student.measure(filmed, &mut |share| goes_on(work, underway, share));
    if measured != Err(EngineError::Cancelled) {
        tell_owner(measured.as_ref().err());
        work.measured(motion, measured.clone().err());
    }
    measured
}

/// Рассказывает о доле и отвечает, нужно ли дело ещё.
fn goes_on(work: &mut OwnStudy, underway: &Underway<'_>, share: f32) -> bool {
    work.report(share);
    underway.report_in_loop(share);
    !underway.should_stop()
}

/// Велели бросить — это не итог, и помнить о нём нечего.
fn is_over<T>(outcome: &Result<T, EngineError>) -> Result<(), Refusal> {
    match outcome {
        Err(EngineError::Cancelled) => Err(left()),
        _ => Ok(()),
    }
}

/// Что надо измерить по кадрам. `None` — нечего: где был предмет, уже известно.
fn filmed(ask: &SteadyAsk) -> Option<Filmed> {
    match &ask.need.by {
        SteadyBy::Camera(filmed) => Some(filmed.clone()),
        SteadyBy::Object { .. } => None,
    }
}

/// Подробности с путями остаются владельцу.
fn tell_owner(failure: Option<&EngineError>) {
    if let Some(error) = failure.filter(|error| **error != EngineError::Cancelled) {
        eprintln!("Тряска не убрана: {error}");
    }
}

/// Числа готового пути для программ.
pub(super) fn numbers_of(path: &Steadied) -> PathNumbers {
    PathNumbers {
        zoom: Some(path.zoom()),
        hold_zoom: path.hold_zoom(),
        unseen: Some(path.unseen()),
    }
}
