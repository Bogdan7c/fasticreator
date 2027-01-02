//! Перебор обращений к диску: каждое по очереди отказывает, молчит, отвечает неправду, и перед каждым программы не становится.
//!
//! Нужен всем, кто сохраняет или стирает работу человека. Ошибки там живут между двумя соседними обращениями, и глазами их не находят. Подставной диск зовёт [`Calls::answer`] перед каждым своим
//! обращением, а проверка проживает одно и то же дело столько раз, сколько в нём обращений: [`through_every_call`]. Механизм один на всех: о самих файлах он не знает ничего.
#![expect(clippy::unwrap_used, reason = "это часть тестов")]
use std::{
    io,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Сколько дел идёт разом. Не настройка: это доля машины, которую проверка берёт себе рядом с соседними.
const SIDE_BY_SIDE: usize = 4;

/// Беда одного обращения. Соседние при ней отвечают как обычно.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mishap {
    Refuses,
    /// Не отвечает, пока беду не снимут.
    Hangs,
    /// Отвечает неправду. Какую именно, решает сам подставной диск: прочитанное из нулей, нулевая длина.
    Lies,
}

/// Можно ли верить ответу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "о неправде знает только этот ответ"]
pub enum Told {
    Truth,
    Lie,
}

#[derive(Default)]
struct Script {
    made: usize,
    breaks: Option<(usize, Mishap)>,
    dies_at: Option<usize>,
    is_dead: bool,
}

/// Счёт обращений и беда одного из них. Копия — тот же самый счёт.
#[derive(Clone, Default)]
pub struct Calls(Arc<(Mutex<Script>, Condvar)>);

impl Calls {
    /// Беда случится с обращением под этим номером, с нуля.
    pub fn breaking(number: usize, mishap: Mishap) -> Self {
        let own = Self::default();
        own.script().breaks = Some((number, mishap));
        own
    }

    fn script(&self) -> MutexGuard<'_, Script> {
        self.0.0.lock().unwrap()
    }

    /// Ещё столько обращений пройдёт, а следующее и все за ним уже не ответят: программы не стало. Что лежит на диске в этот миг, то и застанет следующий запуск.
    pub fn dies_after(&self, more: usize) {
        let mut script = self.script();
        script.dies_at = Some(script.made + more);
    }

    pub fn is_dead(&self) -> bool {
        self.script().is_dead
    }

    /// Сколько обращений уже было.
    pub fn made(&self) -> usize {
        self.script().made
    }

    /// Бед больше нет, и всё, что молчало, отвечает.
    pub fn heal(&self) {
        let mut script = self.script();
        (script.breaks, script.dies_at, script.is_dead) = (None, None, false);
        drop(script);
        self.0.1.notify_all();
    }

    /// Зовут перед каждым обращением.
    pub fn answer(&self) -> io::Result<Told> {
        let mut script = self.script();
        let number = script.made;
        script.made += 1;
        script.is_dead |= script.dies_at.is_some_and(|last| number >= last);
        let own = script.breaks.filter(|(at, _)| *at == number);
        let script = self.0.1.wait_while(script, |own| own.is_dead).unwrap();
        match own.map(|(_, mishap)| mishap) {
            None => Ok(Told::Truth),
            Some(Mishap::Lies) => Ok(Told::Lie),
            Some(Mishap::Refuses) => Err(io::Error::other("the disk refuses")),
            Some(Mishap::Hangs) => {
                let waited = self.0.1.wait_while(script, |own| own.breaks.is_some());
                drop(waited.unwrap());
                Ok(Told::Truth)
            }
        }
    }
}

/// Проживает дело с бедой на каждом номере подряд, пока номер не окажется больше, чем обращений в нём есть. `live` отвечает, дошло ли до беды. Итог — сколько раз прожили: его сверяют с
/// ожидаемым, чтобы пустой перебор не сошёл за зелёный.
pub fn through_every_call(live: impl Fn(usize) -> bool + Sync) -> usize {
    let (next, is_past_the_end) = (AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|scope| {
        for _ in 0..SIDE_BY_SIDE {
            scope.spawn(|| {
                while !is_past_the_end.load(Ordering::Acquire) {
                    if !live(next.fetch_add(1, Ordering::AcqRel)) {
                        is_past_the_end.store(true, Ordering::Release);
                    }
                }
            });
        }
    });
    next.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn only_the_named_call_goes_wrong() {
        for (mishap, told) in [(Mishap::Refuses, None), (Mishap::Lies, Some(Told::Lie))] {
            let calls = Calls::breaking(1, mishap);
            let answers = [(); 3].map(|()| calls.answer().ok());
            assert_eq!(answers, [Some(Told::Truth), told, Some(Told::Truth)]);
            assert_eq!(calls.made(), 3);
        }
    }

    /// Одно повисло — соседние отвечают. Программы не стало — не отвечает уже никто. И то и другое кончается, когда беду сняли.
    #[test]
    fn a_silent_call_waits_until_it_is_healed() {
        for is_death in [false, true] {
            let calls = if is_death {
                let calls = Calls::default();
                calls.dies_after(0);
                calls
            } else {
                Calls::breaking(0, Mishap::Hangs)
            };
            let own = calls.clone();
            let silent = std::thread::spawn(move || own.answer().unwrap());
            while calls.made() == 0 {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(20));
            assert!(!silent.is_finished());
            assert_eq!(calls.is_dead(), is_death);
            if !is_death {
                assert_eq!(calls.answer().unwrap(), Told::Truth);
            }
            calls.heal();
            assert_eq!(silent.join().unwrap(), Told::Truth);
            assert!(!calls.is_dead());
        }
    }

    #[test]
    fn every_number_is_lived_through_once() {
        let lived = Mutex::new(Vec::new());
        let tried = through_every_call(|number| {
            lived.lock().unwrap().push(number);
            number < 10
        });
        let mut lived = lived.into_inner().unwrap();
        lived.sort_unstable();
        assert!(tried > 10);
        assert_eq!(lived, (0..tried).collect::<Vec<_>>());
    }
}
