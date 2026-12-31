//! Снимки изнутри кадра: числа в них те самые, а без заказа не занято ничего.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::snaps::SnapRoom;
use crate::{
    render::{FrameRenderer, RenderPace, RenderedFrame},
    test_support::*,
    timeline::*,
};
use gpu::{Gpu, Purpose, TransferDirection};
use std::collections::BTreeSet;
use trace::FrameId;

const CLIP: u64 = 7;

fn order(points: &[SnapPoint]) -> SnapOrder {
    SnapOrder {
        points: points.iter().copied().collect(),
        clip: None,
        longest_side: 64.try_into().unwrap(),
        most_numbers: 1 << 20,
        room: SnapRoom::of(16 << 20),
        every: 1.try_into().unwrap(),
        turn: 0,
        sound: None,
    }
}

/// Серый кадр из файла, осветлённый правкой и обрезанный кругом.
fn montage() -> Timeline {
    let content = VisualContent::Media(segment(solid("808080"), 0.0));
    let mut shown = clip(CLIP, content, VisualStyle::default());
    shown.effects = vec![effect("correction", &[("exposure", 1.0)])].into();
    shown.masks = vec![round_mask()].into();
    timeline(vec![vec![shown]])
}

/// Круг в середине кадра, вокруг него пусто.
fn round_mask() -> Mask {
    Mask {
        shape: MaskShape::Ellipse {
            size: [200.0, 200.0],
        },
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0, 0.0],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }
}

fn draw(gpu: &Gpu, timeline: &Timeline, order: Option<SnapOrder>) -> RenderedFrame {
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    renderer.snap_next(order.map(Arc::new));
    let frame = renderer.render(timeline, seconds(0.5), CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    frame
}

/// Точки снимка картинки числами: канал за каналом.
fn numbers(snap: &Snap, bytes: &[u8]) -> Vec<[f32; 4]> {
    let SnapContent::Picture { pixel, .. } = snap.content else {
        panic!("это не картинка");
    };
    let half = |at: usize| half::f16::from_le_bytes([bytes[at], bytes[at + 1]]).to_f32();
    match pixel {
        SnapPixel::Rgba8 => bytes
            .chunks(4)
            .map(|point| [0, 1, 2, 3].map(|channel| f32::from(point[channel]) / 255.0))
            .collect(),
        SnapPixel::Rgba16Float => (0..bytes.len() / 8)
            .map(|point| [0, 1, 2, 3].map(|channel| half(point * 8 + channel * 2)))
            .collect(),
        SnapPixel::R16Float => (0..bytes.len() / 4)
            .map(|point| [half(point * 4), half(point * 4 + 2), 0.0, 0.0])
            .collect(),
    }
}

fn taken(frame: &RenderedFrame, point: SnapPoint) -> (SnapContent, Vec<[f32; 4]>) {
    let snaps = frame.snaps.as_ref().unwrap();
    assert_eq!(snaps.refused, []);
    let place = snaps.pieces.iter().position(|own| own.point == point);
    let place = place.unwrap_or_else(|| panic!("{point:?} не снят"));
    let piece = &snaps.pieces[place];
    let read = snaps.read().unwrap();
    assert_eq!(read[place].len() as u64, piece.bytes());
    (piece.content, numbers(piece, &read[place]))
}

fn near(value: f32, expected: f64, what: &str) {
    assert!(
        (f64::from(value) - expected).abs() < 0.01,
        "{what}: {value} вместо {expected}"
    );
}

/// Серый 0x80 после декодера — это свет, после экспозиции в одну ступень его вдвое больше, а маска вырезает круг.
#[test]
fn every_point_holds_the_numbers_of_its_own_stage() {
    let points = [
        SnapPoint::Source,
        SnapPoint::Clip,
        SnapPoint::Mask,
        SnapPoint::Frame,
    ];
    let frame = draw(&gpu(), &montage(), Some(order(&points)));
    let gray = 128.0 / 255.0;
    let light = color::from_screen([gray; 3], color::Tone::SCREEN);
    let brighter = color::to_screen(light.map(|own| own * 2.0), color::Tone::SCREEN);
    let size = PixelSize {
        width: 64,
        height: 36,
    };
    let middle = (size.height / 2 * size.width + size.width / 2) as usize;

    let (content, source) = taken(&frame, SnapPoint::Source);
    let of = |colour, pixel| SnapContent::Picture {
        size,
        from: CANVAS,
        pixel,
        colour,
    };
    assert_eq!(content, of(SnapColour::Light, SnapPixel::Rgba16Float));
    near(source[0][0], light[0], "свет источника");
    near(source[middle][3], 1.0, "непрозрачность источника");

    let (content, own) = taken(&frame, SnapPoint::Clip);
    assert_eq!(content, of(SnapColour::Screen, SnapPixel::Rgba16Float));
    near(own[0][1], brighter[1], "клип после правок");

    let (content, mask) = taken(&frame, SnapPoint::Mask);
    assert_eq!(content, of(SnapColour::Coverage, SnapPixel::R16Float));
    near(mask[middle][0], 1.0, "середина маски");
    near(mask[0][0], 0.0, "угол маски");

    let (content, shown) = taken(&frame, SnapPoint::Frame);
    assert_eq!(content, of(SnapColour::Screen, SnapPixel::Rgba8));
    near(shown[middle][0], brighter[0], "середина кадра");
    near(shown[0][0], 0.0, "угол кадра");
}

/// Снимок не меньше кадра повторяет его байт в байт, а уменьшенный — среднее точек, которые в него попали.
#[test]
fn a_reduced_picture_is_the_mean_of_what_it_covers() {
    let still = |id, color| {
        let content = VisualContent::Media(segment(solid(color), 0.0));
        clip(id, content, VisualStyle::default())
    };
    // Левая половина красная, правая синяя.
    let mut right = still(CLIP + 1, "0000ff");
    let half = Mask {
        shape: MaskShape::Rectangle {
            size: [320.0, 400.0],
            roundness: 0.0,
        },
        center: [160.0, 0.0],
        ..round_mask()
    };
    right.masks = vec![half].into();
    let timeline = timeline(vec![vec![still(CLIP, "ff0000")], vec![right]]);
    let whole = SnapOrder {
        longest_side: 4096.try_into().unwrap(),
        ..order(&[SnapPoint::Frame])
    };
    let frame = draw(&gpu(), &timeline, Some(whole));
    let snaps = frame.snaps.as_ref().unwrap();
    let exact = snaps.read().unwrap().remove(0);
    assert_eq!(*exact, *read_texture(&frame.texture).tight());

    // Два на два: по две точки на каждую половину.
    let tiny = SnapOrder {
        longest_side: 2.try_into().unwrap(),
        ..order(&[SnapPoint::Frame])
    };
    let frame = draw(&gpu(), &timeline, Some(tiny));
    let (content, points) = taken(&frame, SnapPoint::Frame);
    let SnapContent::Picture { size, .. } = content else {
        panic!("это не картинка");
    };
    let whole = read_pixels(&frame);
    for (place, point) in points.iter().enumerate() {
        let (x, y) = (place as u32 % size.width, place as u32 / size.width);
        let at = |own: u32, all: u32| (f64::from(own) + 0.5) / f64::from(all);
        let expected = whole.at(at(x, size.width), at(y, size.height));
        for channel in 0..3 {
            let wanted = f64::from(expected[channel]) / 255.0;
            near(point[channel], wanted, "цвет половины");
        }
    }
    assert_eq!(points.len(), 4);
}

/// Выключенный захват не занимает видеопамяти, ничего не отдаёт процессору и не добавляет ни одного прохода, а включённый
/// оставляет картинку прежней.
#[test]
fn without_an_order_nothing_is_taken_and_nothing_is_added() {
    let gpu = own_gpu();
    let timeline = montage();
    let feed = gpu.watch_timings(16.try_into().unwrap());
    let passes = |frame: &RenderedFrame| {
        let patience = std::time::Duration::from_secs(20);
        gpu.wait(frame.submission.unwrap(), patience).unwrap();
        gpu.tidy();
        let news = feed.take();
        let labels = news.timings.iter().flat_map(|timing| &timing.spans);
        let unmeasured: u32 = news.timings.iter().map(|timing| timing.unmeasured).sum();
        assert_eq!(unmeasured, 0);
        labels.map(|span| span.label.clone()).collect::<Vec<_>>()
    };
    let before = gpu.transfers();
    PATHS_MADE.set(0);
    let plain = draw(&gpu, &timeline, None);
    assert!(plain.snaps.is_none());
    assert_eq!(PATHS_MADE.get(), 0, "без заказа память не берут и на адрес");
    let usual = passes(&plain);
    assert!(!usual.is_empty());
    assert_eq!(gpu.memory().used(Purpose::Capture), 0);
    let moved = gpu.transfers().since(&before);
    assert_eq!(moved.total(TransferDirection::FromCard).count, 0);

    let snapped = draw(&gpu, &timeline, Some(order(&[SnapPoint::Clip])));
    assert_eq!(PATHS_MADE.get(), 1, "а с заказом — один адрес на снимок");
    let more = passes(&snapped);
    let without: Vec<_> = more.iter().filter(|label| *label != "Snapshot").collect();
    assert_eq!(more.len(), usual.len() + 1);
    assert_eq!(without, usual.iter().collect::<Vec<_>>());
    let taken = snapped.snaps.as_ref().unwrap().bytes();
    assert!(gpu.memory().used(Purpose::Capture) >= taken);
    // Снимки ещё на видеокарте: процессор за ними не ходил.
    let moved = gpu.transfers().since(&before);
    assert_eq!(moved.total(TransferDirection::FromCard).count, 0);
    assert_eq!(
        *gpu.read_texture(&plain.texture).unwrap().bytes,
        *gpu.read_texture(&snapped.texture).unwrap().bytes,
        "снимок изменил кадр"
    );
    drop(snapped);
    gpu.tidy();
    assert_eq!(gpu.memory().used(Purpose::Capture), 0, "снимки не отпущены");
}

/// Не поместилось — снимка нет и сказано почему, а кадр на месте. Заказ одного клипа чужих не трогает.
#[test]
fn a_small_room_and_a_named_clip_are_obeyed() {
    let tight = SnapOrder {
        room: SnapRoom::of(64 * 36 * 4),
        ..order(&[SnapPoint::Clip, SnapPoint::Frame])
    };
    let frame = draw(&gpu(), &montage(), Some(tight));
    let snaps = frame.snaps.as_ref().unwrap();
    let points: Vec<_> = snaps.pieces.iter().map(|piece| piece.point).collect();
    assert_eq!(points, [SnapPoint::Frame]);
    assert_eq!(snaps.refused, [(SnapPoint::Clip, SnapRefusal::NoRoom)]);

    let of = |own| SnapOrder {
        clip: Some(own),
        ..order(&[SnapPoint::Clip])
    };
    let count = |own| {
        let frame = draw(&gpu(), &montage(), Some(of(own)));
        frame.snaps.as_ref().unwrap().pieces.len()
    };
    assert_eq!((count(CLIP), count(CLIP + 1)), (1, 0));
}

/// Предел один на все кадры, пока их снимки живы, у кого бы они ни лежали, а отпущенное место снова годится.
#[test]
fn the_room_is_shared_by_every_frame_that_is_still_held() {
    let bytes = 64 * 36 * 4;
    let shared = SnapOrder {
        room: SnapRoom::of(2 * bytes),
        ..order(&[SnapPoint::Frame])
    };
    let taken = || draw(&gpu(), &montage(), Some(shared.clone()));
    let refused = |frame: &RenderedFrame| frame.snaps.as_ref().unwrap().refused.len();
    let (first, second, third) = (taken(), taken(), taken());
    assert_eq!([&first, &second, &third].map(refused), [0, 0, 1]);
    assert_eq!(shared.room.used(), 2 * bytes);
    drop(first);
    assert_eq!(shared.room.used(), bytes);
    assert_eq!(refused(&taken()), 0);
}

/// Шейдер снимка не собрался: снимка нет, причина названа, кадр прежний, а место под несостоявшийся снимок не занято.
#[test]
fn a_shader_that_does_not_build_takes_no_room() {
    let folder = std::env::temp_dir().join(format!("fasticreator-snap-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("snap.wgsl"), "это не шейдер").unwrap();
    let origin = gpu::ShaderOrigin::Folder(folder.clone());
    let mut renderer = FrameRenderer::with_shaders(gpu(), RenderPace::Offline, origin);
    let wanted = order(&[SnapPoint::Clip, SnapPoint::Frame]);
    renderer.snap_next(Some(Arc::new(wanted.clone())));
    let frame = renderer.render(&montage(), seconds(0.5), CANVAS);
    std::fs::remove_dir_all(&folder).unwrap();
    let frame = frame.unwrap();
    let snaps = frame.snaps.as_ref().unwrap();
    assert_eq!(snaps.pieces.len(), 0);
    assert_eq!(
        snaps.refused,
        [SnapPoint::Clip, SnapPoint::Frame].map(|own| (own, SnapRefusal::Failed))
    );
    assert_eq!(wanted.room.used(), 0, "место занято снимком, которого нет");
}

#[derive(Debug)]
struct Still(Matter);

impl MatterSource for Still {
    fn matter_at(&self, _: Moment<'_>) -> Option<Matter> {
        Some(self.0.clone())
    }
}

/// Числа физики — ровно те, из которых рисовали, и от длинного расчёта берётся начало.
#[test]
fn physics_is_taken_as_it_lies_on_the_card() {
    let places: Vec<[f32; 2]> = (0..200).map(|at| [at as f32 - 100.0, 5.0]).collect();
    let basin = ([-400.0, -300.0], [800.0, 600.0], 8.0);
    let flow = MatterFlow::of(&gpu(), [&places, &places], basin).unwrap();
    let look = MatterLook {
        texture: MatterTexture::Smooth { foam: 0.0 },
        color: [0.0, 0.0, 1.0, 1.0],
        shine: 0.0,
    };
    let source = MatterContent(Arc::new(Still(Matter::Grains { flow, look })));
    let clip = clip(CLIP, VisualContent::Matter(source), VisualStyle::default());
    let some = SnapOrder {
        most_numbers: 64 * 4,
        ..order(&[SnapPoint::Matter])
    };
    let frame = draw(&gpu(), &timeline(vec![vec![clip]]), Some(some));
    let snaps = frame.snaps.as_ref().unwrap();
    assert_eq!((snaps.pieces.len(), &*snaps.refused), (2, &[][..]));
    let SnapContent::Numbers {
        what,
        side,
        words,
        of,
    } = snaps.pieces[0].content
    else {
        panic!("это не числа");
    };
    let grains = SnapNumbers::Grains {
        corner: [-400.0, -300.0],
        sides: [800.0, 600.0],
    };
    assert_eq!((what, side), (grains, SnapSide::Before));
    assert_eq!((words, of), (64, 200));
    let read = snaps.read().unwrap();
    for (word, place) in read[1].chunks(4).zip(&places) {
        let part = |at: usize| f32::from(u16::from_le_bytes([word[at], word[at + 1]])) / 65534.0;
        near(part(0) * 800.0 - 400.0, place[0].into(), "место крупинки");
        near(part(2) * 600.0 - 300.0, place[1].into(), "высота крупинки");
    }
}

#[test]
fn every_nth_frame_is_taken_and_an_empty_order_takes_none() {
    let of = |number| FrameTrace {
        frame: Some(FrameId::new(number)),
        ..FrameTrace::UNKNOWN
    };
    let third = SnapOrder {
        every: 3.try_into().unwrap(),
        ..order(&[SnapPoint::Frame])
    };
    let taken: Vec<_> = (1..=7).filter(|own| third.takes(of(*own))).collect();
    assert_eq!(taken, [3, 6]);
    let empty = SnapOrder {
        points: BTreeSet::new(),
        ..third
    };
    assert!(!empty.takes(of(3)));
}

#[test]
fn a_picture_never_grows_and_keeps_its_shape() {
    let size = |width, height, longest| {
        let size = shrunk(PixelSize { width, height }, longest);
        (size.width, size.height)
    };
    assert_eq!(size(1920, 1080, 640), (640, 360));
    assert_eq!(size(1080, 1920, 640), (360, 640));
    assert_eq!(size(64, 36, 640), (64, 36));
    assert_eq!(size(4000, 1, 640), (640, 1));
}
