//! Частицы садятся на человека из съёмки: силуэт берут прямо с плёнки маски, видео при этом не читают.
use super::*;
use crate::render::meeting::{lit, montage_of, rain};

/// Место снятого кадра во весь холст, из которого вырезан предмет.
fn plate(cutout: &Arc<Cutout>) -> Vec<VisualTrack> {
    let content = VisualContent::Plate(Plate {
        segment: segment(cutout.source.clone(), 0.0),
        sides: [1920.0, 1080.0],
    });
    let mut clip = clip(9, content, VisualStyle::default());
    clip.range = range(0.0, 100.0);
    clip.masks = vec![object(cutout)].into();
    vec![VisualTrack {
        clips: vec![clip],
        transitions: Vec::new(),
    }]
}

/// Предмет — полоса посреди кадра, от левого края до правого.
fn band() -> Cover {
    cover(|x, y| (0.35..0.65).contains(&x) && (0.45..0.55).contains(&y))
}

/// Пока маски нет, частицы летят насквозь, а как только её досчитали, картинка меняется сама.
#[test]
fn particles_wait_for_the_mask_and_then_land_on_it() {
    let shelf = Shelf::new("dust-lands");
    let cutout = cutout(&shelf, solid("FFFFFF"));
    let neighbours = DustNeighbours {
        lands_on: plate(&cutout),
        ..DustNeighbours::default()
    };
    let montage = montage_of(&rain(LandingKind::Stays), neighbours);
    let mut renderer = renderer();
    let below = |pixels: &Pixels| lit(pixels, [0.0, 50.0], [80.0, 40.0]);
    let waiting = shoot(&mut renderer, &montage, seconds(4.0));
    assert!(below(&waiting) > 20);

    still(&cutout, &band());
    std::thread::sleep(std::time::Duration::from_millis(500));
    let ready = shoot(&mut renderer, &montage, seconds(4.0));
    assert_eq!(below(&ready), 0);
    let top = lit(&ready, [0.0, -20.0], [90.0, 6.0]);
    assert!(top > 200, "{top}");
    // Готовое состояние — то же, что у нового рендерера, который маску уже застал.
    let fresh = shoot(&mut super::renderer(), &montage, seconds(4.0));
    assert!(fresh == ready);
}

/// Маску заказывают и тогда, когда сам клип её не показывает: иначе в экспорте снег прошёл бы насквозь.
#[test]
fn the_mask_of_a_neighbour_is_ordered_too() {
    let shelf = Shelf::new("dust-orders");
    let cutout = cutout(&shelf, solid("FFFFFF"));
    let neighbours = DustNeighbours {
        lands_on: plate(&cutout),
        ..DustNeighbours::default()
    };
    let mut montage = montage_of(&rain(LandingKind::Stays), neighbours);
    // Сам клип лежит ниже, под тем же номером и без маски.
    let content = VisualContent::Media(segment(cutout.source.clone(), 0.0));
    let track = VisualTrack {
        clips: vec![clip(9, content, VisualStyle::default())],
        transitions: Vec::new(),
    };
    montage.visual_tracks.insert(0, track);
    let needs = montage.cutouts_to_make();
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].cutout, cutout);
}

/// Сколько стоит прыжок через полминуты съёмки с маской 1080p и сколько — обычный кадр. Запускать с
/// `--release -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn a_person_in_the_snow_costs() {
    let shelf = Shelf::new("dust-costs");
    let cutout = cutout(&shelf, solid("FFFFFF"));
    let mut film = fine(&cutout);
    for frame in 0..1200 {
        let start = f64::from(frame) / 30.0;
        let middle = 0.5 + (start * 0.7).sin() * 0.1;
        let person = cover_of([1920, 1080], |x, y| {
            let head = ((x - middle) * 1.8).hypot(y - 0.35) < 0.12;
            head || (y > 0.5 && (x - middle).abs() < 0.12 + (y - 0.5) * 0.3)
        });
        film.add(range(start, start + 1.0 / 30.0), &person).unwrap();
    }
    let mut meeting = rain(LandingKind::Stays);
    meeting.snow.plan.longest_life = 30.0;
    let neighbours = DustNeighbours {
        lands_on: plate(&cutout),
        ..DustNeighbours::default()
    };
    let mut montage = montage_of(&meeting, neighbours);
    montage.duration = seconds(40.0);
    montage.visual_tracks[0].clips[0].range = range(0.0, 40.0);
    let mut renderer = renderer();
    let mut timed = |at: f64| {
        let started = std::time::Instant::now();
        let frame = renderer.render(&montage, seconds(at), CANVAS).unwrap();
        let limit = std::time::Duration::from_secs(5);
        gpu().wait(frame.submission.unwrap(), limit).unwrap();
        started.elapsed()
    };
    eprintln!("прыжок на 32-ю секунду: {:?}", timed(32.0));
    let mut usual: Vec<_> = (1..90)
        .map(|frame| timed(32.0 + f64::from(frame) / 60.0))
        .collect();
    usual.sort();
    eprintln!("обычный кадр: {:?}, худший {:?}", usual[45], usual[88]);
    eprintln!("назад на 25-ю: {:?}", timed(25.0));
}
