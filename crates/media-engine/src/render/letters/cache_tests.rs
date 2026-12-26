//! Что титры держат в видеопамяти и когда отпускают.
use super::*;
use crate::{render::FrameRenderer, render::RenderPace, test_support::*, timeline::*};

fn content(size: f64) -> TextContent {
    let white = Rgba {
        red: 255,
        green: 255,
        blue: 255,
        alpha: 255,
    };
    TextContent {
        text: "Титр".into(),
        font: TextFont::default(),
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        motion: None,
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(TextLook::plain(size, white)),
    }
}

fn key(size: f64) -> PictureKey {
    let content = content(size);
    let look = *content.look.at(MediaTime::ZERO);
    PictureKey {
        block: text_block(&content, &look, CANVAS),
        colors: Vec::new(),
        placement: content.placement,
        look,
        spoken: None,
        bends: None,
        poses: Vec::new(),
        frame: CANVAS,
        room: Canvas {
            extent: geometry::Extent::drawn([f64::from(CANVAS.width), f64::from(CANVAS.height)]),
            size: CANVAS,
            pixels_per_unit: 1.0,
        },
    }
}

#[test]
fn an_unfinished_frame_leaves_nothing_behind() {
    let mut cache = TextCache::default();
    cache.begin_frame();
    cache.picture_index(&key(50.0));
    cache.finish_frame();
    assert_eq!(cache.pictures.len(), 1);

    // Этот кадр до видеокарты не дошёл: нарисованному в нём верить нельзя.
    cache.begin_frame();
    cache.picture_index(&key(50.0));
    cache.begin_frame();
    assert!(cache.pictures.is_empty());
}

#[test]
fn a_title_that_left_the_frame_leaves_the_memory_too() {
    let mut cache = TextCache::default();
    cache.begin_frame();
    cache.picture_index(&key(50.0));
    cache.picture_index(&key(60.0));
    cache.finish_frame();
    cache.begin_frame();
    let index = cache.picture_index(&key(60.0));
    assert_eq!(cache.pictures[index].value.seen, 2);
    cache.finish_frame();
    let left: Vec<_> = cache.pictures.iter().map(|kept| &kept.value.key).collect();
    assert_eq!(left, [&key(60.0)]);
}

/// Размер растёт каждый кадр, а буквы на листе те же: рисовать лист заново незачем.
#[test]
fn a_growing_title_draws_with_the_same_sheet() {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut sheets: Vec<Rc<Sheet>> = Vec::new();
    for step in 0..10 {
        // Не через границу ступени: она лежит на 64 пикселях.
        let text = VisualContent::Text(Box::new(content(55.0 + f64::from(step) * 0.5)));
        let timeline = timeline(vec![vec![clip(1, text, VisualStyle::default())]]);
        let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        let kept = &renderer.texts.sheets;
        assert_eq!(kept.len(), 1, "лишние листы не копятся");
        assert!(renderer.texts.pictures.len() == 1, "как и картинки");
        if !sheets.iter().any(|sheet| Rc::ptr_eq(sheet, &kept[0].value)) {
            sheets.push(kept[0].value.clone());
        }
    }
    assert_eq!(sheets.len(), 1);
}
