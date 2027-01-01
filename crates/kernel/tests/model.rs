//! Случайные последовательности против простой модели: что бы ни делали с ядром, его ответы совпадают с тем,
//! что получится, если посчитать в лоб.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    time::Duration,
};

/// Ни одно важное событие и ни одно последнее состояние показа не пропадает без счёта, ни одно закрытое не
/// показано.
#[test]
fn every_event_is_accounted_for() {
    for seed in 1..=200 {
        let mut dice = Dice::new(seed);
        let waiting = 1 + dice.below(8);
        let mut few = limits();
        few.events.waiting = NonZeroUsize::new(usize::try_from(waiting).unwrap()).unwrap();
        let mut hub = hub_with(few);
        let owner = join_owner(&mut hub, at(0));
        let link = join_guest(&mut hub, "reader", Vec::new(), at(0));
        listen(&mut hub, link, &[Topic::Document, Topic::Playback], at(0));
        let mut open: BTreeSet<u64> = BTreeSet::new();
        // Вариант каждой новости, которую клиент обязан получить: правки и последнего состояния показа.
        let mut promised: BTreeMap<u64, u64> = BTreeMap::new();
        let mut latest_playback = 0;
        // Состояния, после которых пришли новые. Их не обещали, но в счёт разрыва они могли попасть раньше.
        let mut outdated: BTreeSet<u64> = BTreeSet::new();
        let mut passing = 0;
        // Право отняли целиком: подписка на эти темы оборвана, и вернувшееся слышат только по новой.
        let mut is_cut = false;
        let (mut last_heard, mut passing_heard) = (0, 0);
        for step in 0..300 {
            match dice.below(12) {
                0..6 => {
                    let variant = 1 + dice.below(3);
                    let number = hub.publish(from_kernel(edited(variant, step)), at(0));
                    if open.contains(&variant) {
                        promised.insert(number.0, variant);
                    }
                }
                6..9 => {
                    let number = hub.publish(from_kernel(playback(step)), at(0));
                    // Показ идёт в первом варианте.
                    if open.contains(&1) {
                        if promised.remove(&latest_playback).is_some() {
                            outdated.insert(latest_playback);
                        }
                        promised.insert(number.0, 1);
                        latest_playback = number.0;
                        passing += 1;
                    }
                }
                9 => {
                    let was_open = !open.is_empty();
                    open = (1..=3).filter(|_| dice.below(2) == 0).collect();
                    let mut grant = allow(Right::ReadProject);
                    grant.scope.variants = open.iter().copied().map(VariantId).collect();
                    let grants = if open.is_empty() { vec![] } else { vec![grant] };
                    hub.set_rights(owner, &connector("reader"), rights(grants), at(0))
                        .unwrap();
                    // Отозванное уходит из очереди вместе с правом: его больше не обещают, но в счёт разрыва оно могло
                    // попасть раньше.
                    promised.retain(|number, variant| {
                        let is_kept = *variant == 0 || open.contains(variant);
                        if !is_kept {
                            outdated.insert(*number);
                        }
                        is_kept
                    });
                    // Перемена прав — тоже важное событие и приходит всегда.
                    promised.insert(hub.last_event().0, 0);
                    is_cut |= was_open && open.is_empty();
                    if is_cut && !open.is_empty() {
                        listen(&mut hub, link, &[Topic::Document, Topic::Playback], at(0));
                        promised.clear();
                        outdated.clear();
                        is_cut = false;
                    }
                }
                _ => {
                    let most = usize::try_from(1 + dice.below(6)).unwrap();
                    let batch = hub.read_events(link, most, at(0)).unwrap();
                    let mut lost = 0;
                    if let Some(gap) = &batch.gap {
                        lost = gap.lost.unwrap();
                        let gone = promised.split_off(&(gap.resume_after.0 + 1));
                        let gone = std::mem::replace(&mut promised, gone);
                        let outdated = outdated.range(..=gap.resume_after.0).count();
                        let counted = gone.len()..=gone.len() + outdated;
                        let is_exact = counted.contains(&usize::try_from(lost).unwrap());
                        assert!(is_exact, "зерно {seed}, шаг {step}: {lost} из {counted:?}");
                        let is_playback_gone = gone.contains_key(&latest_playback);
                        assert!(!is_playback_gone || gap.topics.contains(&Topic::Playback));
                        last_heard = gap.resume_after.0;
                    }
                    passing_heard += batch.thinned;
                    for event in &batch.events {
                        assert!(event.number.0 > last_heard, "зерно {seed}, шаг {step}");
                        last_heard = event.number.0;
                        if event.body.can_be_thinned() {
                            passing_heard += 1;
                            promised.remove(&event.number.0);
                            continue;
                        }
                        let variant = promised.remove(&event.number.0).unwrap();
                        assert!(variant == 0 || open.contains(&variant));
                    }
                    outdated = outdated.split_off(&(batch.told_up_to.0 + 1));
                    // Всё важное раньше прочитанного либо показано, либо закрыто отзывом права.
                    let ahead = promised.split_off(&(batch.told_up_to.0 + 1));
                    let withheld = std::mem::replace(&mut promised, ahead);
                    assert!(
                        withheld.values().all(|variant| !open.contains(variant)),
                        "зерно {seed}, шаг {step}: {withheld:?} пропали молча, потеряно {lost}"
                    );
                    if !batch.has_more {
                        assert!(promised.is_empty(), "зерно {seed}, шаг {step}");
                    }
                }
            }
        }
        assert!(passing_heard <= passing, "мимолётного больше, чем было");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Simple {
    Waiting,
    Running,
    Paused,
    Stopping,
    Done,
    /// Любой другой конец.
    Over,
}

impl Simple {
    fn of(state: &JobState) -> Self {
        match state {
            JobState::Queued { .. } => Self::Waiting,
            JobState::Running { .. } => Self::Running,
            JobState::Paused => Self::Paused,
            JobState::Stopping => Self::Stopping,
            JobState::Done { .. } => Self::Done,
            _ => Self::Over,
        }
    }

    fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Over)
    }

    /// Все дозволенные шаги, выписанные руками.
    fn leads_to(self, next: Self) -> bool {
        match self {
            Self::Waiting => matches!(next, Self::Waiting | Self::Running | Self::Over),
            Self::Running => next != Self::Waiting,
            Self::Paused => !matches!(next, Self::Waiting | Self::Paused),
            Self::Stopping => next == Self::Over,
            Self::Done | Self::Over => false,
        }
    }
}

struct SimpleJob {
    state: Simple,
    after: Vec<JobId>,
    owner: Link,
    /// Через какой из двух коннекторов заказана.
    who: usize,
    outlives: bool,
}

#[derive(Default)]
struct SimpleJobs(BTreeMap<JobId, SimpleJob>);

impl SimpleJobs {
    fn set(&mut self, id: JobId, state: Simple) {
        self.0.get_mut(&id).unwrap().state = state;
        // Сорванная основа срывает всех, кто на ней стоит.
        loop {
            let failed: BTreeSet<JobId> = self.ids(|job| job.state == Simple::Over).collect();
            let doomed = self
                .0
                .values_mut()
                .filter(|job| job.state == Simple::Waiting)
                .find(|job| job.after.iter().any(|base| failed.contains(base)));
            match doomed {
                Some(job) => job.state = Simple::Over,
                None => return,
            }
        }
    }

    fn stop(&mut self, id: JobId) {
        match self.0[&id].state {
            Simple::Waiting => self.set(id, Simple::Over),
            Simple::Running | Simple::Paused => self.set(id, Simple::Stopping),
            _ => {}
        }
    }

    fn is_ready(&self, id: JobId) -> bool {
        let job = &self.0[&id];
        let is_done = |base: &JobId| self.0[base].state == Simple::Done;
        job.state == Simple::Waiting && job.after.iter().all(is_done)
    }

    fn ids(&self, which: impl Fn(&SimpleJob) -> bool) -> impl Iterator<Item = JobId> {
        let chosen = self.0.iter().filter(move |(_, job)| which(job));
        chosen.map(|(id, _)| *id)
    }
}

/// Заказы, исполнение, отмены, обрывы и пропавшие исполнители вперемешку.
#[test]
fn jobs_behave_like_the_simple_model() {
    for seed in 1..=150 {
        let mut dice = Dice::new(seed);
        let mut hub = hub();
        let session = hub.session().clone();
        let owner = join_owner(&mut hub, at(0));
        listen(&mut hub, owner, &[Topic::Jobs], at(0));
        // Видно им всё, поэтому опираться можно и на чужое.
        let mut links = [0, 1].map(|index: usize| {
            let name = format!("client-{index}");
            let grants = vec![allow(Right::Export), allow(Right::ReadProject)];
            join_guest(&mut hub, &name, grants, at(0))
        });
        let need = Need::new(Right::Export);
        let mut model = SimpleJobs::default();
        let mut runs: Vec<JobRun> = Vec::new();
        let mut told: BTreeMap<JobId, Simple> = BTreeMap::new();
        for step in 0..120 {
            let who = usize::try_from(dice.below(2)).unwrap();
            let link = links[who];
            let known: Vec<JobId> = model.ids(|_| true).collect();
            match dice.below(10) {
                0..4 => {
                    let mut order = JobOrder::new("work", Priority::Background);
                    if dice.below(2) == 0 {
                        order.when_client_leaves = WhenClientLeaves::Finish;
                    }
                    order.after = dice.pick(&known).copied().into_iter().collect();
                    let after = order.after.clone();
                    let outlives = order.when_client_leaves == WhenClientLeaves::Finish;
                    let is_hopeless = after.iter().any(|id| model.0[id].state == Simple::Over);
                    // Место в очереди считается на коннектор: новое подключение старых работ не прячет.
                    let waiting = |job: &SimpleJob| job.state == Simple::Waiting && job.who == who;
                    let is_full = model.ids(waiting).count() >= 16;
                    match hub.order_job(link, &need, order, at(0)) {
                        Ok(id) => {
                            assert!(!is_hopeless && !is_full);
                            let job = SimpleJob {
                                state: Simple::Waiting,
                                after,
                                owner: link,
                                who,
                                outlives,
                            };
                            model.0.insert(id, job);
                        }
                        Err(refusal) => assert!(is_hopeless || is_full, "{refusal:?}"),
                    }
                }
                4..6 => match hub.start_next_job(&["work"], at(0)) {
                    Some(run) => {
                        assert!(model.is_ready(run.id()), "зерно {seed}, шаг {step}");
                        model.set(run.id(), Simple::Running);
                        runs.push(run);
                    }
                    None => assert!(!known.iter().any(|id| model.is_ready(*id))),
                },
                6 if !runs.is_empty() => {
                    let index = usize::try_from(dice.below(runs.len() as u64)).unwrap();
                    let run = runs.swap_remove(index);
                    let id = run.id();
                    let was_stopping = model.0[&id].state == Simple::Stopping;
                    assert_eq!(run.should_stop(), was_stopping);
                    let is_lucky = dice.below(3) > 0;
                    let outcome = if is_lucky {
                        Outcome::Done(None)
                    } else {
                        Outcome::Failed(Refusal::new(RefusalCode::Failed))
                    };
                    let settled = hub.finish_job(run, outcome, &InputVersions::new(), at(0));
                    let is_accepted = is_lucky && !was_stopping;
                    assert_eq!(settled == Settled::Accepted, is_accepted);
                    let end = if is_accepted {
                        Simple::Done
                    } else {
                        Simple::Over
                    };
                    model.set(id, end);
                }
                7 => {
                    if let Some(run) = dice.pick(&runs) {
                        let id = run.id();
                        let (from, answer, to) = if dice.below(2) == 0 {
                            (Simple::Running, hub.pause_job(run, at(0)), Simple::Paused)
                        } else {
                            (Simple::Paused, hub.resume_job(run, at(0)), Simple::Running)
                        };
                        assert_eq!(answer.is_ok(), model.0[&id].state == from);
                        if answer.is_ok() {
                            model.set(id, to);
                        }
                    }
                }
                8 => {
                    if let Some(id) = dice.pick(&known) {
                        let job = &model.0[id];
                        let is_own = job.owner.client() == link.client();
                        let is_possible = is_own && !job.state.is_over();
                        let answer = hub.cancel_job(link, *id, at(0));
                        assert_eq!(answer.is_ok(), is_possible, "зерно {seed}, шаг {step}");
                        if is_possible {
                            model.stop(*id);
                        }
                    }
                }
                _ if dice.below(2) == 0 && !runs.is_empty() => {
                    let run = runs.pop().unwrap();
                    let id = run.id();
                    drop(run);
                    hub.tick(at(0));
                    model.set(id, Simple::Over);
                }
                _ => {
                    hub.disconnect(link, at(0));
                    let name = format!("client-{who}");
                    let again = arrival(&name, guest(&name));
                    links[who] = if dice.below(2) == 0 {
                        let again = comes_back(again, &session, link.client());
                        hub.connect(again, at(0)).unwrap().link
                    } else {
                        hub.connect(again, at(0)).unwrap().link
                    };
                    let abandoned =
                        model.ids(|job| job.owner.client() == link.client() && !job.outlives);
                    for id in abandoned.collect::<Vec<_>>() {
                        model.stop(id);
                    }
                }
            }
            for (id, job) in &model.0 {
                let state = Simple::of(&hub.job(owner, *id, at(0)).unwrap().state);
                assert_eq!(state, job.state, "зерно {seed}, шаг {step}, работа {id}");
            }
            // О каждой перемене рассказано, и недозволенных шагов среди них нет.
            for body in bodies(&hear(&mut hub, owner, at(0))) {
                let EventBody::Job { job } = body else {
                    continue;
                };
                let next = Simple::of(&job.state);
                if let Some(former) = told.insert(job.id, next) {
                    assert!(former.leads_to(next), "{former:?} -> {next:?}");
                }
            }
            for (id, job) in &model.0 {
                assert_eq!(told[id], job.state, "зерно {seed}, шаг {step}, работа {id}");
            }
        }
    }
}

/// Разрешено только то, что разрешает первая подошедшая выдача; закрытое место не открывает ничто.
#[test]
fn nothing_is_allowed_without_a_grant_that_covers_it() {
    let rights_pool = [Right::ReadFrames, Right::EditDirectly];
    let decisions = [Decision::Deny, Decision::Ask, Decision::Allow];
    let projects = [
        None,
        Some(project()),
        Some(ProjectId::new("another").unwrap()),
    ];
    for seed in 1..=2000 {
        let mut dice = Dice::new(seed);
        let grants: Vec<Grant> = (0..dice.below(5))
            .map(|_| Grant {
                right: *dice.pick(&rights_pool).unwrap(),
                decision: *dice.pick(&decisions).unwrap(),
                scope: Scope {
                    variants: (1..4)
                        .filter(|_| dice.below(3) == 0)
                        .map(VariantId)
                        .collect(),
                    project: dice.pick(&projects).unwrap().clone(),
                    until: (dice.below(3) == 0).then(|| START + dice.below(20)),
                    ..Scope::default()
                },
            })
            .collect();
        let mut hub = hub();
        let link = join_guest(&mut hub, "somebody", grants.clone(), at(0));
        let right = *dice.pick(&rights_pool).unwrap();
        let variant = VariantId(1 + dice.below(4));
        let moment = dice.below(20);
        let need = Need::new(right).in_variant(variant);
        let verdict = hub.explain(link, &need, at(moment)).unwrap();
        let first = grants.iter().find(|grant| {
            // Ветка своя, а чья — неизвестно: открыть ею нельзя, запретить можно. Главная есть в каждом проекте.
            let is_from_here = match &grant.scope.project {
                Some(named) => *named == project(),
                None => grant.decision != Decision::Allow,
            };
            let is_named = grant.scope.variants.contains(&variant);
            let is_there = grant.scope.variants.is_empty()
                || (is_named && (variant == VariantId::MAIN || is_from_here));
            let is_alive = grant.scope.until.is_none_or(|until| START + moment < until);
            grant.right == right && is_there && is_alive
        });
        let expected = first.map_or(Decision::Deny, |grant| grant.decision);
        assert_eq!(verdict.decision, expected, "зерно {seed}: {grants:?}");
        let allowed = hub.authorize(link, &need, at(moment)).is_ok();
        assert_eq!(allowed, expected == Decision::Allow);
    }
}

/// Кадры берут, возвращают, просрочивают и теряют вместе со связью. Ни один не застрял и не вернулся дважды.
#[test]
fn leases_behave_like_a_plain_list() {
    for seed in 1..=300 {
        let mut dice = Dice::new(seed);
        let mut hub = hub();
        let grants = vec![allow(Right::ReadFrames)];
        let mut link = join_guest(&mut hub, "viewer", grants, at(0));
        let mut held: BTreeMap<ResourceId, u64> = BTreeMap::new();
        let mut now = 0;
        for step in 0..100 {
            now += dice.below(2);
            let expired = |held: &BTreeMap<ResourceId, u64>| {
                let expired = held.iter().filter(|(_, until)| **until <= now);
                expired.map(|(id, _)| *id).collect::<Vec<_>>()
            };
            let mut expected = Vec::new();
            match dice.below(8) {
                0..4 => {
                    let seconds = dice.below(8);
                    let offer = picture(1, Duration::from_secs(seconds));
                    let need = Need::new(Right::ReadFrames);
                    let lease = hub.lend(link, &need, offer, at(now));
                    assert_eq!(lease.is_ok(), held.len() < 4, "зерно {seed}, шаг {step}");
                    if let Ok(lease) = lease {
                        held.insert(lease.id, now + seconds.min(5));
                    }
                }
                4..6 => {
                    let ids: Vec<ResourceId> = held.keys().copied().collect();
                    if let Some(id) = dice.pick(&ids) {
                        hub.release(link, *id, at(now)).unwrap();
                        expected.push(*id);
                    }
                }
                6 => {
                    hub.tick(at(now));
                    expected = expired(&held);
                }
                _ => {
                    hub.disconnect(link, at(now));
                    expected = held.keys().copied().collect();
                    link = join_again(&mut hub, "viewer", at(now));
                }
            }
            let late = expired(&held);
            for id in held.keys() {
                let is_usable = !late.contains(id) && !expected.contains(id);
                assert_eq!(hub.lease(link, *id, at(now)).is_ok(), is_usable);
            }
            held.retain(|id, _| !expected.contains(id));
            let returned = hub.take_cleanup().resources;
            assert_eq!(returned, expected, "зерно {seed}, шаг {step}");
        }
    }
}
