//! Поток, который сравнивает ветки и примеряет приём работы.
//!
//! Сравнение проекта в три тысячи клипов — это две десятых секунды, поэтому в кадре его не считают. Поток один и берёт по
//! одному делу: что считать следующим, хозяин веток решает заново, когда прежнее готово. Так устаревшего он не досчитывает.
use super::variant_reading::{Index, Pair, names_of, read};
use crate::{
    state::variants::{Company, Comparison, is_same_part},
    ui::notices,
};
use kernel::{Link, Session};
use protocol::{
    AcceptWork, CompareVariants, Pulled, Refusal, RefusalCode, Revision, Side, Unit, VariantId,
};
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
        work: Box<AcceptWork>,
        /// Что человек назвал сам: об этом рассказывать незачем.
        chosen: Vec<Unit>,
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
        Task::Rehearse { turn, work, chosen } => Done::Rehearsed {
            turn,
            outcome: rehearse(session, link, &work, &chosen),
        },
    }
}

/// Версии обеих веток прямо сейчас.
fn versions(session: &Session, link: Link, pair: Pair) -> Result<(Revision, Revision), Refusal> {
    let variants = session.variants(link)?;
    let of = |id: VariantId| {
        let own = variants.iter().find(|own| own.id == id);
        let own = own.map(|own| own.revision);
        own.ok_or_else(|| {
            Refusal::new(RefusalCode::NotFound).because(kernel::reasons::VARIANT_NOT_FOUND)
        })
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
        only: vec![Side::Dispute, Side::Theirs],
    };
    let unknown = (Revision(0), Revision(0));
    let mut before = versions(session, link, pair).map_err(|why| refused(unknown, why))?;
    let mut left = ATTEMPTS;
    loop {
        let refused = |why| refused(before, why);
        let found = session.compare_variants(link, pair.from, &how);
        let found = found.map_err(refused)?;
        let snapshot = |variant| session.view_in(link, variant).map_err(refused);
        let (theirs, ours) = (snapshot(pair.from)?, snapshot(pair.into)?);
        let after = versions(session, link, pair).map_err(refused)?;
        left -= 1;
        // Ветку тем временем правили: снимки могли разойтись с ответом.
        if after == before || left == 0 {
            let sides = [&theirs.confirmed, &ours.confirmed].map(Index::of);
            let [theirs, ours] = &sides;
            return Ok(read(pair, before, &found, [theirs, ours]));
        }
        before = after;
    }
}

/// Что вышло бы, если принять. Отказ — уже словами.
fn rehearse(
    session: &Session,
    link: Link,
    work: &AcceptWork,
    chosen: &[Unit],
) -> Result<Company, String> {
    let told = session.accept_work(link, work);
    let told = told.map_err(|refusal| {
        let names = |units: &[Unit]| named(session, link, work, units);
        notices::untaken_text(&refusal, names)
    })?;
    let units = |list: Vec<Pulled>| list.into_iter().map(|own| own.unit);
    let is_unasked = |unit: &Unit| !chosen.iter().any(|own| is_same_part(own, unit));
    let pulled: Vec<_> = units(told.pulled).filter(is_unasked).collect();
    // Оставленное, наоборот, человек отмечал и ждёт: называют всё.
    let left: Vec<_> = units(told.left).collect();
    Ok(Company {
        comes_along: named(session, link, work, &pulled),
        stays: named(session, link, work, &left),
    })
}

/// Имена частей так, как их зовёт панель. Снимки берут, только когда назвать есть что.
fn named(session: &Session, link: Link, work: &AcceptWork, units: &[Unit]) -> Vec<String> {
    if units.is_empty() {
        return Vec::new();
    }
    let into = work.into.unwrap_or(work.from);
    let snapshot = |variant| session.view_in(link, variant);
    let (Ok(theirs), Ok(ours)) = (snapshot(work.from), snapshot(into)) else {
        // Ветку убрали прямо сейчас: о ней расскажет сама панель.
        return Vec::new();
    };
    names_of(units, [&theirs.confirmed, &ours.confirmed])
}
