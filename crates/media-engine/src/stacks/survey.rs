//! Обход всего монтажа: отпечатки каждого куска. Идёт своим потоком: на длинном монтаже он занимает
//! заметное время, а окно ждать не должно.
use super::{Printer, StackGrid, StackPrint, StackShelf, needs_solid_ground};
use crate::{playback::Wake, time::MediaRange, timeline::Timeline};
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
};

/// Кусок монтажа и всё, что надо о нём знать, чтобы решить, считать ли его впрок.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurveyedPart {
    pub number: i64,
    pub range: MediaRange,
    /// Отпечаток для каждой высоты, начиная с пустого холста.
    prints: Vec<StackPrint>,
    /// Высоты, над которыми лежит то, чему нужна закрытая целиком склейка.
    needs_solid: Vec<bool>,
    /// Не всё, что должно быть в кадре, посчитано: готовить его впрок рано.
    pub is_waiting: bool,
}

impl SurveyedPart {
    pub(crate) fn of(printer: &mut Printer, timeline: &Timeline, number: i64) -> Self {
        let range = StackGrid::of(timeline).range(number, timeline.duration);
        printer.takes_wait();
        let prints = printer.part(timeline, number);
        let heights = 0..prints.len();
        let needs_solid = heights
            .map(|height| needs_solid_ground(timeline, range, height))
            .collect();
        Self {
            number,
            range,
            prints,
            needs_solid,
            is_waiting: printer.takes_wait(),
        }
    }

    /// Весь кадр целиком. `None` — в куске ничего не нарисовано.
    pub fn whole(&self) -> Option<StackPrint> {
        self.at_height(self.prints.len().saturating_sub(1))
    }

    /// Сколько дорожек монтажа участвует в куске.
    pub fn layers(&self) -> usize {
        self.prints
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .count()
    }

    fn at_height(&self, height: usize) -> Option<StackPrint> {
        let print = *self.prints.get(height)?;
        (print != self.prints[0]).then_some(print)
    }

    /// Самая высокая склейка, которая не изменилась с прошлого раза: всё под тем слоем, который
    /// сейчас правят. `None` — под ним ничего нет или кусок не меняли.
    pub fn below_change(&self, before: &Self) -> Option<StackPrint> {
        if self.whole() == before.whole() {
            return None;
        }
        let pairs = self.prints.iter().zip(&before.prints);
        let same = pairs.take_while(|(now, then)| now == then).count();
        self.at_height(same.checked_sub(1)?)
    }

    pub fn contains(&self, print: StackPrint) -> bool {
        self.prints.contains(&print)
    }

    /// Самая высокая готовая склейка: её отпечаток и высота в дорожках.
    pub(crate) fn tallest_ready(&self, shelf: &StackShelf) -> Option<(StackPrint, usize)> {
        let heights = (1..self.prints.len()).rev();
        heights
            .filter_map(|height| Some((self.at_height(height)?, height)))
            .find(|(print, height)| match shelf.take(*print) {
                Some(stack) => stack.about.is_solid || !self.needs_solid[*height],
                None => false,
            })
    }
}

/// Монтаж, разобранный на куски.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Survey {
    pub parts: Vec<SurveyedPart>,
}

impl Survey {
    /// Разбирает монтаж целиком, не сходя с места.
    pub fn of(timeline: &Timeline) -> Self {
        Self::until(timeline, || false).unwrap_or_default()
    }

    /// Отпечатки всех кусков на всех высотах.
    pub fn prints(&self) -> impl Iterator<Item = StackPrint> {
        self.parts
            .iter()
            .flat_map(|part| part.prints.iter().copied())
    }

    /// `None` — работу остановили.
    fn until(timeline: &Timeline, is_stale: impl Fn() -> bool) -> Option<Self> {
        let mut printer = Printer::default();
        let count = StackGrid::of(timeline).count(timeline.duration);
        let parts = (0..count)
            .map(|number| (!is_stale()).then(|| SurveyedPart::of(&mut printer, timeline, number)));
        Some(Self {
            parts: parts.collect::<Option<_>>()?,
        })
    }
}

#[derive(Default)]
struct Desk {
    wanted: Option<Arc<Timeline>>,
    /// Растёт с каждой новой просьбой: начатый обход прежнего монтажа бросается.
    number: u64,
    done: Option<Arc<Survey>>,
    is_closed: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Поток, который разбирает монтаж заново после каждой правки.
pub struct Surveyor {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Surveyor {
    /// `wake` будит окно, когда разбор готов.
    pub fn start(wake: Wake) -> std::io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let own = shared.clone();
        let thread = std::thread::Builder::new()
            .name("fasticreator-survey".into())
            .spawn(move || run(&own, &wake))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    pub fn look(&self, timeline: Arc<Timeline>) {
        let mut desk = self.shared.lock();
        desk.wanted = Some(timeline);
        desk.number += 1;
        drop(desk);
        self.shared.changed.notify_all();
    }

    /// Готовый разбор, если с прошлого раза он появился.
    pub fn news(&self) -> Option<Arc<Survey>> {
        self.shared.lock().done.take()
    }
}

impl Drop for Surveyor {
    fn drop(&mut self) {
        let mut desk = self.shared.lock();
        desk.is_closed = true;
        desk.number += 1;
        drop(desk);
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            // Паника потока уже напечатана; при закрытии с ней ничего не сделать.
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared, wake: &Wake) {
    loop {
        let mut desk = shared.lock();
        let (timeline, number) = loop {
            if desk.is_closed {
                return;
            }
            if let Some(timeline) = desk.wanted.take() {
                break (timeline, desk.number);
            }
            desk = shared
                .changed
                .wait(desk)
                .unwrap_or_else(PoisonError::into_inner);
        };
        drop(desk);
        let survey = Survey::until(&timeline, || shared.lock().number != number);
        if let Some(survey) = survey {
            let mut desk = shared.lock();
            if desk.number == number {
                desk.done = Some(Arc::new(survey));
                drop(desk);
                wake();
            }
        }
    }
}
