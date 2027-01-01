#![allow(clippy::unwrap_used)]
//! Рука проходит перед поверхностью на ролике с точной разметкой: от чтения файла до готового
//! кадра, где она закрывает и наклейку.
use super::{shelf::path_of, *};
use crate::{
    error::EngineError,
    render::{FrameRenderer, RenderPace},
    stacks::Lack,
    test_support::*,
    time::MediaTime,
    timeline::*,
    tracking::steady_tests::{behind_a_hand, is_under_the_hand, known},
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

const WIDTH: f64 = 640.0;
const HEIGHT: f64 = 360.0;
/// Рука проходит один раз.
const FRAMES: i32 = 300;

/// Папка для накидок. Удаляется вместе с тестом.
pub(super) struct Folder(PathBuf);

impl Folder {
    pub(super) fn new(name: &str) -> Self {
        let name = format!("fasticreator-veils-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub(super) fn shelf(&self) -> VeilShelf {
        VeilShelf::new(self.0.clone())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn moment(frame: i32) -> MediaTime {
    seconds(f64::from(frame) / 30.0)
}

fn veil(source: PathBuf, shelf: VeilShelf, surface: impl Fn(i32) -> Quad) -> Arc<Veil> {
    let frames = (0..FRAMES).map(|frame| VeilFrame {
        from: moment(frame),
        surface: surface(frame).map(|[x, y]| [x / WIDTH - 0.5, (y - HEIGHT / 2.0) / WIDTH]),
        is_sure: true,
    });
    Arc::new(Veil {
        source,
        profile: None,
        frames: frames.collect(),
        shelf,
    })
}

pub(super) fn make(veil: &Arc<Veil>) -> Result<(), NotMade> {
    let need = VeilNeed {
        clip: 1,
        veil: veil.clone(),
    };
    make_now(&gpu(), &[need], &AtomicBool::new(false), &mut |_| {})
}

#[test]
fn the_hand_is_cut_out_along_its_edge() {
    let folder = Folder::new("edge");
    let veil = veil(behind_a_hand(), folder.shelf(), known);
    let clock = Instant::now();
    make(&veil).unwrap();
    println!(
        "{:.1} мс на кадр",
        clock.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES)
    );
    let open = OpenVeil::open(&veil).unwrap().unwrap();
    let square = Quad([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    let mut worst: f64 = 1.0;
    for frame in (0..FRAMES).step_by(7) {
        let cover = open.cover(open.frame_at(moment(frame)).unwrap());
        let to_frame = Projection::between(&square, &whole_view(&known(frame)).unwrap()).unwrap();
        let (mut right, mut wrong, mut hidden) = (0, 0, 0);
        for point in (0..POINTS).step_by(13) {
            let at = [point % SIDE, point / SIDE].map(|side| (side as f64 + 0.5) / SIDE as f64);
            // Только сама поверхность: вокруг неё чужой фон, и он движется.
            if !at.iter().all(|side| (0.21..0.79).contains(side)) {
                continue;
            }
            let is_hidden = is_under_the_hand(frame, to_frame.apply(at).unwrap());
            let is_covered = cover.as_ref().is_some_and(|cover| cover[point] >= 128);
            hidden += u32::from(is_hidden);
            right += u32::from(is_hidden && is_covered);
            wrong += u32::from(is_hidden != is_covered);
        }
        if hidden < 600 {
            assert!(wrong < 250, "кадр {frame}: лишнее {wrong}");
        } else {
            let share = f64::from(right) / f64::from(right + wrong);
            worst = worst.min(share);
        }
    }
    println!("худшее совпадение {worst:.3}");
    assert!(worst > 0.9, "{worst}");
}

/// Белая наклейка лежит ровно на поверхности.
fn sticker(veil: Option<Arc<Veil>>, frame: i32) -> Timeline {
    let file = media(
        "veil-white.mkv",
        "-f lavfi -i color=white:s=640x360:r=30:d=1 -c:v ffv1",
    );
    let corners = known(frame).map(|[x, y]| [x - WIDTH / 2.0, y - HEIGHT / 2.0]);
    let whole = Quad::upright([0.0, 0.0], [WIDTH, HEIGHT]);
    let style = VisualStyle {
        laid: Projection::between(&whole, &corners).unwrap(),
        veil: Some(VeilSight {
            moment: moment(frame),
            on_frame: corners,
            hides: true,
            settles: false,
        }),
        ..VisualStyle::default()
    };
    let content = |file, at| VisualContent::Media(MediaSegment::new(Material::File(file), at));
    let mut top = clip(1, content(file, MediaTime::ZERO), style);
    top.veil = veil;
    let below = clip(
        2,
        content(behind_a_hand(), moment(frame)),
        VisualStyle::default(),
    );
    timeline(vec![vec![below], vec![top]])
}

#[test]
fn what_lies_on_the_surface_goes_behind_the_hand() {
    let folder = Folder::new("render");
    let veil = veil(behind_a_hand(), folder.shelf(), known);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = 110;
    let mut shown = |veil: Option<&Arc<Veil>>| {
        let timeline = sticker(veil.cloned(), frame);
        let frame = renderer.render(&timeline, MediaTime::ZERO, CANVAS).unwrap();
        assert!(frame.issues.is_empty(), "{:?}", frame.issues);
        (read_pixels(&frame), frame.lacking)
    };
    let nothing = BTreeSet::new();
    // Рука сейчас слева, правее неё поверхность открыта.
    let (hidden, open) = ([290.0, 180.0], [360.0, 180.0]);
    assert!(is_under_the_hand(frame, hidden));
    assert!(!is_under_the_hand(frame, open));
    let white = |picture: &Pixels, [x, y]: [f64; 2]| {
        let color = picture.at(x / WIDTH, y / HEIGHT);
        color.iter().all(|it| *it > 245)
    };
    let (plain, lacking) = shown(None);
    assert_eq!(lacking, nothing);
    assert!(
        white(&plain, hidden) && white(&plain, open),
        "{:?} {:?}",
        plain.at(hidden[0] / WIDTH, 0.5),
        plain.at(open[0] / WIDTH, 0.5)
    );
    // Накидки ещё нет: наклейка видна целиком, а кадр не ждёт.
    let (waiting, lacking) = shown(Some(&veil));
    assert!(white(&waiting, hidden));
    assert_eq!(lacking, BTreeSet::from([Lack::Cover]));
    make(&veil).unwrap();
    let (covered, lacking) = (0..20).map(|_| shown(Some(&veil))).last().unwrap();
    assert_eq!(lacking, nothing);
    assert!(white(&covered, open));
    let grey = |picture: &Pixels| {
        (230..300)
            .filter(|x| !white(picture, [f64::from(*x), 180.0]))
            .count()
    };
    assert!(grey(&covered) > 64, "{}", grey(&covered));
}

#[test]
fn a_surface_that_changes_itself_is_refused_and_work_can_be_stopped() {
    let folder = Folder::new("refuse");
    // Каждую четверть секунды на поверхности новая картинка.
    let busy = media(
        "veil-busy.mkv",
        "-f lavfi -i color=gray:s=16x10:r=4:d=10,noise=alls=100:allf=t,scale=640:360,fps=30 -c:v ffv1 -pix_fmt yuv420p",
    );
    let still = |_| Quad::upright([320.0, 180.0], [300.0, 200.0]);
    let busy = veil(busy, folder.shelf(), still);
    // Отказ накидки экспорт не останавливает, но и готовой она не считается.
    make(&busy).unwrap();
    assert!(!path_of(&busy).unwrap().exists());

    let told = cover_up(&gpu(), &busy, u64::MAX, &mut |_| true);
    assert_eq!(told, Err(EngineError::SurfaceChanges));

    // Начатую работу бросают, когда она больше не нужна, а в следующий раз доводят до конца.
    let hand = veil(behind_a_hand(), folder.shelf(), known);
    let left = cover_up(&gpu(), &hand, u64::MAX, &mut |share| share == 0.0);
    assert_eq!(left, Err(EngineError::Cancelled));
    assert!(!path_of(&hand).unwrap().exists());
    let mut last = 0.0;
    let whole = cover_up(&gpu(), &hand, u64::MAX, &mut |share| {
        assert!(share >= last, "доля пошла назад: {last} → {share}");
        last = share;
        true
    });
    assert_eq!(whole, Ok(()));
    assert!(last > 0.9 && path_of(&hand).unwrap().exists());
    // Готовую не считают заново.
    let again = cover_up(&gpu(), &hand, u64::MAX, &mut |_| panic!("считают заново"));
    assert_eq!(again, Ok(()));
}

/// Ролик заменили, пока по нему считали накидку. Она о прежнем, и на полку не ложится.
#[test]
fn a_veil_is_not_kept_for_a_file_replaced_meanwhile() {
    let folder = Folder::new("replaced");
    let source = folder.0.join("hand.mkv");
    std::fs::copy(behind_a_hand(), &source).unwrap();
    let hand = veil(source.clone(), folder.shelf(), known);
    let former = path_of(&hand).unwrap();
    let mut is_replaced = false;
    let told = cover_up(&gpu(), &hand, u64::MAX, &mut |share| {
        if share > 0.9 && !std::mem::replace(&mut is_replaced, true) {
            replace_file(&source, &quadrants());
        }
        true
    });
    assert!(is_replaced);
    assert_eq!(told, Err(EngineError::SourceChanged(source)));
    assert!(!former.exists() && !path_of(&hand).unwrap().exists());
}
