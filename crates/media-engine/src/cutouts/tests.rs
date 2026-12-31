#![allow(clippy::unwrap_used)]
//! Маска на весь отрезок файла: от чтения кадров до плёнки, которую увидит рендер.
use super::{
    Check, Films, MakingOrder, OpenFilm,
    beside::with_neighbours,
    film::{Cover, FilmWriter},
    making::{Watch, make},
    missing,
    scouts::{Crew, Edger, First, Holder, IsWanted},
};
use crate::{
    error::{EngineError, Result},
    test_support::{counter, counter_gray, gpu, range, read_texture, seconds},
    time::MediaRange,
    timeline::{
        Cutout, CutoutNeed, CutoutShelf, Does, EdgeCare, Figure, FixedShape, Mark, PixelSize, Start,
    },
};
use gpu::Texture;
use neural::{
    follow::Hint,
    matte::{Band, Inside, Order},
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

const SIDE: u32 = 16;

/// Плёнки одного теста. Удаляются вместе с ним.
pub(super) struct Shelf(pub(super) PathBuf);

impl Shelf {
    pub(super) fn new(name: &str) -> Self {
        let own = format!("fasticreator-cutouts-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(own);
        let _ = std::fs::remove_dir_all(&folder);
        Self(folder)
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn need(shelf: &Shelf, at: f64, span: MediaRange) -> CutoutNeed {
    CutoutNeed {
        cutout: Arc::new(Cutout {
            source: counter(),
            profile: None,
            at: seconds(at),
            start: Start::Hint(Hint::point([0.5, 0.5])),
            follower: "трекер".into(),
            edge: Some(EdgeCare {
                model: "край".into(),
                band: Band {
                    reach: 0.02,
                    inside: Inside::Solid,
                },
                detail: 1080,
            }),
            shelf: CutoutShelf::new(shelf.0.clone()),
        }),
        span,
    }
}

/// Подставные сети. Форма — яркость показанного кадра, поэтому по плёнке видно, тот ли это кадр.
#[derive(Clone, Default)]
struct Stub {
    /// Что и в каком порядке смотрели: «п» — показали, «ф» — форма, «к» — край.
    seen: Rc<RefCell<String>>,
    /// Чем показали предмет.
    first: Rc<RefCell<Option<First>>>,
    /// Сколько клеток велено предмету на каждом кадре.
    ordered: Rc<RefCell<Vec<usize>>>,
}

fn brightness(picture: &Texture) -> u8 {
    let pixels = read_texture(picture);
    pixels.at(0.5, 0.5)[0]
}

impl Stub {
    fn count(&self, letter: char) -> usize {
        self.seen.borrow().matches(letter).count()
    }

    fn cover(&self, letter: char, picture: &Texture) -> Cover {
        self.seen.borrow_mut().push(letter);
        Cover {
            width: SIDE,
            height: SIDE,
            points: vec![brightness(picture); (SIDE * SIDE) as usize],
        }
    }
}

impl Holder for Stub {
    fn side(&self) -> u32 {
        SIDE
    }

    fn show(&mut self, picture: &Texture, first: First, _: IsWanted<'_>) -> Result<Cover> {
        self.first.replace(Some(first));
        Ok(self.cover('п', picture))
    }

    fn find(&mut self, picture: &Texture, _: IsWanted<'_>) -> Result<Cover> {
        Ok(self.cover('ф', picture))
    }
}

impl Edger for Stub {
    fn draw(
        &mut self,
        picture: &Texture,
        rough: &Cover,
        orders: &[Order],
        _: IsWanted<'_>,
    ) -> Result<Cover> {
        let fine = self.cover('к', picture);
        if orders.is_empty() {
            assert_eq!(
                fine.points, rough.points,
                "форма и кадр — об одном и том же"
            );
        }
        let is_object = |order: &&Order| **order == Order::Object;
        self.ordered
            .borrow_mut()
            .push(orders.iter().filter(is_object).count());
        Ok(fine)
    }
}

impl Crew for Stub {
    fn holder(&self, _: IsWanted<'_>) -> Result<Box<dyn Holder>> {
        Ok(Box::new(self.clone()))
    }

    fn edger(
        &self,
        _: &EdgeCare,
        _: PixelSize,
        side: u32,
        _: IsWanted<'_>,
    ) -> Result<Box<dyn Edger>> {
        assert_eq!(side, SIDE);
        Ok(Box::new(self.clone()))
    }
}

fn run(stub: &Stub, need: &CutoutNeed, order: MakingOrder) -> Vec<f32> {
    let shares = RefCell::new(Vec::new());
    let watch = Watch {
        is_wanted: &|| true,
        report: &|share| shares.borrow_mut().push(share),
    };
    make(&gpu(), stub, need, (order, Check::Index), &watch).unwrap();
    shares.into_inner()
}

/// Кадры плёнки стоят на своих местах.
fn check(film: &OpenFilm, frames: std::ops::Range<u32>) {
    for frame in frames {
        let moment = seconds((f64::from(frame) + 0.5) / 30.0);
        let cover = film.cover_at(moment).unwrap().unwrap();
        let given = f64::from(cover.points[0]);
        assert!(
            // Соседние кадры отличаются на 43.
            (given - counter_gray(frame)).abs() < 6.0,
            "кадр {frame}: {given} вместо {}",
            counter_gray(frame)
        );
    }
}

fn open(need: &CutoutNeed) -> (OpenFilm, OpenFilm) {
    let films = Films::of(&need.cutout).unwrap();
    (
        OpenFilm::open(&films.rough).unwrap(),
        OpenFilm::open(&films.fine.unwrap()).unwrap(),
    )
}

#[test]
fn the_mask_spreads_both_ways_from_the_shown_frame() {
    let shelf = Shelf::new("spread");
    let shown = need(&shelf, 0.51, range(0.2, 0.9));
    assert_eq!(missing(vec![shown.clone()], &|| true).unwrap().len(), 1);
    // Крайним кадрам нужны соседи: один раньше и два позже.
    let need = with_neighbours(&gpu(), &shown).unwrap();
    assert_eq!(need.span, range(5.0 / 30.0, 29.0 / 30.0));
    let stub = Stub::default();
    let shares = run(&stub, &need, MakingOrder::Whole);
    assert!(
        shares.is_sorted() && shares.last() == Some(&1.0),
        "{shares:?}"
    );
    // Показанный кадр — общий: в каждую сторону с него начинает свой трекер.
    let order = stub.seen.borrow().clone();
    assert!(order.starts_with("пкпфкфк"), "{order}");
    let (rough, fine) = open(&need);
    check(&rough, 5..29);
    check(&fine, 5..29);
    assert!(
        fine.cover_at(seconds(1.0)).unwrap().is_none(),
        "лишнего не считали"
    );
    assert!(missing(vec![shown.clone()], &|| true).unwrap().is_empty());
    assert_eq!(with_neighbours(&gpu(), &shown).unwrap(), need);

    // Второй раз считать нечего.
    let again = Stub::default();
    run(&again, &need, MakingOrder::Whole);
    assert_eq!(again.seen.borrow().as_str(), "");
}

#[test]
fn a_longer_clip_adds_only_what_is_missing() {
    let shelf = Shelf::new("longer");
    let short = need(&shelf, 0.51, range(0.4, 0.6));
    run(&Stub::default(), &short, MakingOrder::Whole);
    let long = need(&shelf, 0.51, range(0.4, 0.8));
    let stub = Stub::default();
    run(&stub, &long, MakingOrder::Whole);
    // Трекеру нужна память, поэтому он снова идёт от показанного кадра, но край готовых кадров не трогают, и
    // назад никто не идёт.
    assert_eq!(
        (stub.count('п'), stub.count('к')),
        (1, 6),
        "{:?}",
        stub.seen
    );
    check(&open(&long).1, 12..24);

    // Другой край: следить за предметом заново не нужно.
    let mut other = Cutout::clone(&long.cutout);
    other.edge.as_mut().unwrap().band.reach = 0.05;
    let other = CutoutNeed {
        cutout: Arc::new(other),
        ..long
    };
    let stub = Stub::default();
    run(&stub, &other, MakingOrder::Whole);
    assert_eq!(
        (stub.count('п'), stub.count('ф'), stub.count('к')),
        (0, 0, 12)
    );
}

#[test]
fn the_shape_of_the_whole_clip_can_come_first() {
    let shelf = Shelf::new("rough");
    let need = need(&shelf, 0.51, range(0.3, 0.8));
    let stub = Stub::default();
    let shares = run(&stub, &need, MakingOrder::RoughFirst);
    assert!(shares.is_sorted(), "{shares:?}");
    let order = stub.seen.borrow().clone();
    let first_edge = order.find('к').unwrap();
    assert!(!order[first_edge..].contains(['п', 'ф']), "{order}");
    check(&open(&need).1, 9..24);
}

#[test]
fn stopped_work_goes_on_where_it_stopped() {
    let shelf = Shelf::new("stopped");
    let need = need(&shelf, 0.51, range(0.2, 0.9));
    let left = Cell::new(10);
    let watch = Watch {
        is_wanted: &|| {
            left.set(left.get() - 1);
            left.get() > 0
        },
        report: &|_| {},
    };
    let stub = Stub::default();
    let outcome = make(
        &gpu(),
        &stub,
        &need,
        (MakingOrder::Whole, Check::Index),
        &watch,
    );
    assert_eq!(outcome, Err(EngineError::Cancelled));
    let ready = stub.count('к');
    // Готовые кадры уже видны вокруг показанного.
    check(&open(&need).1, 13..18);
    let stub = Stub::default();
    run(&stub, &need, MakingOrder::Whole);
    assert_eq!(ready + stub.count('к'), 21);
    check(&open(&need).1, 6..27);
}

/// Сеть, которую загружают с диска, пока её не бросят.
struct Slow {
    films: Films,
}

impl Crew for Slow {
    fn holder(&self, is_wanted: IsWanted<'_>) -> Result<Box<dyn Holder>> {
        // Пока она загружается, плёнку берёт экспорт.
        let of_export = FilmWriter::open(&self.films.rough, &|| false);
        assert!(of_export.is_ok(), "плёнка занята, хотя писать в неё нечего");
        while is_wanted() {}
        Err(EngineError::Cancelled)
    }

    fn edger(&self, _: &EdgeCare, _: PixelSize, _: u32, _: IsWanted<'_>) -> Result<Box<dyn Edger>> {
        unreachable!("до края не дошло")
    }
}

/// Модель загружается и две минуты. Плёнка всё это время свободна, а передумать можно и посреди загрузки.
#[test]
fn a_network_is_loaded_before_the_films_are_taken_and_can_be_dropped() {
    let shelf = Shelf::new("loading");
    let need = need(&shelf, 0.51, range(0.2, 0.9));
    let films = Films::of(&need.cutout).unwrap();
    let left = Cell::new(3);
    let watch = Watch {
        is_wanted: &|| {
            left.set(left.get() - 1);
            left.get() > 0
        },
        report: &|_| {},
    };
    for order in [MakingOrder::Whole, MakingOrder::RoughFirst] {
        left.set(3);
        let films = films.clone();
        let outcome = make(
            &gpu(),
            &Slow { films },
            &need,
            (order, Check::Index),
            &watch,
        );
        assert_eq!(outcome, Err(EngineError::Cancelled));
        assert_eq!(left.get(), 0, "спрашивали, пока загружалась");
    }
}

#[test]
fn half_of_a_cut_clip_finds_the_object_shown_in_the_other_half() {
    let shelf = Shelf::new("half");
    let need = need(&shelf, 0.51, range(0.7, 0.9));
    let stub = Stub::default();
    run(&stub, &need, MakingOrder::Whole);
    check(&open(&need).1, 21..27);
    assert_eq!(stub.count('к'), 6, "край лишних кадров не считали");
}

#[test]
fn the_mask_reaches_both_ends_of_the_file() {
    let shelf = Shelf::new("ends");
    // Клип просит больше, чем есть в файле.
    let need = need(&shelf, 0.51, range(0.0, 100.0));
    let wide = with_neighbours(&gpu(), &need).unwrap();
    run(&Stub::default(), &wide, MakingOrder::Whole);
    assert!(missing(vec![need.clone()], &|| true).unwrap().is_empty());
    let (_, fine) = open(&need);
    let last = fine.cover_at(seconds(99.0)).unwrap().unwrap();
    assert!(last.points[0] > 0);
}

/// Правка на своём кадре: дальше ведут исправленную форму, а мазок едет вместе с картинкой.
#[test]
fn a_fixed_shape_is_followed_and_its_strokes_ride_along() {
    let shelf = Shelf::new("fixed");
    let plain = need(&shelf, 0.51, range(0.4, 0.7));
    let mark = Mark {
        does: Does::Add,
        figure: Figure::Stroke { reach: 0.2 },
        points: vec![[0.3, 0.5], [0.7, 0.5]],
    };
    let fixed = FixedShape {
        side: SIDE,
        shares: vec![0; (SIDE * SIDE) as usize],
        marks: vec![mark],
    };
    let fixed = CutoutNeed {
        cutout: Arc::new(Cutout {
            start: Start::Fixed(Arc::new(fixed)),
            ..Cutout::clone(&plain.cutout)
        }),
        ..plain.clone()
    };
    let names = [&plain, &fixed].map(|need| Films::of(&need.cutout).unwrap());
    assert_ne!(names[0], names[1]);
    let stub = Stub::default();
    run(&stub, &fixed, MakingOrder::Whole);
    let Some(First::Shape(shape)) = stub.first.take() else {
        panic!("показали не форму");
    };
    let middle = (SIDE / 2 * SIDE + SIDE / 2) as usize;
    assert_eq!((shape.points[middle], shape.points[0]), (255, 0));
    let ordered = stub.ordered.take();
    assert_eq!(ordered.len(), 9);
    assert!(ordered.iter().all(|count| *count > 10), "{ordered:?}");
    // Прерванную работу продолжают с диска, но мазок всё равно доезжает до каждого кадра.
    std::fs::remove_file(Films::of(&fixed.cutout).unwrap().fine.unwrap()).unwrap();
    let stub = Stub::default();
    run(&stub, &fixed, MakingOrder::Whole);
    assert_eq!(stub.count('п') + stub.count('ф'), 0);
    assert_eq!(stub.ordered.take(), ordered);
}
