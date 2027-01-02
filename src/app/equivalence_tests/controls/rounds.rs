//! Порядок обхода. Рук несколько, а одинаковых управлений в окне много, и нажимать на каждое в каждом состоянии долго. Поэтому руки делят работу — но не наперегонки: что кому достанется,
//! решают до работы, а узнанное складывают по порядку состояний. Иначе от загрузки машины зависело бы, где на управление нажмут первым, а с этим и итог проверки.
//!
//! Обход идёт кругами. В круге — несколько состояний; каждое знает то, что узнали прошлые круги, и ничего не знает о соседях. Открывшееся меню обходят не сразу, а следующим слоем: сначала
//! все нажимают на то, что на виду, потом делят то, что открылось, и так до самого глубокого списка.
use super::{
    found::{Found, Place},
    hand::started,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Состояний в одном круге. Меньше — чаще ждут самого долгого, больше — чаще нажимают на одно и то же дважды.
pub(super) const ROUND: usize = 60;

/// Раздаёт работы рукам и отдаёт сделанное в порядке работ.
pub(super) fn in_turn<Task: Sync, Done: Send>(
    hands: usize,
    tasks: &[Task],
    work: impl Fn(&Task) -> Done + Sync,
) -> Vec<Done> {
    let next = AtomicUsize::new(0);
    let done: Mutex<BTreeMap<usize, Done>> = Mutex::default();
    let one_hand = || {
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let Some(task) = tasks.get(number) else {
                return;
            };
            let own = work(task);
            done.lock().unwrap().insert(number, own);
        }
    };
    std::thread::scope(|scope| {
        let hands: Vec<_> = (0..hands.min(tasks.len()))
            .map(|_| started(scope, one_hand))
            .collect();
        for hand in hands {
            hand.join().expect("рука обхода");
        }
    });
    done.into_inner().unwrap().into_values().collect()
}

/// То же для обхода: каждая работа начинает с того, что известно сейчас, а узнанное складывают потом.
pub(super) fn learn<Task: Sync, Done: Send>(
    hands: usize,
    tasks: &[Task],
    found: &mut Found,
    work: impl Fn(&Task, &Mutex<Found>) -> Done + Sync,
) -> Vec<Done> {
    let known = &*found;
    let learned = in_turn(hands, tasks, |task| {
        let own = Mutex::new(known.apart());
        let done = work(task, &own);
        (done, own.into_inner().unwrap())
    });
    let learned = learned.into_iter().map(|(done, own)| {
        found.join(own);
        done
    });
    learned.collect()
}

/// Делит управления одного круга. `seen` — что видно в каждом его состоянии; ответ — чего каждому не нажимать: это досталось соседу. Достаётся тому, у кого пока меньше работы.
pub(super) fn share(seen: &[&Vec<Place>], found: &Found) -> Vec<BTreeSet<Place>> {
    let mut wanted: BTreeMap<&Place, BTreeSet<usize>> = BTreeMap::new();
    for (number, places) in seen.iter().enumerate() {
        for place in places.iter().filter(|own| found.wants(own)) {
            wanted.entry(place).or_default().insert(number);
        }
    }
    let mut load = vec![0_usize; seen.len()];
    let mut others = vec![BTreeSet::new(); seen.len()];
    for (place, who) in wanted {
        let Some(own) = who.iter().copied().min_by_key(|number| load[*number]) else {
            continue;
        };
        load[own] += 1;
        for other in who.into_iter().filter(|number| *number != own) {
            others[other].insert(place.clone());
        }
    }
    others
}

#[cfg(test)]
mod tests {
    use super::{super::found::Rank, *};

    fn place(label: &str) -> Place {
        Place {
            kind: (label.to_owned(), vec!["clip.move".to_owned()]),
            rank: Rank::First,
        }
    }

    #[test]
    fn what_is_done_comes_in_the_order_of_the_tasks() {
        let tasks = [30_u64, 1, 20, 0];
        let done = in_turn(4, &tasks, |pause| {
            std::thread::sleep(std::time::Duration::from_millis(*pause));
            *pause
        });
        assert_eq!(done, tasks);
    }

    /// Одно и то же видно троим: нажимает один, и работы у всех поровну.
    #[test]
    fn the_same_control_goes_to_one_and_the_load_is_even() {
        let seen = vec![place("a"), place("b"), place("c")];
        let others = share(&[&seen, &seen, &seen], &Found::default());
        for own in &seen {
            let free = others.iter().filter(|other| !other.contains(own)).count();
            assert_eq!(free, 1, "{own:?}");
        }
        assert!(others.iter().all(|other| other.len() == 2), "{others:?}");
    }

    /// Двое нажали на одно управление, и оба начинали с одного известного: прежние попытки второй раз не считают.
    #[test]
    fn what_was_known_before_is_not_counted_twice() {
        let mut found = Found::default();
        found.record(&place("a")).times = 2;
        learn(2, &["clip.move", "clip.trim"], &mut found, |name, found| {
            let mut found = found.lock().unwrap();
            let record = found.record(&place("a"));
            record.times += 1;
            record.proven.insert((*name).to_owned());
        });
        let record = found.record(&place("a"));
        assert_eq!((record.times, record.proven.len()), (4, 2));
    }
}
