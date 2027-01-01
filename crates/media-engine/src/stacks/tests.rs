//! Склейка: отпечаток замечает всё, что меняет картинку, и только это; готовое показывается вместо
//! нижних дорожек и не показывается, когда устарело.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{
    decode::stream::DecodePath,
    films::{FilmFormat, FilmQuality, FilmStyle, film_moment},
    render::{Detail, FrameRenderer, RenderPace},
    test_support::*,
    timeline::*,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("fasticreator-stacks-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn shelf(&self) -> StackShelf {
        StackShelf::open(self.0.join("frames"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn picture(id: u64, color: &str, share: f64) -> VisualClip {
    let content = VisualContent::Media(segment(solid(color), 0.0));
    let style = VisualStyle {
        scale_x: share,
        scale_y: share,
        ..VisualStyle::default()
    };
    clip(id, content, style)
}

/// Монтаж из дорожек, по клипу на каждой; длина — `length` секунд.
fn montage(clips: Vec<VisualClip>, length: f64) -> Timeline {
    let tracks = clips.into_iter().map(|mut clip| {
        clip.range = range(0.0, length);
        vec![clip]
    });
    let mut timeline = timeline(tracks.collect());
    timeline.duration = seconds(length);
    timeline
}

/// Красный во весь кадр, на нём зелёный и синий прямоугольники поменьше.
fn three_layers() -> Timeline {
    let layers = [("FF0000", 1.0), ("00FF00", 0.6), ("0000FF", 0.3)];
    let clips = (1..).zip(layers);
    montage(
        clips
            .map(|(id, (color, share))| picture(id, color, share))
            .collect(),
        4.0,
    )
}

fn prints(timeline: &Timeline, part: i64) -> Vec<StackPrint> {
    Printer::default().part(timeline, part)
}

fn restyle(timeline: &mut Timeline, track: usize, opacity: f64) {
    let style = VisualStyle {
        opacity,
        ..VisualStyle::default()
    };
    timeline.visual_tracks[track].clips[0].style = clip(0, VisualContent::Missing, style).style;
}

/// Рисует, как проигрыватель: ролик мельче экрана ему годится.
fn quick_renderer() -> FrameRenderer {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    renderer.set_detail(Detail::Fast(None));
    renderer
}

#[test]
fn a_change_spoils_only_what_lies_at_its_height_and_above() {
    let before = three_layers();
    let known = prints(&before, 0);
    assert_eq!(known.len(), 4);
    // Тот же монтаж, собранный заново, — тот же отпечаток, а номер клипа ничего не рисует.
    let mut same = three_layers();
    same.visual_tracks[1].clips[0].id = 77;
    assert_eq!(prints(&same, 0), known);

    let mut after = three_layers();
    restyle(&mut after, 1, 0.5);
    let now = prints(&after, 0);
    assert_eq!(now[..2], known[..2]);
    assert_ne!(now[2], known[2]);
    assert_ne!(now[3], known[3]);

    let part = |timeline: &Timeline| Survey::of(timeline).parts[0].clone();
    let (before, after) = (part(&before), part(&after));
    assert_eq!(after.layers(), 3);
    assert_eq!(after.below_change(&before), Some(known[1]));
    assert_eq!(before.below_change(&before), None);
    // Новый слой сверху ничего под собой не портит.
    let mut higher = three_layers();
    higher.visual_tracks.push(VisualTrack {
        clips: vec![picture(9, "FFFF00", 0.1)],
        ..VisualTrack::default()
    });
    assert_eq!(part(&higher).below_change(&before), Some(known[3]));
    // Правят самый низ: ниже ничего нет.
    let mut lowest = three_layers();
    restyle(&mut lowest, 0, 0.5);
    assert_eq!(part(&lowest).below_change(&before), None);
}

#[test]
fn a_change_spoils_only_the_parts_it_touches() {
    let mut long = montage(vec![picture(1, "FF0000", 1.0)], 10.0);
    let survey = Survey::of(&long);
    assert_eq!(survey.parts.len(), 4, "три целых куска и секунда");
    assert_eq!(survey.parts[3].range, range(9.0, 10.0));
    let mut title = picture(2, "00FF00", 0.5);
    title.range = range(4.0, 5.0);
    long.visual_tracks.push(VisualTrack {
        clips: vec![title],
        ..VisualTrack::default()
    });
    let after = Survey::of(&long);
    let changed = survey.parts.iter().zip(&after.parts);
    let changed = changed.map(|(before, after)| before.whole() != after.whole());
    assert_eq!(changed.collect::<Vec<_>>(), [false, true, false, false]);
    // В куске, где пусто, готовить нечего.
    let mut empty = montage(vec![picture(1, "FF0000", 1.0)], 1.0);
    empty.duration = seconds(5.0);
    assert_eq!(Survey::of(&empty).parts[1].whole(), None);
}

#[test]
fn everything_that_changes_the_picture_changes_the_print() {
    let whole = |change: &dyn Fn(&mut VisualClip)| {
        let mut timeline = three_layers();
        change(&mut timeline.visual_tracks[1].clips[0]);
        *prints(&timeline, 0).last().unwrap()
    };
    let plain = whole(&|_| {});
    let masked = |clip: &mut VisualClip| {
        clip.masks = Effects::Constant(vec![Mask {
            shape: MaskShape::Line,
            operation: MaskOperation::Add,
            anchor: MaskAnchor::Clip,
            center: [0.0; 2],
            rotation_degrees: 0.0,
            feather: 0.0,
            expansion: 0.0,
            opacity: 1.0,
            presence: 1.0,
            inverted: false,
        }]);
    };
    let vignette = |amount| {
        move |clip: &mut VisualClip| {
            clip.effects = vec![effect("vignette", &[("strength", amount)])].into();
        }
    };
    let segment_of = |clip: &mut VisualClip, change: &dyn Fn(&mut MediaSegment)| {
        let VisualContent::Media(segment) = &mut clip.content else {
            panic!("у клипа нет материала")
        };
        change(segment);
    };
    let filmed = |share, most_samples| {
        move |clip: &mut VisualClip| {
            clip.shutter = Some(LayerShutter {
                share,
                most_samples,
            });
        }
    };
    let changes: [&dyn Fn(&mut VisualClip); 12] = [
        &filmed(0.5, 64),
        &filmed(1.0, 64),
        &filmed(0.5, 32),
        &|clip| clip.blend = BlendMode::Multiply,
        &|clip| clip.content = VisualContent::Missing,
        &|clip| clip.content = VisualContent::Adjustment,
        &masked,
        &vignette(20.0),
        &vignette(30.0),
        &|clip| clip.range = range(0.5, 4.0),
        &|clip| segment_of(clip, &|segment| segment.source_start = seconds(0.5)),
        &|clip| {
            segment_of(clip, &|segment| {
                segment.profile = Some(color::Profile::SLog3)
            })
        },
    ];
    let mut seen = vec![plain];
    for (number, change) in changes.into_iter().enumerate() {
        let print = whole(change);
        assert!(!seen.contains(&print), "перемена {number} не замечена");
        seen.push(print);
    }
    // Высота голоса и цена эффекта на картинку не влияют.
    let voice = |clip: &mut VisualClip| {
        segment_of(clip, &|segment| segment.pitch = Pitch::FollowSpeed);
    };
    assert_eq!(whole(&voice), plain);
}

/// Клип дрожит, но на самих кадрах стоит на месте: движение видно только в смазе.
#[derive(Debug)]
struct Trembling(f64);

impl StyleSource for Trembling {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
        VisualStyle {
            offset_x: (at.at.as_secs_f64() * 30.0 * std::f64::consts::PI).sin() * self.0,
            ..VisualStyle::default()
        }
    }
    fn gain_at(&self, _at: MediaTime) -> f32 {
        1.0
    }
}

#[test]
fn motion_between_frames_is_part_of_a_blurred_picture() {
    let print = |way: f64, shutter| {
        let mut clip = picture(1, "FF0000", 1.0);
        clip.style = Arc::new(Trembling(way));
        clip.shutter = shutter;
        prints(&montage(vec![clip], 1.0), 0)
    };
    let film = Some(LayerShutter {
        share: 0.5,
        most_samples: 64,
    });
    assert_ne!(print(40.0, film), print(80.0, film));
    assert_eq!(print(40.0, film), print(40.0, film));
}

#[test]
fn a_replaced_file_is_another_picture() {
    let folder = Folder::new("file");
    let file = folder.0.join("clip.mp4");
    std::fs::copy(solid("FF0000"), &file).unwrap();
    let content = VisualContent::Media(segment(file.clone(), 0.0));
    let timeline = montage(vec![clip(1, content, VisualStyle::default())], 1.0);
    let before = prints(&timeline, 0);
    std::fs::copy(solid("00FF00"), &file).unwrap();
    assert_ne!(prints(&timeline, 0), before);
}

/// Ролик одного цвета, где каждый кадр опорный: так выглядит готовая склейка.
fn film(color: &str) -> PathBuf {
    media(
        &format!("stack-{color}.mov"),
        &format!(
            "-f lavfi -i color=0x{color}:s=320x180:r=30:d=3 -c:v libx264 -g 1 -pix_fmt yuv420p \
             -colorspace bt709 -color_primaries bt709 -color_trc bt709"
        ),
    )
}

fn put(shelf: &StackShelf, print: StackPrint, film: &Path, is_solid: bool) {
    let folder = shelf.folder_of(print).with_extension("part");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(film, folder.join(shelf::FILM)).unwrap();
    let about = shelf::About {
        width: 320,
        height: 180,
        frames: 90,
        is_solid,
    };
    shelf.put(print, about, &folder).unwrap();
}

/// Расчёт дошёл до секунды, записанной здесь.
#[derive(Debug)]
struct Reckoned(AtomicU64);

impl Reckoning for Reckoned {
    fn is_done_until(&self, at: MediaTime) -> bool {
        at.as_secs_f64() <= self.0.load(Ordering::Relaxed) as f64
    }
}

/// Вид, который за непосчитанной первой секундой пришлось бы ждать.
#[derive(Debug)]
struct Awaited(Arc<Reckoned>);

impl StyleSource for Awaited {
    fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
        let known = self.0.is_done_until(at.at) || at.at < seconds(1.0);
        assert!(known, "кадр спросил о непосчитанном: {:?}", at.at);
        VisualStyle::default()
    }
    fn gain_at(&self, _at: MediaTime) -> f32 {
        1.0
    }
}

/// Пока расчёт не дошёл до конца куска, кадр не ждёт его ради готовой склейки, а рисуется сам, даже из вложенного
/// монтажа. Дошёл — склейка на месте.
#[test]
fn a_frame_does_not_wait_for_the_whole_reckoning() {
    let folder = Folder::new("reckoning");
    let shelf = folder.shelf();
    let reckoned = Arc::new(Reckoned(AtomicU64::new(1)));
    let mut inner = montage(vec![picture(1, "FF0000", 1.0)], 3.0);
    inner.visual_tracks[0].clips[0].style = Arc::new(Awaited(reckoned.clone()));
    inner.visual_tracks[0].clips[0].reckoning = Some(reckoned.clone());
    let segment = MediaSegment {
        material: Material::Montage(Arc::new(inner)),
        ..segment(counter(), 0.0)
    };
    let content = VisualContent::Media(segment);
    let outer = montage(vec![clip(2, content, VisualStyle::default())], 3.0);
    let outer = Arc::new(outer);
    let mut renderer = quick_renderer();
    let mut look = || corner_and_middle(&mut renderer, &outer, 0.5, &shelf);
    let (stacked, _, middle) = look();
    assert_eq!(stacked, 0);
    assert_color(middle, RED);
    reckoned.0.store(3, Ordering::Relaxed);
    put(&shelf, prints(&outer, 0)[1], &film("FFFF00"), true);
    let (stacked, _, middle) = look();
    assert_eq!(stacked, 1, "расчёт дошёл, и о куске спросили снова");
    assert_color(middle, [255, 255, 0]);
}

/// Цвет в углу, где виден только нижний слой, и в середине, где лежит самый верхний.
fn corner_and_middle(
    renderer: &mut FrameRenderer,
    timeline: &Arc<Timeline>,
    at: f64,
    shelf: &StackShelf,
) -> (usize, [u8; 3], [u8; 3]) {
    let size = timeline.canvas;
    let frame = renderer
        .render_with_stacks(timeline, seconds(at), size, shelf)
        .unwrap();
    assert!(frame.issues.is_empty(), "{:?}", frame.issues);
    let pixels = read_pixels(&frame);
    (frame.stacked, pixels.at(0.03, 0.05), pixels.at(0.5, 0.5))
}

#[test]
fn ready_layers_are_shown_and_the_rest_is_drawn_over_them() {
    let folder = Folder::new("show");
    let shelf = folder.shelf();
    let timeline = Arc::new(three_layers());
    let known = prints(&timeline, 0);
    let mut renderer = quick_renderer();
    let mut look = |timeline, at| corner_and_middle(&mut renderer, timeline, at, &shelf);
    let (stacked, corner, middle) = look(&timeline, 1.0);
    assert_eq!(stacked, 0);
    assert_color(corner, RED);
    assert_color(middle, [0, 0, 255]);
    // Подложный ролик выдаёт, что нижние слои взяты с диска, а верхний нарисован поверх.
    put(&shelf, known[2], &film("FFFF00"), true);
    let (stacked, corner, middle) = look(&timeline, 1.0);
    assert_eq!(stacked, 2);
    assert_color(corner, [255, 255, 0]);
    assert_color(middle, [0, 0, 255]);
    // В соседнем куске ничего не готово.
    assert_eq!(look(&timeline, 3.5).0, 0);
    // Самая высокая склейка выгоднее всех.
    put(&shelf, known[3], &film("00FF00"), true);
    let (stacked, _, middle) = look(&timeline, 1.0);
    assert_eq!(stacked, 3);
    assert_color(middle, GREEN);
    // Поправили верхний слой: готовым остаётся то, что под ним.
    let mut changed = three_layers();
    restyle(&mut changed, 2, 0.0);
    let (stacked, _, middle) = look(&Arc::new(changed), 1.0);
    assert_eq!(stacked, 2);
    assert_color(middle, [255, 255, 0]);
}

#[test]
fn a_clip_under_ready_frames_is_opened_where_they_end() {
    let folder = Folder::new("joint");
    let shelf = folder.shelf();
    let content = VisualContent::Media(segment(counter(), 0.0));
    let timeline = montage(vec![clip(1, content, VisualStyle::default())], 6.0);
    let print = prints(&timeline, 0)[1];
    put(&shelf, print, &film("FFFF00"), true);
    let timeline = Arc::new(timeline);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Live);
    renderer.set_detail(Detail::Fast(None));
    let look = |at: f64, renderer: &mut FrameRenderer| {
        let size = timeline.canvas;
        let frame = renderer
            .render_with_stacks(&timeline, seconds(at), size, &shelf)
            .unwrap();
        assert_eq!(frame.issues, vec![]);
        (frame.stacked, read_pixels(&frame).at(0.5, 0.5))
    };
    // Клип под готовыми кадрами читать незачем.
    assert_eq!(look(1.01, &mut renderer).0, 1);
    assert_eq!(renderer.open_files(), 1);
    renderer.prepare_with_stacks(&timeline, seconds(3.4), &shelf);
    assert_eq!(renderer.open_files(), 1, "рисующий поток не ждёт");
    renderer.wait_for_openings();
    assert_eq!(renderer.open_files(), 2);
    // Готовое кончилось, и первый живой кадр — тот самый, девяностый.
    for index in 90..94 {
        let (stacked, color) = look((f64::from(index) + 0.5) / 30.0, &mut renderer);
        assert_eq!(stacked, 0);
        let gray = counter_gray(index).round() as u8;
        assert_color(color, [gray; 3]);
    }
}

#[test]
fn a_spoiled_film_is_replaced_by_live_drawing_and_forgotten() {
    let folder = Folder::new("spoiled");
    let shelf = folder.shelf();
    let timeline = Arc::new(three_layers());
    let print = prints(&timeline, 0)[3];
    let broken = folder.0.join("broken");
    std::fs::write(&broken, "не видео").unwrap();
    put(&shelf, print, &broken, true);
    let edition = shelf.edition();
    let mut renderer = quick_renderer();
    let (stacked, corner, _) = corner_and_middle(&mut renderer, &timeline, 1.0, &shelf);
    assert_eq!(stacked, 0);
    assert_color(corner, RED);
    assert!(!shelf.has(print));
    assert_ne!(shelf.edition(), edition, "место снова свободно");
    // Кеш почистили из-под ног: полка узнаёт об этом, когда посмотрит снова.
    put(&shelf, print, &film("FFFF00"), true);
    std::fs::remove_dir_all(shelf.folder_of(print)).unwrap();
    shelf.look_again();
    assert!(!shelf.has(print));
}

#[test]
fn what_an_edit_made_useless_is_marked_and_undo_takes_the_mark_back() {
    let folder = Folder::new("outdated-mark");
    let shelf = folder.shelf();
    let before = three_layers();
    let print = *prints(&before, 0).last().unwrap();
    put(&shelf, print, &film("FFFF00"), true);
    let mark = shelf.folder_of(print).join(OUTDATED_MARK);
    let mut after = three_layers();
    restyle(&mut after, 1, 0.5);
    // Монтаж открыли уже таким: ролик чужой, а не устаревший.
    shelf.keep_needed(&Survey::of(&after));
    assert!(!mark.exists());
    shelf.keep_needed(&Survey::of(&before));
    shelf.keep_needed(&Survey::of(&after));
    assert!(mark.exists() && shelf.has(print));
    shelf.keep_needed(&Survey::of(&before));
    assert!(!mark.exists());
    // Другой проект прежнее не портит.
    shelf.forget_montage();
    shelf.keep_needed(&Survey::of(&after));
    assert!(!mark.exists());
}

#[test]
fn a_smaller_film_gives_way_when_the_full_size_is_wanted() {
    let folder = Folder::new("size");
    let shelf = folder.shelf();
    let print = prints(&three_layers(), 0)[3];
    put(&shelf, print, &film("FFFF00"), true);
    shelf.accept_from_width(320);
    assert!(shelf.has(print));
    shelf.accept_from_width(640);
    assert!(!shelf.has(print) && shelf.take(print).is_none());
    // Новый ложится на то же место.
    put(&shelf, print, &film("FFFF00"), true);
}

#[test]
fn a_blend_mode_refuses_a_stack_with_holes() {
    let folder = Folder::new("holes");
    let shelf = folder.shelf();
    let mut timeline = three_layers();
    timeline.visual_tracks[2].clips[0].blend = BlendMode::Multiply;
    let timeline = Arc::new(timeline);
    let print = prints(&timeline, 0)[2];
    let mut renderer = quick_renderer();
    put(&shelf, print, &film("FFFF00"), false);
    let (stacked, ..) = corner_and_middle(&mut renderer, &timeline, 1.0, &shelf);
    assert_eq!(
        stacked, 0,
        "над дырой режим ведёт себя иначе, чем над чёрным"
    );
    std::fs::remove_dir_all(shelf.folder_of(print)).unwrap();
    put(&shelf, print, &film("FFFF00"), true);
    let (stacked, ..) = corner_and_middle(&mut renderer, &timeline, 1.0, &shelf);
    assert_eq!(stacked, 2);
}

#[test]
fn parts_are_weighed_and_the_work_can_be_stopped() {
    let timeline = three_layers();
    let mut costs = Vec::new();
    let cancel = AtomicBool::new(false);
    let size = timeline.canvas;
    let mut found = |part, cost| costs.push((part, cost));
    let shown = ShownAs {
        size,
        proxies: None,
    };
    weigh_parts(&gpu(), &timeline, &[0, 1], &shown, &cancel, &mut found).unwrap();
    assert_eq!(
        costs.iter().map(|(part, _)| *part).collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(costs.iter().all(|(_, cost)| !cost.is_zero()));
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let stopped = weigh_parts(&gpu(), &timeline, &[0], &shown, &cancel, &mut |_, _| {});
    assert_eq!(stopped, Err(crate::error::EngineError::Cancelled));
}

fn order(timeline: &Timeline, height: usize) -> StackOrder {
    StackOrder {
        part: 0,
        print: prints(timeline, 0)[height],
        size: timeline.canvas,
        style: FilmStyle {
            format: FilmFormat::Hevc,
            quality: FilmQuality::High,
        },
    }
}

/// Пишет процессор: видеоблок проверкам недоступен.
fn plain_maker(order: &StackOrder) -> StackMaker {
    StackMaker::plain(&gpu(), order.size, order.style, "ffv1").unwrap()
}

#[test]
fn a_made_stack_looks_like_the_live_picture() {
    let folder = Folder::new("make");
    let shelf = folder.shelf();
    let timeline = Arc::new(three_layers());
    let order = order(&timeline, 2);
    let cancel = AtomicBool::new(false);
    let mut shares = Vec::new();
    let mut maker = plain_maker(&order);
    let made = maker.make(&shelf, &timeline, &order, &cancel, &mut |share| {
        shares.push(share);
    });
    made.unwrap();
    maker.finish().unwrap();
    assert_eq!(shares.len(), 90);
    let stack = shelf.take(order.print).unwrap();
    assert!(stack.about.is_solid, "красный слой закрывает весь кадр");
    assert_eq!(stack.about.frames, 90);
    let mut renderer = quick_renderer();
    for at in [0.0, 1.3, 2.9] {
        let live = renderer
            .render(&timeline, seconds(at), timeline.canvas)
            .unwrap();
        let live = read_pixels(&live);
        let ready = renderer
            .render_with_stacks(&timeline, seconds(at), timeline.canvas, &shelf)
            .unwrap();
        assert_eq!(ready.stacked, 2);
        let ready = read_pixels(&ready);
        for (x, y) in [(0.03, 0.05), (0.3, 0.5), (0.5, 0.5)] {
            assert_color(ready.at(x, y), live.at(x, y));
        }
    }
    // Последний кадр ролика стоит на своём месте.
    assert!(film_moment(89) > film_moment(88));
}

#[test]
fn a_stack_with_holes_says_so_and_leaves_nothing_when_stopped() {
    let folder = Folder::new("stop");
    let shelf = folder.shelf();
    let small = montage(vec![picture(1, "FF0000", 0.5)], 1.0);
    let cancel = AtomicBool::new(false);
    let whole = order(&small, 1);
    let mut maker = plain_maker(&whole);
    let made = maker.make(&shelf, &small, &whole, &cancel, &mut |_| {});
    made.unwrap();
    assert!(!shelf.take(whole.print).unwrap().about.is_solid);

    // Остановили посреди следующего: от него не осталось ничего.
    let blue = montage(vec![picture(2, "0000FF", 0.5)], 1.0);
    let next = order(&blue, 1);
    let made = maker.make(&shelf, &blue, &next, &cancel, &mut |share| {
        cancel.store(share > 0.3, Ordering::Relaxed);
    });
    assert!(matches!(made, Err(crate::error::EngineError::Cancelled)));
    assert!(!shelf.has(next.print));
    let left = std::fs::read_dir(folder.0.join("frames")).unwrap();
    assert_eq!(left.count(), 1);
}

/// Цвет всего кадра меняется со временем: чужой кадр сразу виден.
fn changing_video(read_by: DecodePath) -> Timeline {
    // Полный цвет видеоблоку не по силам, и такой файл читает процессор.
    let (name, pixels) = match read_by {
        DecodePath::Gpu => ("changing-colour-card.mp4", "yuv420p"),
        DecodePath::Software => ("changing-colour.mp4", "yuv444p"),
    };
    let file = media(
        name,
        &format!(
            "-f lavfi -i color=red:s=640x360:r=30:d=9,hue=h=40*t -c:v libx264 -pix_fmt {pixels} -g 30"
        ),
    );
    let video = VisualContent::Media(segment(file, 0.0));
    let video = clip(1, video, VisualStyle::default());
    montage(vec![video], 9.0)
}

/// Кодер один, файлов под ним три, и под каждым куском читают видео. Каждый кусок показывает то же, что и живой монтаж.
fn parts_over_a_video(timeline: Timeline, style: FilmStyle, mut maker: StackMaker) {
    let folder = Folder::new("one-coder");
    let shelf = folder.shelf();
    let size = timeline.canvas;
    let timeline = Arc::new(timeline);
    let cancel = AtomicBool::new(false);
    for part in 0..3 {
        let order = StackOrder {
            part,
            print: prints(&timeline, part)[1],
            size,
            style,
        };
        let made = maker.make(&shelf, &timeline, &order, &cancel, &mut |_| {});
        made.unwrap();
        // Готовый кусок лежит на полке, пока пишут следующий.
        assert_eq!(shelf.take(order.print).unwrap().about.frames, 90);
    }
    maker.finish().unwrap();
    let mut renderer = quick_renderer();
    for at in [0.0, 1.5, 2.97, 3.0, 4.4, 5.97, 6.0, 7.2, 8.97] {
        let live = renderer.render(&timeline, seconds(at), timeline.canvas);
        let live = live.unwrap();
        assert_eq!(live.issues, vec![]);
        let live = read_pixels(&live);
        let ready = renderer.render_with_stacks(&timeline, seconds(at), timeline.canvas, &shelf);
        let ready = ready.unwrap();
        assert_eq!(ready.stacked, 1, "{at}");
        assert_color(read_pixels(&ready).at(0.5, 0.5), live.at(0.5, 0.5));
    }
}

#[test]
fn one_coder_writes_every_part_of_a_range() {
    let timeline = changing_video(DecodePath::Software);
    let style = FilmStyle::default();
    let maker = StackMaker::plain(&gpu(), timeline.canvas, style, "ffv1").unwrap();
    parts_over_a_video(timeline, style, maker);
}

/// То же на живой видеокарте. По одному формату за запуск, потому что кодер в процессе один:
///
/// `FASTICREATOR_FILM_FORMAT=hevc cargo test -p media-engine --lib one_card_coder_writes_every_part -- --ignored --nocapture`
#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn one_card_coder_writes_every_part() {
    let key = std::env::var("FASTICREATOR_FILM_FORMAT").unwrap_or_else(|_| "hevc".into());
    let timeline = changing_video(DecodePath::Gpu);
    let style = FilmStyle {
        format: FilmFormat::from_key(&key).unwrap(),
        quality: FilmQuality::High,
    };
    let maker = StackMaker::open(&gpu(), timeline.canvas, style).unwrap();
    parts_over_a_video(timeline, style, maker);
    println!("{key}: три файла под одним кодером");
}

#[test]
fn an_outdated_order_is_refused_before_anything_is_written() {
    let folder = Folder::new("outdated");
    let shelf = folder.shelf();
    let mut timeline = three_layers();
    let order = order(&timeline, 3);
    restyle(&mut timeline, 0, 0.5);
    let cancel = AtomicBool::new(false);
    let mut maker = plain_maker(&order);
    let made = maker.make(&shelf, &timeline, &order, &cancel, &mut |_| {});
    assert!(made.is_err());
    assert!(!shelf.has(order.print));
    assert!(!folder.0.join("frames").exists());
}

#[test]
fn an_exact_frame_never_comes_from_a_smaller_film() {
    let folder = Folder::new("exact");
    let shelf = folder.shelf();
    let timeline = Arc::new(three_layers());
    put(&shelf, prints(&timeline, 0)[2], &film("FFFF00"), true);
    let mut renderer = quick_renderer();
    let look = |detail, renderer: &mut FrameRenderer| {
        renderer.set_detail(detail);
        let frame = renderer
            .render_with_stacks(&timeline, seconds(1.0), timeline.canvas, &shelf)
            .unwrap();
        (frame.stacked, frame.is_rough)
    };
    assert_eq!(look(Detail::Fast(None), &mut renderer), (2, true));
    assert_eq!(look(Detail::Exact, &mut renderer), (0, false));
}

/// Снимок прошлого в отпечатке: содержимое графики стоит, но деталь слушает часы снаружи, и куски
/// с разным временем — разные картинки.
#[test]
fn the_clock_outside_is_part_of_the_picture() {
    #[derive(Debug)]
    struct Fading;
    impl StyleSource for Fading {
        fn visual_at(&self, at: Moment<'_>) -> VisualStyle {
            let outside = at.outside().map_or(0.0, |outer| outer.at.as_secs_f64());
            VisualStyle {
                opacity: 1.0 / (1.0 + outside),
                ..VisualStyle::default()
            }
        }
        fn gain_at(&self, _: MediaTime) -> f32 {
            1.0
        }
    }
    let of = |style: Arc<dyn StyleSource>| {
        let mut part = picture(11, "FF0000", 0.5);
        part.style = style;
        let inner = montage(vec![part], 6.0);
        let mut segment = MediaSegment::new(Material::Montage(Arc::new(inner)), MediaTime::ZERO);
        segment.pace = steady(0);
        let mut outer = clip(1, VisualContent::Media(segment), VisualStyle::default());
        outer.range = range(0.0, 6.0);
        let timeline = montage(vec![outer], 6.0);
        [0, 1].map(|part| *prints(&timeline, part).last().unwrap())
    };
    let [first, second] = of(Arc::new(FixedStyle(VisualStyle::default(), 1.0)));
    assert_eq!(first, second);
    let [first, second] = of(Arc::new(Fading));
    assert_ne!(first, second);
}

/// Стена и тот, кто везёт фигуру под ней.
#[derive(Debug)]
struct Wall(CopiesLook, Option<GuideLead>);

impl CopiesSource for Wall {
    fn copies_at(&self, _: Moment<'_>) -> CopiesLook {
        self.0.clone()
    }

    fn lead_at(&self, _: Moment<'_>) -> Option<GuideLead> {
        self.1.clone()
    }
}

/// Фигуру под копиями увезла физика: стена описана теми же числами, а картинка уже другая.
#[test]
fn a_ride_of_the_shape_under_the_copies_is_part_of_the_picture() {
    let guide = Guide::new(vec![[0.0, 0.0, 50.0, 0.0]]).unwrap();
    let wall = CopiesLook {
        count: 6,
        arrangement: Arrangement::Along {
            guide: Arc::new(guide),
            slide: 0.0,
            turns_along: false,
        },
        each: CopyLook::PLAIN,
        next: CopyLook::PLAIN,
        scatter: CopyScatter::default(),
        formulas: CopyFormulas::default(),
        waves: Vec::new(),
        zones: Vec::new(),
    };
    let print = |shift: Option<f32>| {
        let lead = shift.map(|shift| GuideLead {
            line: None,
            source: None,
            own: None,
            to_frame: [[1.0, 0.0, shift], [0.0, 1.0, 0.0]],
            pace: 0.0,
        });
        let mut clip = picture(1, "FF0000", 0.2);
        clip.copies = Some(Arc::new(Wall(wall.clone(), lead)));
        prints(&montage(vec![clip], 2.0), 0)
    };
    assert_eq!(print(Some(10.0)), print(Some(10.0)));
    assert_ne!(print(Some(10.0)), print(None));
    assert_ne!(print(Some(10.0)), print(Some(11.0)));
}

/// Одна поза волны, один отрезок чужой фигуры, одна запись формулы или зона — это уже другая картинка. А та же
/// стена из новых списков — прежняя.
#[test]
fn every_number_of_the_copies_is_part_of_the_picture() {
    let pose = |size| CopyLook {
        size,
        ..CopyLook::PLAIN
    };
    let wall = |last: f64, end: f32, sample: f32, zones: Vec<CopyZone>| {
        let guide = Guide::new(vec![[0.0, 0.0, 50.0, 0.0], [50.0, 0.0, 50.0, end]]).unwrap();
        let words = formula::Words {
            own: formula::Kind::Number,
            references: &[],
            repeats: formula::Repeats::PerCopy,
        };
        let formula = Arc::new(
            formula::Formula::new("index * 2", &words, formula::Version::CURRENT).unwrap(),
        );
        CopiesLook {
            count: 6,
            arrangement: Arrangement::Along {
                guide: Arc::new(guide),
                slide: 0.0,
                turns_along: false,
            },
            each: CopyLook::PLAIN,
            next: CopyLook::PLAIN,
            scatter: CopyScatter::default(),
            formulas: CopyFormulas {
                turn: Some(CopyFormula {
                    formula,
                    lanes: vec![CopyLane::Index],
                    courses: vec![CopyCourse {
                        from: 0.0,
                        step: 0.1,
                        samples: [1.0, sample].into(),
                    }],
                    limits: [-360.0, 360.0],
                    unit: 1.0,
                }),
                ..CopyFormulas::default()
            },
            waves: vec![CopyWave {
                order: CopyOrder::Forward,
                poses: [pose(0.5), pose(last)].into(),
            }],
            zones,
        }
    };
    let print = |look: CopiesLook| {
        let mut clip = picture(1, "FF0000", 0.2);
        clip.copies = Some(Arc::new(Wall(look, None)));
        prints(&montage(vec![clip], 2.0), 0)
    };
    let zone = CopyZone {
        outline: ZoneOutline::Box,
        place: [0.0; 2],
        reach: [10.0; 2],
        soft: 0.5,
        is_outside: false,
        look: pose(2.0),
        paint: [0.0; 4],
    };
    let known = print(wall(1.0, 40.0, 3.0, Vec::new()));
    assert_eq!(print(wall(1.0, 40.0, 3.0, Vec::new())), known);
    for changed in [
        wall(1.1, 40.0, 3.0, Vec::new()),
        wall(1.0, 41.0, 3.0, Vec::new()),
        wall(1.0, 40.0, 3.5, Vec::new()),
        wall(1.0, 40.0, 3.0, vec![zone]),
    ] {
        assert_ne!(print(changed.clone()), known, "{changed:?}");
    }
}
