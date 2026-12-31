//! Как делают то, что готовят впрок: одно дело и всё, чего не хватает монтажу, одно за другим.
use super::{
    helper::{self, Pace, Watch},
    pieces::Piece,
    told::totals_of,
    tries::not_written,
    turns::Preparing,
};
use crate::{
    engine::{
        ahead::{
            footage::{FootageJob, FootagePlan, detail_effort},
            proxies::{ProxyJob, ProxyPlan},
            timeline_of,
        },
        cache_gate::Writing,
        helper_channel::HelperFailure,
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
    films::{FilmCoder, FilmFormat},
    time::MediaTime,
    timeline::Timeline,
};
use protocol::{Refusal, RefusalCode};
use serde_json::{Map, Value};
use std::{
    collections::HashSet,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
    time::Duration,
};

/// Как часто смотреть, составлен ли план: считает его соседний поток.
const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// Окно говорит, чем помощник занят и сколько осталось.
struct Seen<'a> {
    preparing: &'a Preparing,
    piece: &'a Arc<Piece>,
}

impl Watch for Seen<'_> {
    fn begins(&self) {
        self.preparing.begins(self.piece);
    }

    fn holds(&self, is_held: bool) {
        self.preparing.holds(is_held);
    }
}

impl Drop for Seen<'_> {
    fn drop(&mut self) {
        self.preparing.ends();
    }
}

/// Делает одно дело и рассказывает памяти, что вышло. Внутренний отказ — о самом деле: повторять его тем же способом незачем.
pub(super) fn do_one(
    piece: &Arc<Piece>,
    document: &Project,
    pace: Pace,
    underway: &Underway<'_>,
    say: &mut dyn FnMut(f32),
) -> Result<Result<(), Refusal>, Refusal> {
    let tools = underway.tools();
    let known = &tools.ahead.known;
    let kept = tools.workshop.for_file()?.shelves;
    let kept = kept.improving(underway.settings().looks);
    let task = piece.task();
    let seen = Seen {
        preparing: &known.preparing,
        piece,
    };
    loop {
        let before = eras_of(piece, underway);
        let mut tell = |share: f32| {
            known.preparing.did(share);
            say(share);
        };
        let made = match helper::make(underway, &task, pace, &seen, &mut tell) {
            // Помощник не завёлся. Больше этого дела не просят, иначе за ним стояло бы всё остальное.
            Err(refusal) if refusal.reason.as_deref() == Some(reasons::HELPER_NOT_STARTED) => {
                let failure = HelperFailure::from("The helper did not start".to_owned());
                lost(piece, &failure, underway);
                return Ok(Err(refusal));
            }
            made => made?,
        };
        let timing = known.preparing.ends();
        let was_cleared = || eras_of(piece, underway) != before;
        match made {
            Ok(()) => {
                // Пока смотрят и рассказывают, полку не чистят. Почистили раньше — готового уже нет, и делают снова.
                let Some(_writing) = hold_shelf(piece, underway) else {
                    return Err(left());
                };
                if arrived(piece, &kept, underway) || !was_cleared() {
                    let effort = effort_of(piece, document);
                    if let (Some(timing), Some(effort)) = (timing, effort) {
                        known.detail_pace.learn(effort, timing);
                    }
                    return Ok(Ok(()));
                }
            }
            // Из-под рук убрали то, из чего он делал: ни файл, ни формат не виноваты.
            Err(_) if was_cleared() => {}
            Err(failure) => {
                lost(piece, &failure, underway);
                return Ok(Err(not_written(&failure)));
            }
        }
    }
}

/// Номера всех полок, до которых есть дело. Стали другими — их чистили.
fn eras_of(piece: &Piece, underway: &Underway<'_>) -> Vec<u64> {
    let gates = &underway.tools().ahead.gates;
    let shelves = piece.made_from().iter().copied().chain(piece.shelf());
    shelves.map(|shelf| gates.era(shelf)).collect()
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
    let known = &underway.tools().ahead.known;
    match piece {
        Piece::Footage(job, _) => {
            known.footage.arrived(job, kept);
            match job {
                FootageJob::Clean(part) => kept.clean.has(part),
                FootageJob::Detail(part) => kept.detail.has(part),
                FootageJob::Smooth(part) => kept.smooth.has_part(part),
            }
        }
        Piece::Proxy(ProxyJob::Weigh { source, .. }) => {
            known.proxies.weighed(source);
            true
        }
        Piece::Proxy(ProxyJob::Make { part, .. }) => {
            known.proxies.arrived(part);
            known.proxies.shelf().has(part)
        }
    }
}

/// Запоминает, что не вышло: от этого зависит, чего ещё не хватает.
fn lost(piece: &Piece, failure: &HelperFailure, underway: &Underway<'_>) {
    let known = &underway.tools().ahead.known;
    match piece {
        Piece::Footage(job, style) => {
            let source = job.source().display();
            eprintln!("{:?} для {source} не вышло: {failure:?}", job.kind());
            suspect(style.format, underway);
            known.footage.lost(job, style.format);
        }
        Piece::Proxy(ProxyJob::Weigh { source, .. }) => {
            eprintln!("Файл {} не измерен: {failure:?}", source.display());
            known.proxies.weighed(source);
        }
        Piece::Proxy(ProxyJob::Make { part, recipe }) => {
            eprintln!("Копия {} не готова: {failure:?}", part.source.display());
            if let FilmCoder::Card(format) = recipe.coder {
                suspect(format, underway);
            }
            let (part, recipe) = (part.clone(), recipe.clone());
            known.proxies.lost(part, recipe, failure.clone());
        }
    }
}

/// Виноват может быть и сам формат видеокарты: проба это покажет, и автоматика возьмёт другой.
fn suspect(format: FilmFormat, underway: &Underway<'_>) {
    underway.tools().ahead.known.films.suspect(format);
}

/// Труд одного куска с деталями. `None` — дело не о них, или о файле ничего не известно.
pub fn effort_of(piece: &Piece, document: &Project) -> Option<f64> {
    let Piece::Footage(FootageJob::Detail(part), _) = piece else {
        return None;
    };
    detail_effort(document, &part.source, part.look)
}

/// Готовит всё, чего не хватает этому монтажу, одно за другим: сперва улучшенные файлы, потом лёгкие копии.
pub(super) fn do_everything(document: &Project, underway: &Underway<'_>) -> Result<Made, Refusal> {
    let known = &underway.tools().ahead.known;
    let shelves = underway.tools().workshop.shelves()?;
    let shelves = shelves.improving(underway.settings().looks);
    let montage = timeline_of(document, &shelves);
    let Some(montage) = montage.filter(|montage| !montage.footage().is_empty()) else {
        // Файлов в кадре нет — готовить нечего, и видеокарта ни к чему.
        return Ok(told(&totals_of(
            &FootagePlan::default(),
            &ProxyPlan::default(),
        )));
    };
    let montage = Arc::new(montage);
    let work = Work {
        montage,
        shelves,
        underway,
    };
    let mut tried = HashSet::new();
    loop {
        let (pieces, totals) = work.lacking()?;
        let next = pieces
            .into_iter()
            .find(|piece| !tried.contains(&piece.key()));
        let next = next.filter(|_| !known.preparing.obstacles().is_cache_full);
        let Some(piece) = next else {
            return Ok(told(&totals));
        };
        let (ready, whole) = share_of(&totals);
        let mut say = |done: f32| underway.report((ready + done) / whole);
        tried.insert(piece.key());
        // О неудаче помнит план, а остальным делам она не мешает.
        let _ = do_one(&Arc::new(piece), document, Pace::ASKED, underway, &mut say)?;
    }
}

/// Монтаж из просьбы и то, чем его готовят.
struct Work<'a> {
    montage: Arc<Timeline>,
    shelves: Shelves,
    underway: &'a Underway<'a>,
}

impl Work<'_> {
    /// Чего ещё не хватает, по срочности, и сколько уже готово.
    fn lacking(&self) -> Result<(Vec<Piece>, Vec<Value>), Refusal> {
        let underway = self.underway;
        let tools = underway.tools();
        let known = &tools.ahead.known;
        let settings = underway.settings();
        let style = settings.ahead.style(&tools.workshop.for_file()?.trials);
        let montage = || Arc::clone(&self.montage);
        let footage = known
            .footage
            .plan_of(montage(), &self.shelves, style.format);
        let footage = self.answer(&footage)?;
        let proxies = known.proxies.plan_of(montage(), &settings.proxies);
        let proxies = self.answer(&proxies)?;
        let playhead = self.playhead();
        let pieces = footage.in_order(playhead).into_iter();
        let pieces = pieces.map(|job| Piece::Footage(job, style));
        let copies = proxies.in_order(playhead).into_iter().map(Piece::Proxy);
        Ok((
            pieces.chain(copies).collect(),
            totals_of(&footage, &proxies),
        ))
    }

    fn playhead(&self) -> MediaTime {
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

fn told(totals: &[Value]) -> Made {
    let prepared = Value::Array(totals.to_vec());
    Made::told(Map::from_iter([("prepared".to_owned(), prepared)]))
}
