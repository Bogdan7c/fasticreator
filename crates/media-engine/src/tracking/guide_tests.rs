#![allow(clippy::unwrap_used)]
//! Трекер вместе с нейросетью. Ответы сети здесь подставные: проверяется, когда её спрашивают и
//! кому верят. Сама сеть проверена в `neural`.
use super::{
    guide::{Hired, LookPace, Recognition, Scout, Sight},
    tests::{FRAME, HEIGHT, WIDTH, moving, neural, order, pixels},
    *,
};
use crate::test_support::{gpu, tiny_follow_model};
use gpu::Texture;
use neural::{
    Desk, Job, NeuralError, Step, Urgency,
    follow::{Prompt, Silhouette},
};
use std::{
    cell::{Cell, RefCell},
    num::NonZeroU32,
    rc::Rc,
    sync::mpsc,
    time::Duration,
};

/// Точек в стороне подставных очертаний.
const SIDE: u32 = 64;
const SIZE: [f64; 2] = [160.0, 120.0];

/// Прямоугольник предмета в кадре: середина и стороны в пикселях. `None` — его не видно.
type Seen = Option<([f64; 2], [f64; 2])>;

/// На каком кадре ответ сети испортится. Дальше она отвечает мусором, пока предмет не покажут снова.
#[derive(Clone, Copy, PartialEq)]
enum Spoiled {
    Never,
    At(i32),
}

/// Сеть, которая всегда права: место предмета по номеру кадра знает тест.
struct KnowingScout {
    knows: fn(i32) -> Seen,
    /// Кадр, который трекер разбирает сейчас.
    frame: Rc<Cell<i32>>,
    asked: Rc<RefCell<Vec<i32>>>,
    spoiled: Spoiled,
    is_garbled: bool,
}

impl Scout for KnowingScout {
    fn look(&mut self, _: &Texture, prompt: Prompt) -> Result<Sight> {
        let frame = self.frame.get();
        let is_shown = matches!(prompt, Prompt::Box(_));
        // Рамку показывают один раз и ещё раз после порчи.
        assert_eq!(is_shown, frame == 0 || self.is_garbled);
        self.asked.borrow_mut().push(frame);
        self.is_garbled = self.spoiled == Spoiled::At(frame);
        if self.is_garbled {
            return Ok(Sight::Garbled);
        }
        let seen = (self.knows)(frame);
        Ok(seen.map_or(Sight::Hidden, |(center, size)| {
            Sight::Seen(silhouette(center, size))
        }))
    }
}

fn silhouette(center: [f64; 2], size: [f64; 2]) -> Silhouette {
    let points: Vec<bool> = (0..SIDE * SIDE)
        .map(|place| {
            let share = [place % SIDE, place / SIDE].map(|at| (f64::from(at) + 0.5) / 64.0);
            let at = [share[0] * WIDTH, share[1] * HEIGHT];
            (0..2).all(|axis| (at[axis] - center[axis]).abs() <= size[axis] / 2.0)
        })
        .collect();
    let words = points.chunks(16).map(|word| {
        let bits = word.iter().rev();
        bits.fold(0.0, |number, is_inside| {
            number * 2.0 + f32::from(*is_inside)
        })
    });
    Silhouette::read(SIDE, &words.collect::<Vec<_>>()).unwrap()
}

struct Followed {
    path: Vec<Sighting>,
    /// Кадры, на которых спросили сеть.
    asked: Vec<i32>,
}

/// Ведёт предмет от первого кадра до конца файла.
fn follow(order: &TrackOrder, pace: LookPace, knows: fn(i32) -> Seen) -> Followed {
    follow_spoiled(order, pace, knows, Spoiled::Never)
}

fn follow_spoiled(
    order: &TrackOrder,
    pace: LookPace,
    knows: fn(i32) -> Seen,
    spoiled: Spoiled,
) -> Followed {
    let frame = Rc::new(Cell::new(0));
    let asked = Rc::new(RefCell::new(Vec::new()));
    // Назад от первого кадра идти некуда, но память для этого пути заводится тоже.
    let is_first = Cell::new(true);
    let scouts = || -> Result<Hired<'_>> {
        let log = if is_first.replace(false) {
            asked.clone()
        } else {
            frame.set(0);
            Rc::default()
        };
        let scout = KnowingScout {
            knows,
            frame: frame.clone(),
            asked: log,
            spoiled,
            is_garbled: false,
        };
        Ok(Some((Box::new(scout), pace)))
    };
    let mut path = Vec::new();
    track_with(&gpu(), order, (&scouts, &|| true), &mut |sighting, _| {
        let shown = (sighting.from.as_secs_f64() / FRAME).round() as i32;
        assert_eq!(shown as usize, path.len());
        path.push(sighting);
        frame.set(shown + 1);
    })
    .unwrap();
    let asked = asked.take();
    Followed { path, asked }
}

fn every(step: u32) -> LookPace {
    LookPace::Every(NonZeroU32::new(step).unwrap())
}

fn miss(sighting: &Sighting, known: [f64; 2]) -> f64 {
    let found = pixels(sighting);
    (found[0] - known[0]).hypot(found[1] - known[1])
}

fn sliding(frame: i32) -> [f64; 2] {
    [f64::from(100 + 2 * (frame + 1)) + 80.0, 160.0]
}

#[test]
fn the_network_is_asked_as_often_as_told_and_does_not_shake_the_path() {
    let file = moving("guide-slide.mkv", "", "100+2*n", "100", "");
    let order = order(file, 0.0, sliding(0), SIZE);
    let knows: fn(i32) -> Seen = |frame| Some((sliding(frame), SIZE));
    let paces = [
        (every(1), (0..90).collect::<Vec<_>>()),
        (every(5), (0..90).step_by(5).collect()),
        // Простой клип сомнений не вызывает.
        (LookPace::WhenInDoubt, vec![0]),
    ];
    for (pace, expected) in paces {
        let Followed { path, asked } = follow(&order, pace, knows);
        assert_eq!(asked, expected, "{pace:?}");
        assert_eq!(path.len(), 90);
        for (frame, sighting) in (0..).zip(&path) {
            // Очертания грубее десяти пикселей, а путь точен до долей: движение ведёт трекер.
            assert!(
                miss(sighting, sliding(frame)) < 0.4,
                "{pace:?}, кадр {frame}"
            );
            assert_eq!(sighting.trust, Trust::Sure);
        }
    }
}

/// Предмет на сорок пятом кадре перепрыгивает на другой край.
fn jumping(frame: i32) -> [f64; 2] {
    [if frame < 45 { 110.0 } else { 520.0 }, 180.0]
}

#[test]
fn the_network_shows_where_the_object_went() {
    let file = moving("guide-jump.mkv", "", "if(lt(n\\,45)\\,30\\,440)", "120", "");
    let order = order(file, 0.0, jumping(0), SIZE);
    let alone = {
        let mut path = Vec::new();
        track(&gpu(), &neural(), &order, &|| true, &mut |sighting, _| {
            path.push(sighting);
        })
        .unwrap();
        path
    };
    assert!(miss(&alone[80], jumping(80)) > 100.0, "сам он не находит");
    let Followed { path, .. } = follow(&order, every(5), |frame| Some((jumping(frame), SIZE)));
    for (frame, sighting) in (0..).zip(&path) {
        // Переход может прийтись между взглядами.
        if !(44..50).contains(&frame) {
            let miss = miss(sighting, jumping(frame));
            assert!(miss < 1.0, "кадр {frame}: промах {miss:.2}, {sighting:?}");
            assert_eq!(sighting.trust, Trust::Sure, "кадр {frame}");
        }
    }
}

#[test]
fn the_network_overrules_a_confident_mistake() {
    // Узор на месте все три секунды, но сеть знает, что предмет ушёл: так бывает, когда трекер
    // зацепился за фон.
    let file = moving("guide-gone.mkv", "", "240", "120", "");
    let order = order(file, 0.0, [320.0, 180.0], SIZE);
    let knows: fn(i32) -> Seen = |frame| {
        let is_away = (30..60).contains(&frame);
        (!is_away).then_some(([320.0, 180.0], SIZE))
    };
    let Followed { path, asked } = follow(&order, every(5), knows);
    for (frame, sighting) in (0..).zip(&path) {
        let expected = if (30..60).contains(&frame) {
            Trust::Hidden
        } else {
            Trust::Sure
        };
        assert_eq!(sighting.trust, expected, "кадр {frame}");
    }
    // Пока трекер спорит, сеть смотрит на каждый кадр и возвращение замечает сразу.
    assert!((30..=60).all(|frame| asked.contains(&frame)), "{asked:?}");
}

#[test]
fn a_spoiled_network_is_shown_the_object_again() {
    // Ответ портится на двадцатом кадре, а на сорок пятом предмет прыгает: без сети его не найти.
    let file = moving("guide-jump.mkv", "", "if(lt(n\\,45)\\,30\\,440)", "120", "");
    let order = order(file, 0.0, jumping(0), SIZE);
    let knows: fn(i32) -> Seen = |frame| Some((jumping(frame), SIZE));
    let Followed { path, asked } = follow_spoiled(&order, every(5), knows, Spoiled::At(20));
    assert!(asked.contains(&20) && asked.contains(&25), "{asked:?}");
    for (frame, sighting) in (0..).zip(&path) {
        if !(44..50).contains(&frame) {
            assert!(miss(sighting, jumping(frame)) < 1.0, "кадр {frame}");
            assert_eq!(sighting.trust, Trust::Sure, "кадр {frame}");
        }
    }
}

#[test]
fn an_object_that_changed_its_look_is_followed_again() {
    // С сорокового кадра на том же предмете другой узор: знакомых точек не осталось.
    let file = moving(
        "guide-repaint.mkv",
        "",
        "100+2*n",
        "100",
        ",negate=enable=gte(n\\,40)",
    );
    let order = order(file, 0.0, sliding(0), SIZE);
    let Followed { path, asked } = follow(&order, LookPace::WhenInDoubt, |frame| {
        Some((sliding(frame), SIZE))
    });
    for (frame, sighting) in (0..).zip(&path) {
        let miss = miss(sighting, sliding(frame));
        assert_ne!(sighting.trust, Trust::Hidden, "кадр {frame}");
        // Одно место прочитано по грубым очертаниям, поэтому допуск — их клетка.
        assert!(miss < 8.0, "кадр {frame}: промах {miss:.2}");
    }
    assert!(asked.len() < 10, "дальше трекер справляется сам: {asked:?}");
}

/// Ведёт предмет, который на сороковом кадре меняет узор: место и размер тогда известны только сети.
fn size_after_a_repaint(knows: fn(i32) -> Seen) -> f64 {
    let file = moving(
        "guide-repaint.mkv",
        "",
        "100+2*n",
        "100",
        ",negate=enable=gte(n\\,40)",
    );
    let order = order(file, 0.0, sliding(0), SIZE);
    let Followed { path, .. } = follow(&order, every(5), knows);
    let sides = path[60].surface.sides();
    sides[0] * WIDTH / SIZE[0]
}

#[test]
fn an_outline_that_changed_on_the_way_does_not_change_the_size() {
    // Предмет повернулся, и сеть давно видит его очертания втрое меньше, чем вначале.
    let grown = size_after_a_repaint(|frame| {
        let size = if frame < 10 { SIZE } else { [60.0, 40.0] };
        Some((sliding(frame), size))
    });
    assert!((0.95..1.05).contains(&grown), "{grown}");
}

#[test]
fn a_part_of_the_object_is_not_taken_for_a_smaller_object() {
    // Сеть потеряла предмет вместе с трекером и узнаёт только кусок.
    let grown = size_after_a_repaint(|frame| {
        let size = if frame < 40 { SIZE } else { [60.0, 40.0] };
        Some((sliding(frame), size))
    });
    assert!((0.95..1.05).contains(&grown), "{grown}");
}

#[test]
fn an_object_leaving_the_frame_keeps_its_way() {
    // Предмет едет влево за край. Сеть видит только остаток, и его середина от края не уходит.
    let place = |frame: i32| [f64::from(240 - 6 * frame), 180.0];
    let file = moving("guide-leave.mkv", "", "160-6*(n-1)", "120", "");
    let order = order(file, 0.0, place(0), SIZE);
    let knows: fn(i32) -> Seen = |frame| {
        let right = f64::from(320 - 6 * frame);
        let left = (right - 160.0).max(0.0);
        (right > 12.0).then_some(([(left + right) / 2.0, 180.0], [right - left, 120.0]))
    };
    let Followed { path, .. } = follow(&order, every(5), knows);
    for (frame, sighting) in (0..50).zip(&path) {
        let miss = miss(sighting, place(frame));
        assert!(miss < 12.0, "кадр {frame}: промах {miss:.1}, {sighting:?}");
    }
    assert_eq!(path[70].trust, Trust::Hidden);
}

#[test]
fn a_network_that_sees_nothing_in_the_box_does_not_interfere() {
    let file = moving("guide-slide.mkv", "", "100+2*n", "100", "");
    let order = order(file, 0.0, sliding(0), SIZE);
    let Followed { path, asked } = follow(&order, every(1), |_| None);
    assert_eq!(asked, [0]);
    let is_sure = |sighting: &Sighting| sighting.trust == Trust::Sure;
    assert!(path.len() == 90 && path.iter().all(is_sure));
}

/// Настоящая очередь нейросетей и настоящий файл; модель крошечная.
#[test]
fn a_file_is_followed_with_a_network_from_disk() {
    let folder = std::env::temp_dir().join(format!("fasticreator-guide-{}", std::process::id()));
    tiny_follow_model(&folder);
    let file = moving("guide-slide.mkv", "", "100+2*n", "100", "");
    let recognition = |model: PathBuf| {
        Some(Recognition {
            model,
            pace: every(5),
        })
    };
    let mut order = TrackOrder {
        recognition: recognition(folder.clone()),
        ..order(file, 1.0, sliding(30), SIZE)
    };
    let mut frames = 0;
    let mut count = |_, _| frames += 1;
    track(&gpu(), &neural(), &order, &|| true, &mut count).unwrap();
    assert_eq!(frames, 90);
    std::fs::remove_dir_all(&folder).unwrap();
    // Модель удалили: поиск честно не удался, а не пошёл молча без сети.
    order.recognition = recognition(folder.join("absent"));
    assert!(track(&gpu(), &neural(), &order, &|| true, &mut |_, _| ()).is_err());
}

/// Чужое задание, которое занимает очередь нейросетей, пока не отпустят.
struct Occupying {
    began: mpsc::Sender<()>,
    until: mpsc::Receiver<()>,
}

impl Job for Occupying {
    type Output = ();

    fn step(&mut self, _: &Desk) -> std::result::Result<Step<()>, NeuralError> {
        self.began.send(()).unwrap();
        // Дольше проверка не ждёт: обязана упасть, а не зависнуть.
        let _ = self.until.recv_timeout(Duration::from_secs(60));
        Ok(Step::Done(()))
    }
}

/// Очередь сетей занята чужим, и свою модель поиск ещё не получил. Стоять он обязан не молча: его спрашивают, нужен ли он, и бросают сразу.
#[test]
fn a_search_behind_another_network_is_stopped_at_once() {
    let folder = std::env::temp_dir().join(format!("fasticreator-behind-{}", std::process::id()));
    tiny_follow_model(&folder);
    let file = moving("guide-slide.mkv", "", "100+2*n", "100", "");
    let order = TrackOrder {
        recognition: Some(Recognition {
            model: folder.clone(),
            pace: every(5),
        }),
        ..order(file, 1.0, sliding(30), SIZE)
    };
    let own = Neural::start(gpu(), || {}).unwrap();
    let (began, has_begun) = mpsc::channel();
    let (release, until) = mpsc::channel();
    let occupied = own.run(Urgency::Interactive, Occupying { began, until });
    has_begun.recv_timeout(Duration::from_secs(60)).unwrap();
    let questions = Cell::new(0);
    let is_wanted = || {
        questions.set(questions.get() + 1);
        questions.get() < 4
    };
    let mut frames = 0;
    let outcome = track(&gpu(), &own, &order, &is_wanted, &mut |_, _| frames += 1);
    assert_eq!(outcome, Err(crate::error::EngineError::Cancelled));
    assert_eq!((questions.get(), frames), (4, 0));
    release.send(()).unwrap();
    drop(occupied);
    std::fs::remove_dir_all(&folder).unwrap();
}
