//! Длинная цепочка ([`chains`](crate::test_support::chains)) на пути к экрану: план монтажа, его отпечаток и готовый кадр.
use super::*;
use crate::{
    automation::SoundAutomation,
    effect_permits::EffectPermits,
    shelves::Shelves,
    test_support::{
        DirectEdits, TempDir,
        chains::{chain_file, clip_id, middles},
    },
    timeline::build_timeline,
};
use document::project_file::load_document;
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, read_pixels},
    time::MediaTime,
    timeline::PixelSize,
};

fn opened(length: usize) -> Project {
    let folder = TempDir::new("chain-plan");
    let path = folder.path().join("chain.fcreator");
    std::fs::write(&path, chain_file(length)).unwrap();
    load_document(&path).unwrap().document
}

/// Тысяча плашек открывается и доходит до кадра: ближние видно там, где их посчитал документ, с просветами между ними.
#[test]
fn a_thousand_plates_reach_the_frame() {
    const LENGTH: usize = 1_000;
    const CANVAS: PixelSize = PixelSize {
        width: 320,
        height: 180,
    };
    let project = opened(LENGTH);
    let second = Time::from_ticks(crate::model::time::TICKS_PER_SECOND);
    let places = middles(&project, LENGTH, second);
    let timeline = build_timeline(
        &PlaybackPlan::snapshot(&project).unwrap(),
        &HashSet::new(),
        &SoundAutomation::default(),
        &Shelves::within("/nonexistent"),
        &EffectPermits::default(),
    );
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer
        .render(&timeline, MediaTime::from_secs_f64(1.0), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    let pixels = read_pixels(&frame);
    let width = project.settings().frame_size().width() as f32;
    let is_lit = |x: f32| pixels.at(f64::from(x / width + 0.5), 0.5)[0] > 128;
    let in_frame = |x: f32| x.abs() < width * 0.45;
    let seen: Vec<f32> = places.iter().copied().filter(|x| in_frame(*x)).collect();
    assert!(seen.len() >= 2, "{seen:?}");
    for place in &seen {
        assert!(is_lit(*place), "плашки в {place} не видно");
    }
    for pair in seen.windows(2) {
        let gap = f32::midpoint(pair[0], pair[1]);
        assert!(!is_lit(gap), "просвета в {gap} нет");
    }
}

/// План вдвое более длинной цепочки описан вдвое большим числом слов, а не вчетверо большим: цепочка у всех одна. И отпечаток замечает, что уехала первая плашка.
#[test]
fn the_print_of_a_chain_grows_evenly_and_notices_an_edit() {
    let words = |length| {
        let plan = PlaybackPlan::snapshot(&opened(length)).unwrap();
        describe_together(Repeats::Numbered, || format!("{plan:?}").len())
    };
    let (hundred, two_hundred) = (words(100), words(200));
    assert!(two_hundred < hundred * 5 / 2, "{hundred} и {two_hundred}");
    let mut project = opened(100);
    let plan = PlaybackPlan::snapshot(&project).unwrap();
    let again = PlaybackPlan::snapshot(&project).unwrap();
    assert!(plan == again && plan.picture_print() == again.picture_print());
    let mut style = project.clip(clip_id(0)).unwrap().style().clone();
    style.pos_x += 10.0;
    project
        .set_clip_style(clip_id(0), style, &Knowledge::default())
        .unwrap();
    let moved = PlaybackPlan::snapshot(&project).unwrap();
    assert!(plan != moved && plan.picture_print() != moved.picture_print());
}
