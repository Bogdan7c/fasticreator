//! Как делают то, что готовят впрок: одно дело и всё, чего не хватает монтажу, одно за другим.
use super::{
    KnownAhead,
    edges::EdgesTally,
    helper::{self, Done, Helper, MadeFrom, Pace, Watch},
    pieces::{Materials, Piece},
    shelf_news::ShelfNews,
    told::totals_of,
    tries::not_written,
    turns::Preparing,
};
use crate::{
    cache_making::Shelved,
    engine::{
        ahead::{
            edges,
            footage::{FileFrames, FootageJob, FootagePlan},
            frames::FrameJob,
            proxies::{ProxyJob, ProxyPlan},
            timeline_of,
        },
        cache_gate::Writing,
        cache_kind::CacheKind,
        helper_channel::{HelperFailure, Skipped},
        refusal::EngineRefusal,
        shelves::Shelves,
        to_media_time,
    },
    model::project::Project,
    session::works::{
        craft::Made,
        underway::{Underway, left},
    },
};
use kernel::reasons;
use media_engine::{
    detail::DetailLook,
    films::{FilmFormat, FilmStyle},
    steady::EdgePart,
    time::{MediaRange, MediaTime},
    timeline::Timeline,
};
use protocol::{Refusal, RefusalCode};
use serde_json::{Map, Value};
use std::{
    collections::HashSet,
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::Duration,
};

/// Как часто смотреть, составлен ли план: считает его соседний поток.
pub(super) const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// Окно говорит, чем помощник занят и сколько осталось.
struct Seen<'a> {
    preparing: &'a Preparing,
    piece: &'a Arc<Piece>,
    taken: Taken<'a>,
}

/// Кто взялся за кусок.
#[derive(Clone, Copy)]
pub(super) enum Taken<'a> {
    /// О нём просят: делают, куда бы человек ни смотрел.
    Asked,
    /// Служба взялась сама. Отвечает, выбрала бы она теперь другое.
    ByItself(&'a dyn Fn() -> bool),
}

impl Watch for Seen<'_> {
    fn begins(&self) {
        self.preparing.begins(self.piece);
    }

    fn holds(&self, is_held: bool) {
        self.preparing.holds(is_held);
    }

    fn is_overtaken(&self) -> bool {
        match self.taken {
            Taken::Asked => false,
            Taken::ByItself(has_left) => has_left(),
        }
    }
}

impl Drop for Seen<'_> {
    fn drop(&mut self) {
        self.preparing.ends();
    }
}

/// Чем кончилось одно дело.
#[derive(Debug)]
pub(super) enum Ended {
    Ready,
    /// В этом месте ничего не нарисовано, и писать нечего.
    Empty,
    /// Рано: в кадре не всё посчитано. Досчитают — это будет уже другой кадр.
    TooEarly,
    /// То, из чего рисуют, убрали из-под рук. Решать о нём будут заново.
    Swept,
    /// Не вышло, и повторять тем же способом незачем.
    Lost(Refusal),
}

/// Делает одно дело и рассказывает памяти, что вышло. Отказ — работу остановили.
pub(super) fn do_one(
    (piece, document): (&Arc<Piece>, &Project),
    (pace, taken): (Pace, Taken<'_>),
    helper: &mut Helper,
    underway: &Underway<'_>,
    say: &mut dyn FnMut(f32),
) -> Result<Ended, Refusal> {
    let tools = underway.tools();
    let known = &tools.ahead.known;
    let settings = underway.settings();
    // Раньше задания: перепишут файл посреди дела — отказ будет о прежнем.
    let edition = known.edition_of(piece);
    let kept = tools.workshop.for_file()?.shelves;
    let kept = kept.improving(settings.looks);
    let task = piece.task(&Materials {
        document,
        shelves: &kept,
        proxies: &settings.proxies,
    });
    let task = match task {
        Ok(task) => task,
        Err(reason) => {
            let failure = HelperFailure::from(reason);
            lost((piece, edition), &failure, underway);
            return Ok(Ended::Lost(not_made(piece, &failure)));
        }
    };
    let seen = Seen {
        preparing: &known.preparing,
        piece,
        taken,
    };
    loop {
        let before = eras_of(piece, underway);
        let mut tell = |share: f32| {
            known.preparing.did(share);
            say(share);
        };
        let made_from = MadeFrom {
            shelves: eras(piece.made_from().iter().copied(), underway),
            masks: tools.objects.memory().masks().grown(),
        };
        helper.works_from(made_from, underway);
        let made = match helper::make(underway, helper, &task, pace, &seen, &mut tell) {
            // Помощник не завёлся. Больше этого дела не просят, иначе за ним стояло бы всё остальное.
            Err(refusal) if refusal.reason.as_deref() == Some(reasons::HELPER_NOT_STARTED) => {
                let failure = HelperFailure::from("The helper did not start".to_owned());
                lost((piece, edition), &failure, underway);
                return Ok(Ended::Lost(refusal));
            }
            made => made?,
        };
        let timing = known.preparing.ends();
        let was_cleared = || eras_of(piece, underway) != before;
        match made {
            Ok(Done::Skipped(Skipped::Empty)) => return Ok(Ended::Empty),
            Ok(Done::Skipped(Skipped::TooEarly)) => return Ok(Ended::TooEarly),
            Ok(Done::Written) => {
                // Пока смотрят и рассказывают, полку не чистят. Почистили раньше — готового уже нет, и делают снова.
                let Some(_writing) = hold_shelf(piece, underway) else {
                    return Err(left());
                };
                if piece.shelf().is_some() {
                    // Диск от готового заполняется быстро.
                    tools.media.memory.cache.has_grown();
                }
                if arrived(piece, &kept, underway) || !was_cleared() {
                    let files = FileFrames::of(document);
                    let effort = effort_of(piece, |file, look| files.detail_effort(file, look));
                    if let (Some(timing), Some(effort)) = (timing, effort) {
                        known.detail_pace.learn(effort, timing);
                    }
                    return Ok(Ended::Ready);
                }
            }
            // Из-под рук убрали то, из чего он делал: ни файл, ни формат не виноваты. Кадры без этих плёнок были бы уже другими, и решать о них будут заново.
            Err(_) if was_cleared() => {
                if matches!(**piece, Piece::Frames(_) | Piece::UnseenFrames(_)) {
                    return Ok(Ended::Swept);
                }
            }
            Err(failure) => {
                lost((piece, edition), &failure, underway);
                return Ok(Ended::Lost(not_made(piece, &failure)));
            }
        }
    }
}

/// Номера всех полок, до которых есть дело. Стали другими — их чистили.
fn eras_of(piece: &Piece, underway: &Underway<'_>) -> Vec<u64> {
    let shelves = piece.made_from().iter().copied().chain(piece.shelf());
    eras(shelves, underway)
}

fn eras(shelves: impl Iterator<Item = CacheKind>, underway: &Underway<'_>) -> Vec<u64> {
    let gates = &underway.tools().ahead.gates;
    shelves.map(|shelf| gates.era(shelf)).collect()
}

pub(super) fn is_cache_full(underway: &Underway<'_>) -> bool {
    let tools = underway.tools();
    let preparing = &tools.ahead.known.preparing;
    preparing.is_cache_full(&tools.media.memory.cache)
}

/// `None` — велели остановиться раньше, чем полка освободилась.
fn hold_shelf(piece: &Piece, underway: &Underway<'_>) -> Option<Option<Writing>> {
    let gates = &underway.tools().ahead.gates;
    match piece.shelf() {
        None => Some(None),
        Some(shelf) => gates.write(shelf, &|| underway.should_stop()).map(Some),
    }
}

/// Рассказывает о готовом всем, кто его ждёт. Ответ — лежит ли оно на самом деле.
fn arrived(piece: &Piece, kept: &Shelves, underway: &Underway<'_>) -> bool {
    let tools = underway.tools();
    let known = &tools.ahead.known;
    match piece {
        Piece::Edges(part, _) => ShelfNews::of(tools).has_come(&Shelved::Edges(part.clone()), kept),
        Piece::Footage(job, _) => ShelfNews::of(tools).has_come(&Shelved::from(job), kept),
        Piece::Proxy(ProxyJob::Weigh { source, .. }) => {
            known.proxies.weighed(source);
            true
        }
        Piece::Proxy(ProxyJob::Make { part, .. }) => {
            known.proxies.arrived(part);
            known.proxies.shelf().has(part)
        }
        Piece::Frames(FrameJob::Render(shelf, order)) => {
            known.frames.arrived(*shelf, order.print);
            known.frames.shelves().of(*shelf).has(order.print)
        }
        Piece::Frames(FrameJob::Weigh { parts, shown }) => {
            let prints = parts.iter().map(|(_, print)| *print);
            known.frames.weighed(prints.collect(), shown.seen());
            true
        }
        Piece::UnseenFrames(own) => {
            known.frames.look_at(own.shelf);
            true
        }
    }
}

/// Запоминает, что не вышло: от этого зависит, чего ещё не хватает. Вместе с делом называют версию файла, по которой работали.
fn lost((piece, edition): (&Piece, u64), failure: &HelperFailure, underway: &Underway<'_>) {
    let known = &underway.tools().ahead.known;
    if let Some(format) = piece.written_by() {
        // Формат — дело видеокарты, а не проекта.
        suspect(format, failure, underway);
    }
    known.hears_of(underway.project(), |known| {
        known.fails_with(piece, edition, || remember(piece, failure, known));
    });
}

fn remember(piece: &Piece, failure: &HelperFailure, known: &KnownAhead) {
    match piece {
        Piece::Edges(part, style) => {
            let source = part.source.display();
            eprintln!("Края {source} не достроены: {failure:?}");
            known.edges.lost(part, style.format);
        }
        Piece::Footage(job, style) => {
            let source = job.source().display();
            eprintln!("{:?} для {source} не вышло: {failure:?}", job.kind());
            known.footage.lost(job, style.format, failure);
        }
        Piece::Proxy(ProxyJob::Weigh { source, .. }) => {
            eprintln!("Файл {} не измерен: {failure:?}", source.display());
            known.proxies.weighed(source);
        }
        Piece::Proxy(ProxyJob::Make { part, recipe }) => {
            eprintln!("Копия {} не готова: {failure:?}", part.source.display());
            let (part, recipe) = (part.clone(), recipe.clone());
            known.proxies.lost(part, recipe, failure.clone());
        }
        Piece::Frames(FrameJob::Render(shelf, order)) => {
            eprintln!(
                "Кадры {shelf:?} куска {} не готовы: {failure:?}",
                order.part
            );
            known.frames.lost(order.print, order.style.format);
        }
        Piece::Frames(FrameJob::Weigh { parts, shown }) => {
            // Что успело взвеситься, лежит на диске, а об остальном узнают при проигрывании.
            eprintln!("Кадры не взвешены: {failure:?}");
            let prints = parts.iter().map(|(_, print)| *print);
            known.frames.weighed(prints.collect(), shown.seen());
        }
        Piece::UnseenFrames(own) => {
            eprintln!(
                "Кадры {:?} куска {} не готовы: {failure:?}",
                own.shelf, own.part
            );
        }
    }
}

/// Виноват может быть и сам формат видеокарты: проба это покажет, и автоматика возьмёт другой. Беду, которая названа и формата не касается, на него не валят.
fn suspect(format: FilmFormat, failure: &HelperFailure, underway: &Underway<'_>) {
    let is_about_writing = match failure {
        HelperFailure::Told(_) => true,
        HelperFailure::Engine(why) => matches!(
            why,
            EngineRefusal::NotWritten | EngineRefusal::GraphicsCard | EngineRefusal::HelperSilent
        ),
        HelperFailure::MissingFiles(_) => false,
    };
    if is_about_writing {
        underway.tools().ahead.known.films.suspect(format);
    }
}

/// Слова помощника остаются хозяину, а программе — вид беды.
fn not_made(piece: &Piece, failure: &HelperFailure) -> Refusal {
    if matches!(piece, Piece::Proxy(_)) {
        return not_written(failure);
    }
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::PIECE_NOT_WRITTEN);
    match failure.name() {
        Some(why) => refusal.with("why", why),
        None => refusal,
    }
}

/// Труд одного куска с деталями. `None` — дело не о них, или о файле ничего не известно.
pub fn effort_of(
    piece: &Piece,
    detail_effort: impl Fn(&Path, DetailLook) -> Option<f64>,
) -> Option<f64> {
    let Piece::Footage(FootageJob::Detail(part), _) = piece else {
        return None;
    };
    detail_effort(&part.source, part.look)
}

/// Готовит всё, чего не хватает этому монтажу, одно за другим: сперва края, потом улучшенные файлы, потом лёгкие копии.
pub(super) fn do_everything(document: &Project, underway: &Underway<'_>) -> Result<Made, Refusal> {
    let work = Work::of(document, None, underway)?;
    let Some(work) = work.filter(|work| !work.montage.footage().is_empty()) else {
        // Файлов в кадре нет — готовить нечего, и видеокарта ни к чему.
        return Ok(told(totals_of(
            &EdgesTally::default(),
            &FootagePlan::default(),
            &ProxyPlan::default(),
        )));
    };
    let lacking = || {
        let (mut pieces, edges) = work.edges()?;
        let (improved, footage) = work.footage()?;
        let (copies, proxies) = work.copies()?;
        pieces.extend(improved);
        pieces.extend(copies);
        Ok((pieces, totals_of(&edges, &footage, &proxies)))
    };
    let totals = work.one_by_one(&lacking, &mut |share| underway.report(share))?;
    Ok(told(totals))
}

/// Что осталось сделать, по срочности, и сколько уже готово, по строке на вид.
pub(super) type Lacking = (Vec<Piece>, Vec<Value>);

/// Монтаж из просьбы и то, чем его готовят.
pub(super) struct Work<'a> {
    document: &'a Project,
    pub montage: Arc<Timeline>,
    /// `None` — весь монтаж.
    within: Option<MediaRange>,
    /// Края, с которыми картинку этого монтажа приближают меньше.
    edges: Vec<EdgePart>,
    shelves: Shelves,
    underway: &'a Underway<'a>,
}

impl<'a> Work<'a> {
    /// `None` — такой монтаж не показать.
    pub fn of(
        document: &'a Project,
        within: Option<MediaRange>,
        underway: &'a Underway<'a>,
    ) -> Result<Option<Self>, Refusal> {
        let shelves = underway.tools().workshop.shelves()?;
        let shelves = shelves.improving(underway.settings().looks);
        let montage = timeline_of(document, &shelves);
        Ok(montage.map(|montage| {
            let mut seen = montage.footage();
            seen.retain(|used| within.is_none_or(|within| used.shown.intersects(within)));
            Self {
                document,
                edges: edges::needed_by(document, &seen),
                montage: Arc::new(montage),
                within,
                shelves,
                underway,
            }
        }))
    }

    /// Делает всё, что называет `lacking`, и каждое не больше одного раза: переписанный файл — уже другое дело. Кеш полон — только то, что места не ждёт. Ответ — чем кончилось, по строке на вид.
    pub fn one_by_one(
        &self,
        lacking: &dyn Fn() -> Result<Lacking, Refusal>,
        say: &mut dyn FnMut(f32),
    ) -> Result<Vec<Value>, Refusal> {
        let known = &self.underway.tools().ahead.known;
        let mut tried = HashSet::new();
        loop {
            let (pieces, totals) = lacking()?;
            let is_full = is_cache_full(self.underway);
            let mut pieces = pieces.into_iter();
            let next = pieces.find(|piece| {
                !(is_full && piece.waits_for_room() || tried.contains(&known.key_of(piece)))
            });
            let Some(piece) = next else {
                return Ok(totals);
            };
            let (ready, whole) = share_of(&totals);
            let mut say = |done: f32| say((ready + done) / whole);
            tried.insert(known.key_of(&piece));
            let piece = Arc::new(piece);
            // О неудаче помнит план, а остальным делам она не мешает.
            let mut helper = Helper::default();
            let _ = do_one(
                (&piece, self.document),
                (Pace::ASKED, Taken::Asked),
                &mut helper,
                self.underway,
                &mut say,
            )?;
        }
    }

    /// Чем пишут плёнки прямо сейчас: посреди работы проба могла забраковать прежний формат.
    fn style(&self) -> Result<FilmStyle, Refusal> {
        let trials = self.underway.tools().workshop.for_file()?.trials;
        Ok(self.underway.settings().ahead.style(&trials))
    }

    /// Каких краёв ещё нет в кеше. Просят о них прямо сейчас, поэтому пробуют и то, что раньше не вышло.
    pub fn edges(&self) -> Result<(Vec<Piece>, EdgesTally), Refusal> {
        let style = self.style()?;
        let absent = self.edges.iter().filter(|part| !edges::is_ready(part));
        let absent: Vec<EdgePart> = absent.cloned().collect();
        let known = &self.underway.tools().ahead.known.edges;
        known.writes_with(style.format);
        let tally = known.tally(&self.edges, &absent);
        let absent = absent.into_iter();
        let pieces = absent.map(|part| Piece::Edges(part, style)).collect();
        Ok((pieces, tally))
    }

    /// Каких улучшенных файлов ещё не хватает.
    pub fn footage(&self) -> Result<(Vec<Piece>, Arc<FootagePlan>), Refusal> {
        let tools = self.underway.tools();
        let style = self.style()?;
        let asked = (Arc::clone(&self.montage), self.within);
        let known = &tools.ahead.known.footage;
        let plan =
            self.answer(&known.plan_of(asked, self.document, &self.shelves, style.format))?;
        let project = self.underway.project();
        tools
            .ahead
            .known
            .hears_of(project, |known| known.footage.planned(&plan));
        let jobs = plan.in_order(self.playhead()).into_iter();
        let pieces = jobs.map(|job| Piece::Footage(job, style)).collect();
        Ok((pieces, plan))
    }

    fn copies(&self) -> Result<(Vec<Piece>, Arc<ProxyPlan>), Refusal> {
        let known = &self.underway.tools().ahead.known.proxies;
        let rules = &self.underway.settings().proxies;
        let plan = self.answer(&known.plan_of(Arc::clone(&self.montage), rules))?;
        let project = self.underway.project();
        self.underway
            .tools()
            .ahead
            .known
            .hears_of(project, |known| known.proxies.planned(&plan));
        let jobs = plan.in_order(self.playhead()).into_iter();
        Ok((jobs.map(Piece::Proxy).collect(), plan))
    }

    pub fn playhead(&self) -> MediaTime {
        to_media_time(self.underway.tools().attention.looked_at().moment)
    }

    /// Ждёт плана. Он ходит на диск, и молчит он — молчит и работа.
    fn answer<Plan>(&self, answer: &Receiver<Plan>) -> Result<Plan, Refusal> {
        loop {
            match answer.try_recv() {
                Ok(plan) => return Ok(plan),
                Err(TryRecvError::Disconnected) => {
                    return Err(Refusal::new(RefusalCode::Failed).because(reasons::CARD_NOT_OPENED));
                }
                Err(TryRecvError::Empty) if self.underway.should_stop() => return Err(left()),
                Err(TryRecvError::Empty) => {
                    self.underway.wait_for_news_within(LOOKS_EVERY);
                }
            }
        }
    }
}

/// Сколько из всего готово. Кадры и куски стоят по-разному, но доля от этого только растёт.
fn share_of(totals: &[Value]) -> (f32, f32) {
    let sum = |field: &str| -> f32 {
        let numbers = totals.iter().filter_map(|own| own[field].as_u64());
        numbers.map(|number| number as f32).sum()
    };
    let ready = sum("ready");
    (ready, (ready + sum("missing")).max(1.0))
}

pub(super) fn told(totals: Vec<Value>) -> Made {
    Made::told(Map::from_iter([prepared(totals)]))
}

/// Под этим именем в итоге лежат числа, по строке на вид.
pub(super) fn prepared(totals: Vec<Value>) -> (String, Value) {
    ("prepared".to_owned(), Value::Array(totals))
}
