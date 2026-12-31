//! Чистый материал доходит до экрана: вместо шумного файла в кадре видно почти то же, что было до шума.
#![allow(clippy::unwrap_used)]
use super::{make::clean_part, *};
use crate::{
    films::tests::plain_film,
    render::{FrameRenderer, RenderPace},
    smooth::{SmoothLook, SmoothShelf},
    stacks::FramePrint,
    test_support::*,
    time::MediaTime,
    timeline::{
        FrameFill, MediaSegment, PixelSize, PlaybackSpeed, Timeline, VisualContent, VisualStyle,
    },
};
use std::{path::PathBuf, sync::atomic::AtomicBool};

const SIZE: PixelSize = PixelSize {
    width: 320,
    height: 180,
};

/// Узорная картинка едет по четыре точки за кадр. `noise` — фильтр, который её портит.
fn filmed(name: &str, noise: &str) -> PathBuf {
    let light = "110+50*sin((X-4*N)/6)*cos(Y/9)+20*sin((X-4*N+Y)/21)";
    media(
        name,
        &format!(
            "-f lavfi -i color=black:s=320x180:r=30:d=5,format=yuv420p,geq=lum='{light}':cb=118:cr=140{noise} \
-c:v ffv1 -g 30 -color_range tv -colorspace bt709"
        ),
    )
}

/// Один и тот же ролик без шума и с ним.
fn pair() -> [PathBuf; 2] {
    [
        filmed("noise-truth.nut", ""),
        filmed("noise-noisy.nut", ",noise=alls=28:allf=t+u:all_seed=5"),
    ]
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("fasticreator-denoise-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn shelf(&self) -> CleanShelf {
        CleanShelf::open(self.0.join("clean"), NoiseLook::default())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn shown_by(source: MediaSegment, length: f64) -> Timeline {
    let mut clip = clip(1, VisualContent::Media(source), VisualStyle::default());
    clip.range = range(0.0, length);
    let mut timeline = timeline(vec![vec![clip]]);
    timeline.canvas = SIZE;
    timeline.material_frame = timeline.canvas;
    timeline
}

fn cleaned(file: PathBuf, start: f64, percent: u8, shelf: &CleanShelf) -> MediaSegment {
    let mut source = segment(file, start);
    source.retouch.noise = Some(NoiseCleaning {
        shelf: shelf.clone(),
        percent,
    });
    source
}

/// Чистит всё, чего не хватает монтажу, и говорит, сколько кусков понадобилось.
fn make_all(shelf: &CleanShelf, timeline: &Timeline) -> usize {
    let needs = timeline.footage_to_clean(range(0.0, 10.0));
    let mut count = 0;
    while let Some(part) = shelf.lacking(&needs, MediaTime::ZERO, |_| true) {
        let cancel = AtomicBool::new(false);
        let mut shares = Vec::new();
        clean_part(&gpu(), shelf, &part, &plain_film, &cancel, &mut |share| {
            shares.push(share);
        })
        .unwrap();
        assert!(shares.is_sorted() && shares.len() > 20, "{shares:?}");
        count += 1;
        assert!(count < 9, "кусок записан, а его всё не хватает");
    }
    count
}

fn picture(timeline: &Timeline, index: i64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let at = timeline.frame_rate.frame_start(index);
    let frame = renderer.render(timeline, at, SIZE).unwrap();
    assert_eq!(frame.issues, vec![]);
    assert_eq!(frame.lacking, FramePrint::of(timeline, at).lacking);
    read_pixels(&frame)
}

#[test]
fn a_noisy_file_is_shown_clean_and_the_knob_returns_the_grain() {
    let [truth, noisy] = pair();
    let folder = Folder::new("shown");
    let shelf = folder.shelf();
    let whole = shown_by(cleaned(noisy.clone(), 0.0, 100, &shelf), 5.0);
    let truth = shown_by(segment(truth, 0.0), 5.0);
    let as_filmed = shown_by(segment(noisy.clone(), 0.0), 5.0);
    let before = likeness(&picture(&truth, 40), &picture(&as_filmed, 40));
    // Пока чистого нет, виден оригинал.
    assert_eq!(picture(&whole, 40).tight(), picture(&as_filmed, 40).tight());
    assert_eq!(
        make_all(&shelf, &whole),
        2,
        "пять секунд — два куска по четыре"
    );
    // Первый кадр, середина, стык кусков и последний кадр файла.
    for index in [0, 40, 119, 120, 149] {
        let after = likeness(&picture(&truth, index), &picture(&whole, index));
        println!("кадр {index}: было {before:.1} дБ, стало {after:.1} дБ");
        assert!(
            after > before + 6.0,
            "кадр {index}: {before:.1} → {after:.1}"
        );
    }
    // Половина силы: зерна вдвое меньше, а не нет совсем.
    let half = shown_by(cleaned(noisy.clone(), 0.0, 50, &shelf), 5.0);
    let after = likeness(&picture(&truth, 40), &picture(&half, 40));
    println!("наполовину: {after:.1} дБ");
    assert!((before + 4.0..before + 8.0).contains(&after), "{after:.1}");
    // Ноль — выключено: чистить нечего.
    let none = shown_by(cleaned(noisy, 0.0, 0, &shelf), 5.0);
    assert!(none.footage_to_clean(range(0.0, 5.0)).is_empty());
}

/// Готовое ищут по файлу: другой клип и другая скорость берут то же самое.
#[test]
fn a_trimmed_or_slowed_clip_reuses_what_is_clean() {
    let [_, noisy] = pair();
    let folder = Folder::new("reuse");
    let shelf = folder.shelf();
    assert_eq!(
        make_all(
            &shelf,
            &shown_by(cleaned(noisy.clone(), 0.0, 100, &shelf), 3.0)
        ),
        1
    );
    let mut slow = cleaned(noisy, 1.0, 80, &shelf);
    slow.pace = PlaybackSpeed {
        numerator: 1,
        denominator: 2,
    }
    .into();
    let slow = shown_by(slow, 5.0);
    let needs = slow.footage_to_clean(range(0.0, 5.0));
    assert_eq!(shelf.share(&needs[0]), 1.0);
    // Плавному ходу нужен свой набор кадров на каждую чистку.
    let smooth = SmoothShelf::open(folder.0.join("smooth"), SmoothLook::default(), 0.5);
    let mut both = slow.clone();
    let VisualContent::Media(source) = &mut both.visual_tracks[0].clips[0].content else {
        panic!("клип с файлом");
    };
    source.frames = FrameFill::Smooth(smooth.clone());
    let need = &both.frames_to_smooth(range(0.0, 5.0))[0];
    assert_eq!(need.retouch.clean.unwrap().percent, 80);
    let part = smooth.lacking(std::slice::from_ref(need), MediaTime::ZERO, |_| true);
    assert_eq!(part.unwrap().retouch, need.retouch);
}

/// Отменённая работа не оставляет ни куска, ни мусора.
#[test]
fn a_cancelled_part_leaves_nothing_behind() {
    let [_, noisy] = pair();
    let folder = Folder::new("cancel");
    let shelf = folder.shelf();
    let part = CleanPart {
        source: noisy,
        look: NoiseLook::default(),
        number: 0,
    };
    let cancel = AtomicBool::new(false);
    let outcome = clean_part(&gpu(), &shelf, &part, &plain_film, &cancel, &mut |_| {
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    assert_eq!(outcome, Err(crate::error::EngineError::Cancelled));
    assert!(!shelf.has(&part));
    assert_eq!(
        std::fs::read_dir(folder.0.join("clean")).unwrap().count(),
        0
    );
}
