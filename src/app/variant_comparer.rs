//! Поток, который сравнивает ветки и примеряет приём работы.
//!
//! Сравнение проекта в три тысячи клипов — это две десятых секунды, поэтому в кадре его не считают. Поток один и берёт по
//! одному делу: что считать следующим, хозяин веток решает заново, когда прежнее готово. Так устаревшего он не досчитывает.
use super::variant_reading::{Index, Pair, names_of, read};
use crate::{
    state::variants::{Company, Comparison, Plan},
    ui::notices,
};
use kernel::{Link, Session, reasons};
use protocol::{CompareVariants, Pulled, Refusal, RefusalCode, Revision, Side, Unit, VariantId};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread::JoinHandle,
};

/// Сколько раз сравнить заново, если ветку правили, пока сравнивали. Не настройка: дольше ждать незачем — новость о правке
/// всё равно придёт и попросит сравнить ещё раз.
const ATTEMPTS: usize = 3;

pub(super) enum Task {
    Compare(Pair),
    /// Примерить выбор. `turn` — который это выбор панели.
    Rehearse {
        turn: u64,
        plan: Box<Plan>,
    },
}

pub(super) enum Done {
    Compared {
        pair: Pair,
        /// Версии, которые ветки имели к началу: по ним узнают, не устарел ли ответ.
        versions: (Revision, Revision),
        reading: Result<Arc<Comparison>, String>,
    },
    Rehearsed {
        turn: u64,
        outcome: Result<Company, String>,
    },
}

/// Дело и проект, о котором оно: ответ о прежнем проекте к новому не относится.
struct Errand {
    world: u64,
    task: Task,
}

pub(super) struct Comparer {
    /// Пусто, только пока поток останавливают.
    asks: Option<Sender<Errand>>,
    answers: Receiver<(u64, Done)>,
    thread: Option<JoinHandle<()>>,
}

impl Comparer {
    /// `wake` просит окно перерисоваться: ответ готов.
    pub(super) fn start(
        session: Session,
        link: Link,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (asks, asked) = channel::<Errand>();
        let (answer, answers) = channel();
        let working = move || {
            while let Ok(Errand { world, task }) = asked.recv() {
                let done = carry_out(&session, link, task);
                if answer.send((world, done)).is_err() {
                    return;
                }
                wake();
            }
        };
        let thread = std::thread::Builder::new()
            .name("variant-comparer".to_owned())
            .spawn(working)?;
        Ok(Self {
            asks: Some(asks),
            answers,
            thread: Some(thread),
        })
    }

    /// Отвечает, взялся ли поток за дело.
    pub(super) fn ask(&self, world: u64, task: Task) -> bool {
        let asks = self.asks.as_ref();
        asks.is_some_and(|asks| asks.send(Errand { world, task }).is_ok())
    }

    /// Упал ли поток: больше он не ответит.
    pub(super) fn has_stopped(&self) -> bool {
        self.thread.as_ref().is_some_and(JoinHandle::is_finished)
    }

    pub(super) fn answer(&self) -> Option<(u64, Done)> {
        self.answers.try_recv().ok()
    }
}

impl Drop for Comparer {
    fn drop(&mut self) {
        // Без просьб поток кончается сам, как только доделает начатое.
        self.asks = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("Поток сравнения веток упал раньше, чем его остановили");
        }
    }
}

fn carry_out(session: &Session, link: Link, task: Task) -> Done {
    match task {
        Task::Compare(pair) => {
            let compared = compare(session, link, pair);
            let (versions, reading) = match compared {
                Ok(comparison) => ((comparison.at, comparison.since), Ok(Arc::new(comparison))),
                Err(NotCompared { versions, why }) => {
                    (versions, Err(notices::core_refusal_text(&why).to_owned()))
                }
            };
            Done::Compared {
                pair,
                versions,
                reading,
            }
        }
        Task::Rehearse { turn, plan } => Done::Rehearsed {
            turn,
            outcome: rehearse(session, link, *plan),
        },
    }
}

/// Версии обеих веток прямо сейчас.
fn versions(session: &Session, link: Link, pair: Pair) -> Result<(Revision, Revision), Refusal> {
    let variants = session.variants(link)?;
    let of = |id: VariantId| {
        let own = variants.iter().find(|own| own.id == id);
        let own = own.map(|own| own.revision);
        own.ok_or_else(|| Refusal::new(RefusalCode::NotFound).because(reasons::VARIANT_NOT_FOUND))
    };
    Ok((of(pair.from)?, of(pair.into)?))
}

/// Отказ вместе с версиями, к которым он относится: без них ветку спрашивали бы заново каждый кадр.
#[derive(Debug)]
pub(super) struct NotCompared {
    versions: (Revision, Revision),
    why: Box<Refusal>,
}

pub(super) fn compare(
    session: &Session,
    link: Link,
    pair: Pair,
) -> Result<Comparison, NotCompared> {
    let refused = |versions, why| NotCompared {
        versions,
        why: Box::new(why),
    };
    let how = CompareVariants {
        with: Some(pair.into),
        with_at: None,
        only: vec![Side::Dispute, Side::Theirs],
    };
    let mut left = ATTEMPTS;
    loop {
        // О какой версии отказ, спрашивают отдельно: сам он её не называет.
        let refused = |why| {
            let unknown = (Revision(0), Revision(0));
            refused(versions(session, link, pair).unwrap_or(unknown), why)
        };
        let snapshot = |variant| session.view_in(link, variant).map_err(refused);
        let (theirs, ours) = (snapshot(pair.from)?, snapshot(pair.into)?);
        let found = session.compare_variants(link, pair.from, &how);
        let found = found.map_err(refused)?;
        let compared = (found.theirs.revision, found.ours.revision);
        left -= 1;
        // Ветку тем временем правили: имена на снимках могли разойтись с ответом.
        if compared == (theirs.version(), ours.version()) || left == 0 {
            let sides = [&theirs.confirmed, &ours.confirmed].map(Index::of);
            let [theirs, ours] = &sides;
            return Ok(read(pair, compared, &found.differences, [theirs, ours]));
        }
    }
}

/// Доводит выбор до просьбы, которая возьмёт ровно его: снятое тянет за собой то, что без него не живёт. Отказ — уже словами.
fn rehearse(session: &Session, link: Link, mut plan: Plan) -> Result<Company, String> {
    let (from, into) = plan.branches();
    let branches = Pair { from, into };
    let names = |units: &[Unit]| named(session, link, branches, units);
    let told = |refusal: Refusal| notices::untaken_text(&refusal, names);
    let mut along = Vec::new();
    if let Some(work) = plan.insisted() {
        let needs = session.accept_work(link, &work).map_err(told)?;
        along = plan.drag(&units_of(needs.pulled));
    }
    let mut left = Vec::new();
    // Каждый круг снимает хотя бы одну строку, иначе он последний.
    let work = loop {
        let Some(work) = plan.work() else {
            break None;
        };
        match session.accept_work(link, &work) {
            Ok(done) => {
                left = units_of(done.left);
                if !plan.leave(&left) {
                    // Сняли, а ушло всё равно: это следствие остального.
                    along.extend(plan.unasked(&units_of(done.pulled)));
                    break Some(work);
                }
            }
            Err(refusal) if is_nothing(&refusal) && plan.leave_everything() => {}
            Err(refusal) => return Err(told(refusal)),
        }
    };
    let staying = plan.staying();
    left.extend(staying.iter().cloned());
    Ok(Company {
        work,
        comes_along: names(&along),
        stays: names(&left),
        staying,
    })
}

fn is_nothing(refusal: &Refusal) -> bool {
    refusal.reason.as_deref() == Some(reasons::VARIANT_NOTHING_TO_ACCEPT)
}

fn units_of(list: Vec<Pulled>) -> Vec<Unit> {
    list.into_iter().map(|own| own.unit).collect()
}

/// Имена частей так, как их зовёт панель. Снимки берут, только когда назвать есть что.
fn named(session: &Session, link: Link, branches: Pair, units: &[Unit]) -> Vec<String> {
    if units.is_empty() {
        return Vec::new();
    }
    let snapshot = |variant| session.view_in(link, variant);
    let (Ok(theirs), Ok(ours)) = (snapshot(branches.from), snapshot(branches.into)) else {
        // Ветку убрали прямо сейчас: о ней расскажет сама панель.
        return Vec::new();
    };
    names_of(units, [&theirs.confirmed, &ours.confirmed])
}
