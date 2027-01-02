//! `stabilize.study`: измеряет, как шла камера, и придумывает по этому плавный путь.
//!
//! Берётся за это сама: тряску убирают у клипа, а не нажимают кнопку. Документа не меняет, а рассказывает ему, что узнала: по пути едут титры, маски и рамки, поэтому ответ
//! нужен всем.
//!
//! Дела у неё два. Измерить движение долго, зато зависит оно только от файла. Придумать по замеру путь — мгновение, и делают это на каждый шаг ползунка. Поэтому у замера своё
//! имя, и ползунок его не бросает: сменилась сила — сменилось только второе.
//!
//! Считают то, что одинаково, один раз, а отвечают каждому, кто спросил. Две ветки с разной силой у штатива ждут одного пути: сила для него ничего не значит. Пришла такая
//! ветка, когда ответ уже есть, — ей его просто рассказывают.
//!
//! Ответу перестают верить, когда очистили кеш или легли края, которых не хватало. Прежний путь тогда остаётся на экране, но не последним словом: подтвердить по нему правку
//! нельзя, пока не посчитают новый.
//!
//! Ролик заменили посреди замера — это не неудача клипа, а другое дело. Берутся за него сами, как только он перестал меняться ([`Replaced`](super::super::replaced)).
//!
//! Показу она не уступает: без пути клип не показать таким, каким он выйдет.
use super::{
    super::replaced::Rest,
    KnownSteady, Student,
    known::{Lost, Named, Outcome, OwnStudy, Print, is_told},
    progress::PathNumbers,
};
use crate::{
    engine::{
        ports::input,
        steady_making::{PrintedAsk, SteadyAsk, picture_of},
    },
    model::{
        ids::{ClipId, MediaId},
        knowledge::{Knowledge, Question, Told},
        project::Project,
        steadiness::{SteadyOrder, SteadyPicture, SteadyQuestion},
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
    error::{EngineError, NeuralFailure},
    steady::{Filmed, Steadied, SteadyBy},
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
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::Arc,
};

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
    ask: PrintedAsk,
    task: Task,
    frozen: Frozen,
    whose: Whose,
}

/// Что сделать.
enum Task {
    /// Только измерить это движение: путь придумают следующим делом.
    Measure(Print, Filmed),
    Answer,
    /// Ответ уже есть, но спросили о нём не все: рассказать остальным.
    Tell(Outcome),
    /// Этим ответам больше не верят. Пока считают новый, они годятся только для показа.
    Doubt(Vec<News>),
}

/// Что документ узнает: вопрос и ответ на него.
type News = (SteadyQuestion, Told<SteadyPicture>);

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

/// Одно дело и все, кому оно нужно.
struct Need<'a> {
    turn: Turn,
    ask: PrintedAsk,
    /// Пустым не бывает: первым стоит тот, из-за кого о деле узнали.
    askers: Vec<Asker<'a>>,
}

struct Asker<'a> {
    frozen: &'a Frozen,
    question: SteadyQuestion,
}

impl<'a> Asker<'a> {
    /// Что ему ответили окончательно: внешнее `None` — ещё ничего, внутреннее — убрать тряску не вышло.
    fn told(&self) -> Option<Option<&'a SteadyPicture>> {
        self.frozen
            .knowledge
            .steady_pictures()
            .settled(&self.question)
    }

    /// Показывать можно и дальше, верить — уже нет. Не вышло — и показывать нечего.
    fn doubt(&self) -> Option<News> {
        let told = self.told()?.cloned().map_or(Told::NotReady, Told::Rough);
        Some((self.question.clone(), told))
    }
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
            ask: ask_of(&frozen, input.clip)??.into(),
            task: Task::Answer,
            frozen: frozen.clone(),
            whose: Whose::Asked,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сначала то, что уже известно, потом пути, которым осталось мгновение, потом замеры. Везде первыми — те, которых ждёт чья-то правка, за ними то, что под рукой и на экране.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, StudyErrand>> {
        let steady = now.memory.objects.steady();
        let needs = needs_now(now);
        steady.names(now.open.project, needs.iter().map(Need::named).collect());
        let askers = needs.iter().flat_map(|need| &need.askers);
        let every: Arc<[_]> = askers.map(|asker| asker.question.clone()).collect();
        // Полку очистили или карты не нашлось — попытка уже другая.
        let tries = format!("{}-{}", steady.era(), steady.card_refusals());
        let replaced = steady.replaced();
        replaced.wakes(&now.memory.afresh);
        let films = needs.iter().filter_map(|need| filmed(&need.ask));
        replaced.only(
            films.map(|film| film.source.as_path()),
            now.settings.objects.files_checked_every,
        );
        let (mut news, mut answers, mut motions) = (Vec::new(), Vec::new(), Vec::new());
        let mut measured = HashSet::new();
        for need in needs {
            let print = need.ask.print();
            let whose = Whose::Own {
                is_in_hand: need.turn == Turn::InHand,
                every: Arc::clone(&every),
            };
            let attempt = format!("{print:016x}-{tries}-{}", steady.turn_of(print));
            if let Some(outcome) = steady.fresh(print) {
                let is_untold = |asker: &&Asker<'_>| !is_told(&outcome, asker.told());
                let untold: Vec<_> = need.askers.iter().filter(is_untold).collect();
                if let Some(first) = untold.first() {
                    let key = format!("tell-{attempt}-{:016x}", mark_of(&untold));
                    news.push(need.wanted(first.frozen, key, Task::Tell(outcome), whose));
                }
                continue;
            }
            // Пересчитывать всё равно не на чем: прежний ответ остаётся последним словом.
            if steady.lacks_card() {
                continue;
            }
            let doubted = need.askers.iter().filter(|asker| asker.told().is_some());
            let doubted: Vec<_> = doubted.collect();
            if let Some(first) = doubted.first() {
                let key = format!("doubt-{attempt}-{:016x}", mark_of(&doubted));
                let earlier = doubted.iter().filter_map(|asker| asker.doubt()).collect();
                news.push(need.wanted(first.frozen, key, Task::Doubt(earlier), whose));
                continue;
            }
            let rest =
                filmed(&need.ask).map_or(Rest::Untouched, |film| replaced.rest_of(&film.source));
            // Ролик ещё меняют: возьмутся, как только перестанут.
            let Some(mark) = rest.mark() else {
                continue;
            };
            let first = need.askers[0].frozen;
            let motion = need.ask.motion().zip(filmed(&need.ask));
            let motion = motion.filter(|(motion, _)| !steady.is_measured(*motion));
            if let Some((motion, filmed)) = motion {
                // Одно и то же движение ждут и разные просьбы: мерят его один раз.
                if measured.insert(motion) {
                    let key = format!("{MEASURE}{motion:016x}-{tries}{mark}");
                    let task = Task::Measure(motion, filmed.clone());
                    motions.push(need.wanted(first, key, task, whose));
                }
            } else {
                let key = format!("{ANSWER}{attempt}{mark}");
                answers.push(need.wanted(first, key, Task::Answer, whose));
            }
        }
        news.into_iter().chain(answers).chain(motions).collect()
    }

    /// Упавшее и зависшее само ничего не сказало. Об остальном работа рассказывает, а остановил её человек — он и решает, что дальше.
    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        let is_untold = matches!(
            why.reason.as_deref(),
            Some(reasons::CRASHED | reasons::JOB_SILENT)
        );
        if let Some(lost) = lost_by(key).filter(|_| is_untold) {
            let failure = EngineError::Neural(NeuralFailure {
                fault: None,
                reason: "счёт упал".to_owned(),
            });
            memory.objects.steady().is_given_up(lost, failure);
        }
    }

    /// Вход пути — сама просьба вместе с местами предмета, который держат, и файл. Вход замера — только файл, профиль и отрезок: ползунок и другой способ его не роняют. Остальной
    /// монтаж вправе меняться.
    fn inputs(&self, errand: &StudyErrand, document: &Project, _: &Knowledge) -> Inputs {
        let StudyErrand {
            ask, task, whose, ..
        } = errand;
        let (name, own) = match task {
            Task::Measure(motion, _) => ("motion", *motion),
            _ => ("path", ask.print()),
        };
        let is_needed = |other: &SteadyAsk| match (task, whose) {
            (Task::Measure(..), _) => other.motion() == Some(own),
            // Программе отвечают именно о том, о чём она просила, а служба — всем, кто ждёт того же пути.
            (_, Whose::Asked) => other.question == *ask.question(),
            (_, Whose::Own { .. }) => other.print() == own,
        };
        // Того, что под рукой, в документе и не искали: отпустят не там — ответ не понадобится, и только.
        let is_in_hand = matches!(
            whose,
            Whose::Own {
                is_in_hand: true,
                ..
            }
        );
        let source = ask.question().order.source;
        let is_asked =
            is_in_hand || SteadyAsk::all_about(document, source).any(|other| is_needed(&other));
        let own = is_asked.then(|| (name.to_owned(), own));
        Inputs::of(own).with_files(document.media_source(source))
    }

    fn make(&self, errand: &StudyErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let own = &underway.tools().objects;
        let steady = own.memory.steady();
        match &errand.task {
            Task::Tell(outcome) => return Ok(errand.answered(steady, outcome)),
            Task::Doubt(earlier) => {
                let told = Map::from_iter([errand.file(), ("doubted".to_owned(), json!(true))]);
                return Ok(errand.learned(earlier.clone(), told));
            }
            Task::Measure(..) | Task::Answer => {}
        }
        let visit = steady.card_visit();
        let student = (own.means.steady)(underway);
        let mut student = student.inspect_err(|_| steady.has_no_card(visit))?;
        if let Task::Measure(motion, filmed) = &errand.task {
            let mut work = steady.begin(underway.project(), *motion);
            let measured = measure(
                &mut *student,
                (*motion, filmed),
                (steady, &mut work),
                underway,
            );
            is_over(&measured)?;
            return Ok(Made::told(errand.told(measured.err().as_ref())));
        }
        let mut work = steady.begin(underway.project(), errand.ask.print());
        let outcome = errand.studied(&mut *student, (steady, &mut work), underway);
        is_over(&outcome)?;
        Ok(errand.answered(steady, &outcome))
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

/// Так начинаются ключи замера и ответа, а дальше идёт отпечаток того, о чём дело.
const MEASURE: &str = "measure-";
const ANSWER: &str = "answer-";

/// О чём было дело с этим ключом. `None` — ответ уже известен, и его лишь разносили.
fn lost_by(key: &str) -> Option<Lost> {
    let print = |own: &str| {
        let (print, _) = own.split_once('-')?;
        Print::from_str_radix(print, 16).ok()
    };
    let motion = key.strip_prefix(MEASURE).and_then(print);
    let answer = || key.strip_prefix(ANSWER).and_then(print);
    motion
        .map(Lost::Motion)
        .or_else(|| answer().map(Lost::Answer))
}

/// Всё, о чём просят открытые ветки и рука, по очереди: каждое дело один раз и вместе со всеми, кто его ждёт.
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
    let mut needs: Vec<Need<'a>> = Vec::new();
    let mut places = HashMap::new();
    for (turn, frozen, ask) in documents.iter().flat_map(of_document).chain(in_hand) {
        let is_awaited = turn != Turn::InHand && is_awaited(&ask);
        let turn = if is_awaited { Turn::Awaited } else { turn };
        let asker = Asker {
            frozen,
            question: ask.question.clone(),
        };
        let ask = PrintedAsk::from(ask);
        let place = *places.entry(ask.print()).or_insert(needs.len());
        let Some(need) = needs.get_mut(place) else {
            let askers = vec![asker];
            needs.push(Need { turn, ask, askers });
            continue;
        };
        // То, что есть и в документе, рука не присваивает: его входы сверяют с документом.
        if turn != Turn::InHand {
            need.turn = need.turn.min(turn);
        }
        need.askers.push(asker);
    }
    // Сортировка устойчивая: остальные остаются в порядке монтажа.
    needs.sort_by_key(|need| need.turn);
    needs
}

/// Кому рассказывают. Спросил ещё кто-то — рассказ уже другой, и прежний его не заменит.
fn mark_of(askers: &[&Asker<'_>]) -> u64 {
    let mut mark = DefaultHasher::new();
    for asker in askers {
        format!("{:?}", asker.question).hash(&mut mark);
    }
    mark.finish()
}

impl Need<'_> {
    fn named(&self) -> Named {
        Named {
            ask: self.ask.clone(),
            print: self.ask.print(),
            motion: self.ask.motion(),
            questions: self.askers.iter().map(|own| own.question.clone()).collect(),
        }
    }

    /// Дело для этой ветки: по её документу его и сверяют, и отвечают.
    fn wanted<'a>(
        &self,
        frozen: &'a Frozen,
        key: String,
        task: Task,
        whose: Whose,
    ) -> Wanted<'a, StudyErrand> {
        let ask = self.ask.clone();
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
    ) -> Outcome {
        let motion = self.ask.motion().zip(filmed(&self.ask));
        match (motion, &self.whose) {
            (Some((motion, filmed)), Whose::Asked) => {
                measure(student, (motion, filmed), (steady, &mut *work), underway)?;
            }
            (Some((motion, _)), Whose::Own { .. }) => {
                if let Some(failure) = steady.why_not_measured(motion) {
                    work.answered(self.ask.print(), Err(failure.clone()));
                    return Err(failure);
                }
            }
            (None, _) => {}
        }
        let mut watch = |share| goes_on(work, underway, share);
        let studied = student.answer(self.ask.need(), &mut watch);
        tell_owner(studied.as_ref().err());
        let outcome = studied.as_ref().map(|own| Arc::clone(&own.steadied));
        let outcome = outcome.map_err(Clone::clone);
        if outcome
            .as_ref()
            .err()
            .is_none_or(|why| is_final(why, steady, underway))
        {
            work.answered(self.ask.print(), studied);
        }
        outcome
    }

    fn file(&self) -> (String, Value) {
        let source: MediaId = self.ask.question().order.source;
        ("media".to_owned(), json!(source.name()))
    }

    /// Рассказ: о каком файле речь и вышло ли.
    fn told(&self, failure: Option<&EngineError>) -> Map<String, Value> {
        let mut told = Map::from_iter([
            self.file(),
            ("studied".to_owned(), json!(failure.is_none())),
        ]);
        let refusal =
            failure.map(|error| ("refusal".to_owned(), json!(input::engine_failed(error))));
        told.extend(refusal);
        told
    }

    /// Ответ для всех, кто спрашивает о том же прямо сейчас: пока считали, вопросов могло стать больше.
    fn answered(&self, steady: &KnownSteady, outcome: &Outcome) -> Made {
        let mut askers = steady.askers_of(self.ask.print());
        if !askers.contains(self.ask.question()) {
            askers.push(self.ask.question().clone());
        }
        let picture = outcome
            .as_ref()
            .ok()
            .map(|path| picture_of(Arc::clone(path)));
        let news = askers.into_iter();
        let news = news.map(|question| (question, Told::Exact(picture.clone())));
        let mut told = self.told(outcome.as_ref().err());
        if let Ok(path) = outcome {
            told.insert("path".to_owned(), json!(numbers_of(path)));
        }
        self.learned(news.collect(), told)
    }

    /// Документ узнаёт эти новости.
    fn learned(&self, news: Vec<News>, told: Map<String, Value>) -> Made {
        let seen = &self.frozen.knowledge;
        let questions: Vec<_> = news.iter().map(|(question, _)| question.clone()).collect();
        let known = seen.steady_pictures().clone();
        let pictures = news
            .into_iter()
            .fold(known, |known, (question, told)| known.with(question, told));
        let pictures = match &self.whose {
            // О том, что нужно остальным, просьба не знает.
            Whose::Asked => pictures,
            // Кто спросил уже после заказа, в его списке не стоит.
            Whose::Own { every, .. } => pictures.only_for(&[every, &*questions].concat()),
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
    (steady, work): (&KnownSteady, &mut OwnStudy),
    underway: &Underway<'_>,
) -> Result<(), EngineError> {
    let measured = student.measure(filmed, &mut |share| goes_on(work, underway, share));
    let failure = measured.as_ref().err();
    if failure.is_none_or(|why| is_final(why, steady, underway)) {
        tell_owner(failure);
        work.measured(motion, failure.cloned());
    }
    measured
}

/// Итог ли это. Велели бросить — нет. Ролик заменили посреди дела — тоже нет: перестанут его менять, и за него возьмутся снова.
fn is_final(why: &EngineError, steady: &KnownSteady, underway: &Underway<'_>) -> bool {
    match why {
        EngineError::Cancelled => false,
        EngineError::SourceChanged(film) => {
            let every = underway.settings().objects.files_checked_every;
            !steady.replaced().note(film, every)
        }
        _ => true,
    }
}

/// Рассказывает о доле и отвечает, нужно ли дело ещё.
fn goes_on(work: &mut OwnStudy, underway: &Underway<'_>, share: f32) -> bool {
    work.report(share);
    underway.report_in_loop(share);
    !underway.should_stop()
}

/// Дело не кончено, и помнить о нём нечего: велели бросить или заменили ролик.
fn is_over<T>(outcome: &Result<T, EngineError>) -> Result<(), Refusal> {
    match outcome {
        Err(EngineError::Cancelled) => Err(left()),
        Err(why @ EngineError::SourceChanged(_)) => Err(input::engine_failed(why)),
        _ => Ok(()),
    }
}

/// Что надо измерить по кадрам. `None` — нечего: где был предмет, уже известно.
fn filmed(ask: &PrintedAsk) -> Option<&Filmed> {
    match &ask.need().by {
        SteadyBy::Camera(filmed) => Some(filmed),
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
