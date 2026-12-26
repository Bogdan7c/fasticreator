//! Улучшенный материал доходит до экрана: приближённый клип становится чётче, а цвет и место остаются прежними.
#![allow(clippy::unwrap_used)]
use super::{make::detail_part, *};
use crate::{
    denoise::{CleanShelf, NoiseCleaning},
    films::tests::plain_film,
    render::{FrameRenderer, RenderPace},
    smooth::{SmoothLook, SmoothShelf},
    test_support::*,
    timeline::{FrameFill, RetouchMark, VisualContent, VisualStyle},
};
use neural::Neural;
use std::{path::PathBuf, sync::atomic::AtomicBool};

const SIZE: PixelSize = PixelSize {
    width: 320,
    height: 180,
};

/// Ровные цветные плитки с острыми краями едут по две точки за кадр. Файл вдвое меньше холста, поэтому края в нём
/// мягкие.
fn small_film() -> PathBuf {
    tiles("detail-tiles.nut", "scale=160:90:flags=area")
}

/// То же в полном размере, но мыльное: точек много, а деталей вдвое меньше.
fn soft_film() -> PathBuf {
    tiles(
        "detail-soft.nut",
        "scale=160:90:flags=area,scale=320:180:flags=bilinear",
    )
}

fn tiles(name: &str, spoil: &str) -> PathBuf {
    let light = "60+120*mod(floor((X+4*N)/40)+floor(Y/36)\\,2)";
    media(
        name,
        &format!(
            "-f lavfi -i color=black:s=320x180:r=30:d=2,format=yuv420p,geq=lum='{light}':cb=108:cr=150,\
{spoil} -c:v ffv1 -g 30 -color_range tv -colorspace bt709"
        ),
    )
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("fasticreator-detail-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn shelf(&self, look: DetailLook) -> DetailShelf {
        DetailShelf::open(self.0.join("detail"), look)
    }

    fn clean(&self) -> CleanShelf {
        CleanShelf::open(self.0.join("clean"), NoiseLook::default())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn detailed(file: PathBuf, percent: u8, shelf: &DetailShelf) -> MediaSegment {
    let mut source = segment(file, 0.0);
    source.retouch.detail = Some(Detailing {
        shelf: shelf.clone(),
        percent,
    });
    source
}

fn shown_by(source: MediaSegment) -> Timeline {
    let mut clip = clip(1, VisualContent::Media(source), VisualStyle::default());
    clip.range = range(0.0, 2.0);
    let mut timeline = timeline(vec![vec![clip]]);
    timeline.canvas = SIZE;
    timeline.material_frame = timeline.canvas;
    timeline
}

/// Улучшает всё, чего не хватает монтажу, и говорит, сколько кусков понадобилось.
fn make_all(folder: &Folder, shelf: &DetailShelf, timeline: &Timeline) -> usize {
    let gpu = gpu();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let needs = timeline.footage_to_detail(range(0.0, 2.0));
    let mut count = 0;
    while let Some(part) = shelf.lacking(&needs, MediaTime::ZERO, |_| true) {
        let cancel = AtomicBool::new(false);
        let shelves = (shelf, &folder.clean());
        detail_part(
            &gpu,
            &neural,
            shelves,
            &part,
            &plain_film,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        count += 1;
        assert!(count < 5, "кусок записан, а его всё не хватает");
    }
    count
}

fn picture(timeline: &Timeline, index: i64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = timeline.frame_rate.frame_start(index);
    let frame = renderer.render(timeline, at, SIZE).unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Самый крутой перепад яркости между соседними точками одной строки: у острого края он больше.
fn steepest(pixels: &Pixels) -> i32 {
    let row = SIZE.width as usize * 4;
    let bytes = pixels.tight();
    let line = &bytes[row * 90..row * 91];
    let greens: Vec<i32> = line.chunks(4).map(|point| i32::from(point[1])).collect();
    let steps = greens.windows(2).map(|pair| (pair[0] - pair[1]).abs());
    steps.max().unwrap()
}

#[test]
fn an_enlarged_clip_becomes_sharper_and_keeps_its_place_and_color() {
    let folder = Folder::new("shown");
    let shelf = folder.shelf(DetailLook::default());
    let file = small_film();
    let whole = shown_by(detailed(file.clone(), 100, &shelf));
    let before = picture(&shown_by(segment(file.clone(), 0.0)), 20);
    // Пока готового нет, виден оригинал.
    assert_eq!(picture(&whole, 20).tight(), before.tight());
    assert_eq!(
        make_all(&folder, &shelf, &whole),
        2,
        "две секунды — два куска"
    );
    for index in [0, 20, 29, 30, 59] {
        let before = picture(&shown_by(segment(file.clone(), 0.0)), index);
        let after = picture(&whole, index);
        let alike = likeness(&before, &after);
        println!(
            "кадр {index}: сходство {alike:.1} дБ, перепад {} → {}",
            steepest(&before),
            steepest(&after)
        );
        // Места и цвета прежние, а края круче.
        assert!(alike > 22.0, "кадр {index}: {alike:.1}");
        assert!(
            steepest(&after) * 10 > steepest(&before) * 13,
            "кадр {index}"
        );
    }
    // Половина силы стоит посередине.
    let half = steepest(&picture(&shown_by(detailed(file.clone(), 50, &shelf)), 20));
    let whole = steepest(&picture(&whole, 20));
    assert!(
        (steepest(&before)..=whole).contains(&half) && half < whole,
        "{half} из {whole}"
    );
    // Ноль — выключено.
    let none = shown_by(detailed(file, 0, &shelf));
    assert!(none.footage_to_detail(range(0.0, 2.0)).is_empty());
}

#[test]
fn a_soft_clip_becomes_sharper_at_the_same_size() {
    let folder = Folder::new("same");
    let shelf = folder.shelf(DetailLook {
        size: DetailSize::Same,
        ..DetailLook::default()
    });
    let file = soft_film();
    let clear = shown_by(detailed(file.clone(), 100, &shelf));
    let before = picture(&shown_by(segment(file, 0.0)), 20);
    make_all(&folder, &shelf, &clear);
    let after = picture(&clear, 20);
    let alike = likeness(&before, &after);
    let steps = [steepest(&before), steepest(&after)];
    println!("тот же размер: сходство {alike:.1} дБ, перепад {steps:?}");
    assert!(alike > 22.0, "{alike:.1}");
    assert!(steps[1] * 10 > steps[0] * 13, "{steps:?}");
}

/// Плавные кадры рисуют по улучшенному, а улучшают по чистому: каждому сочетанию нужны свои копии.
#[test]
fn every_step_knows_what_it_was_made_from() {
    let folder = Folder::new("marks");
    let clean = NoiseCleaning {
        shelf: folder.clean(),
        percent: 60,
    };
    let look = DetailLook {
        clean: Some(clean.mark()),
        ..DetailLook::default()
    };
    let mut source = detailed(small_film(), 80, &folder.shelf(look));
    source.retouch.noise = Some(clean);
    source.pace = crate::timeline::PlaybackSpeed {
        numerator: 1,
        denominator: 2,
    }
    .into();
    let smooth = SmoothShelf::open(folder.0.join("smooth"), SmoothLook::default(), 0.5);
    source.frames = FrameFill::Smooth(smooth);
    let retouch = source.retouch.mark();
    let timeline = shown_by(source);
    let need = &timeline.frames_to_smooth(range(0.0, 2.0))[0];
    assert_eq!(need.retouch, retouch);
    assert_ne!(need.retouch, RetouchMark::default());
    let detail = &timeline.footage_to_detail(range(0.0, 2.0))[0];
    assert_eq!(detail.parts[0].look.clean.unwrap().percent, 60);
}

/// Отменённая работа не оставляет ни куска, ни мусора.
#[test]
fn a_cancelled_part_leaves_nothing_behind() {
    let folder = Folder::new("cancel");
    let shelf = folder.shelf(DetailLook::default());
    let part = DetailPart {
        source: small_film(),
        look: DetailLook::default(),
        number: 0,
    };
    let gpu = gpu();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let cancel = AtomicBool::new(true);
    let shelves = (&shelf, &folder.clean());
    let outcome = detail_part(
        &gpu,
        &neural,
        shelves,
        &part,
        &plain_film,
        &cancel,
        &mut |_| {},
    );
    assert_eq!(outcome, Err(crate::error::EngineError::Cancelled));
    assert!(!shelf.has(&part));
    let left = std::fs::read_dir(folder.0.join("detail"));
    assert_eq!(left.map_or(0, Iterator::count), 0);
}
