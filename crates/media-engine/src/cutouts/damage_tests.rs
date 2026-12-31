#![allow(clippy::unwrap_used)]
//! Кадр плёнки испортился на диске. Фон, который человек убрал, не должен вернуться ни в готовый файл, ни молча на экран.
use super::{
    Check, Films, MakingOrder,
    beside::with_neighbours,
    film::{Cover, FilmWriter, HEADER, MARK},
    making::{Watch, make as make_exactly},
    missing,
    scouts::{Crew, Edger, First, Holder, IsWanted},
    tests::Shelf,
};
use crate::{
    error::{EngineError, Result},
    export::{
        Container, ExportSettings, IfTaken, Publishing, SoundTrack, VideoCodec,
        stand::export_seen_by,
    },
    render::{FrameRenderer, LayerIssue, RenderPace},
    test_support::*,
    time::{MediaRange, MediaTime},
    timeline::*,
};
use gpu::Texture;
use neural::{
    follow::Hint,
    matte::{Band, Inside, Order},
};
use std::{cell::Cell, fs, os::unix::fs::FileExt as _, path::Path, rc::Rc, sync::Arc};

const BLACK: [u8; 3] = [0, 0, 0];
const SIDE: u32 = 16;
/// Кадров в ролике и какой из них испортится.
const FRAMES: u32 = 6;
const SPOILED: u32 = 3;
/// Кадров на плёнке: последнему показанному нужны и соседи.
const FILMED: u32 = FRAMES + 2;

/// Досчитывает маску, как это делает служба: вместе с соседними кадрами.
fn make(
    gpu: &gpu::Gpu,
    crew: &dyn Crew,
    need: &CutoutNeed,
    how: (MakingOrder, Check),
    watch: &Watch<'_>,
) -> Result<()> {
    make_exactly(gpu, crew, &with_neighbours(gpu, need)?, how, watch)
}

fn seen(frame: u32) -> MediaRange {
    range(f64::from(frame) / 30.0, f64::from(frame + 1) / 30.0)
}

fn cutout(shelf: &Shelf) -> Arc<Cutout> {
    // Без видеоблока, а время кадров точное: у mkv оно округлено до миллисекунды, и кадры плёнки стояли бы мимо.
    let source = media(
        "lime-lossless.avi",
        "-f lavfi -i color=lime:s=64x36:r=30:d=1,format=yuv444p -c:v ffv1 -color_range tv -colorspace bt709",
    );
    Arc::new(Cutout {
        source,
        profile: None,
        at: seconds(0.0),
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
    })
}

/// Предмет — левая доля кадра.
fn left(share: f64) -> Cover {
    let points = (0..SIDE * SIDE).map(|place| {
        let x = (f64::from(place % SIDE) + 0.5) / f64::from(SIDE);
        if x < share { 255 } else { 0 }
    });
    Cover {
        width: SIDE,
        height: SIDE,
        points: points.collect(),
    }
}

fn film(path: &Path, cover: &Cover) {
    film_of(path, |_| cover.clone());
}

fn film_of(path: &Path, cover: impl Fn(u32) -> Cover) {
    let mut writer = FilmWriter::open(path, &|| true).unwrap();
    (0..FILMED).for_each(|frame| writer.add(seen(frame), &cover(frame)).unwrap());
}

/// Плёнка на диске и место, где в ней начинается запись этого кадра.
fn record_of(path: &Path, frame: u32) -> (fs::File, u64) {
    /// Где в заголовке длина сложенного кадра.
    const LENGTH_AT: u64 = 20;
    let file = fs::File::options().read(true).write(true).open(path);
    let file = file.unwrap();
    let record = (0..frame).fold(MARK.len() as u64, |start, _| {
        let mut length = [0; 4];
        file.read_exact_at(&mut length, start + LENGTH_AT).unwrap();
        start + HEADER as u64 + u64::from(u32::from_le_bytes(length))
    });
    (file, record)
}

/// Один байт в точках кадра стал другим: так портится и файл на больном диске.
fn spoil(path: &Path, frame: u32) {
    let (file, record) = record_of(path, frame);
    let place = record + HEADER as u64;
    let mut byte = [0];
    file.read_exact_at(&mut byte, place).unwrap();
    file.write_all_at(&[!byte[0]], place).unwrap();
}

/// Точки кадра целы, а виден он теперь будто бы до этого момента.
fn stretch_on_disk(path: &Path, frame: u32, until: MediaTime) {
    /// Где в заголовке конец времени кадра.
    const UNTIL_AT: u64 = 8;
    let (file, record) = record_of(path, frame);
    let until = until.ticks().to_le_bytes();
    file.write_all_at(&until, record + UNTIL_AT).unwrap();
}

/// Настройки файла, в который ложится весь ролик.
fn whole_film(target: &Path, montage: &Timeline) -> ExportSettings {
    ExportSettings {
        path: target.to_owned(),
        publishing: Publishing {
            if_taken: IfTaken::Refuse,
            folder: None,
        },
        range: MediaRange::new(seen(0).start, seen(FRAMES - 1).end),
        size: PixelSize {
            width: 64,
            height: 36,
        },
        frame_rate: montage.frame_rate,
        container: Container::Mp4,
        codec: VideoCodec::Hevc,
        video_bit_rate: 1_000_000,
        sound: SoundTrack::None,
    }
}

/// Чем кончился экспорт и на каких кадрах предмет вырезан.
fn exported(montage: &Timeline, settings: &ExportSettings) -> (Result<()>, Vec<bool>) {
    let mut cut = Vec::new();
    let outcome = export_seen_by(&gpu(), montage, settings, |frame| {
        cut.push(is_cut(&read_pixels(frame)));
    });
    (outcome, cut)
}

fn montage(cutout: &Arc<Cutout>) -> Timeline {
    let content = VisualContent::Media(segment(cutout.source.clone(), 0.0));
    let mut shown = clip(1, content, VisualStyle::default());
    let object = ObjectMask {
        takes: Takes::new(vec![cutout.clone()]).unwrap(),
        crispness: 0.0,
        quiet: 0.0,
        clean: 0.0,
    };
    shown.masks = vec![Mask {
        shape: MaskShape::Object(object),
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    }]
    .into();
    timeline(vec![vec![shown]])
}

/// Видны ли предмет слева и пустота справа. Оттенок зелёного здесь ни при чём: в avi не записано, как кодировали цвет.
fn is_cut(pixels: &Pixels) -> bool {
    pixels.at(0.25, 0.5)[1] > 200 && pixels.at(0.75, 0.5) == BLACK
}

#[test]
fn a_spoiled_frame_never_brings_the_ground_back_into_the_file() {
    let shelf = Shelf::new("spoiled-export");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    let fine = films.fine.clone().unwrap();
    film(&films.rough, &left(0.5));
    film(&fine, &left(0.5));
    let montage = montage(&cutout);
    let target = shelf.0.join("film.mp4");
    let settings = whole_film(&target, &montage);
    let export = || exported(&montage, &settings);
    let whole = (Ok(()), vec![true; FRAMES as usize]);
    assert_eq!(export(), whole);
    fs::remove_file(&target).unwrap();

    // Кадр испортился: файла нет, и отказ называет клип.
    spoil(&fine, SPOILED);
    let (outcome, cut) = export();
    assert_eq!(outcome, Err(EngineError::NotCutOut { clip: 1 }));
    assert_eq!(cut.len(), SPOILED as usize + 1, "дальше не писали");
    assert!(!target.exists());

    // Перед записью это видно, и досчитывают один этот кадр.
    let need = CutoutNeed {
        cutout: cutout.clone(),
        span: settings.range,
    };
    let lacking = missing(vec![need.clone()], &|| true).unwrap();
    assert_eq!(lacking, std::slice::from_ref(&need));
    assert_eq!(missing(vec![need.clone()], &|| false), None, "передумали");
    let drawn = Rc::new(Cell::new(0));
    let crew = Painter(drawn.clone());
    let watch = Watch {
        is_wanted: &|| true,
        report: &|_| {},
    };
    let how = (MakingOrder::Whole, Check::EveryFrame);
    make(&gpu(), &crew, &need, how, &watch).unwrap();
    assert_eq!(drawn.get(), 1);
    assert_eq!(missing(vec![need], &|| true).unwrap(), []);
    assert_eq!(export(), whole);
    fs::remove_file(&target).unwrap();

    // Края нет вовсе: форма без него — ещё не маска, и файлу она не годится.
    fs::remove_file(&fine).unwrap();
    let (outcome, _) = export();
    assert_eq!(outcome, Err(EngineError::NotCutOut { clip: 1 }));
    assert!(!target.exists());
}

/// Точки первого кадра целы, а время его испортилось: будто бы виден он до самого конца. Одна маска на весь ролик — тот же вернувшийся фон.
#[test]
fn a_spoiled_time_never_holds_one_mask_over_the_file() {
    let shelf = Shelf::new("spoiled-time");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    let fine = films.fine.clone().unwrap();
    film(&films.rough, &left(0.5));
    // На первом кадре предмет занимает его весь.
    film_of(&fine, |frame| left(if frame == 0 { 1.0 } else { 0.5 }));
    let montage = montage(&cutout);
    let target = shelf.0.join("film.mp4");
    let settings = whole_film(&target, &montage);
    let mut cut = vec![true; FRAMES as usize];
    cut[0] = false;
    assert_eq!(exported(&montage, &settings), (Ok(()), cut));
    fs::remove_file(&target).unwrap();

    stretch_on_disk(&fine, 0, settings.range.end);
    let (outcome, _) = exported(&montage, &settings);
    assert_eq!(outcome, Err(EngineError::NotCutOut { clip: 1 }));
    let need = CutoutNeed {
        cutout: cutout.clone(),
        span: settings.range,
    };
    let lacking = missing(vec![need.clone()], &|| true).unwrap();
    assert_eq!(lacking, std::slice::from_ref(&need));
    // Показ о такой плёнке тоже говорит: сама она уже не поправится.
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let shown = renderer.render(&montage, seen(2).start, CANVAS).unwrap();
    let damaged = |issue: &LayerIssue| issue.error == EngineError::FilmDamaged(fine.clone());
    assert!(shown.issues.iter().any(damaged), "{:?}", shown.issues);

    let watch = Watch {
        is_wanted: &|| true,
        report: &|_| {},
    };
    let how = (MakingOrder::Whole, Check::EveryFrame);
    make(&gpu(), &Painter::default(), &need, how, &watch).unwrap();
    assert_eq!(missing(vec![need], &|| true).unwrap(), []);
    let whole = (Ok(()), vec![true; FRAMES as usize]);
    assert_eq!(exported(&montage, &settings), whole);
    // И рисовальщик, который держал прежнюю плёнку открытой, видит новую.
    let shown = renderer.render(&montage, seen(2).start, CANVAS).unwrap();
    assert_eq!(shown.issues, vec![]);
    assert!(is_cut(&read_pixels(&shown)));
}

/// Предмет показали позже, чем нужна маска, и к ней идут назад — от показанного кадра. Испорчена форма ровно на нём: её тоже сверяют.
#[test]
fn the_frame_the_way_back_starts_from_is_checked_too() {
    let shelf = Shelf::new("spoiled-start");
    let mut cutout = Cutout::clone(&cutout(&shelf));
    cutout.at = seen(SPOILED).start;
    let cutout = Arc::new(cutout);
    let films = Films::of(&cutout).unwrap();
    film(&films.rough, &left(0.5));
    spoil(&films.rough, SPOILED);
    let need = CutoutNeed {
        cutout,
        span: MediaRange::new(seen(0).start, seen(SPOILED - 1).end),
    };
    let watch = Watch {
        is_wanted: &|| true,
        report: &|_| {},
    };
    let how = (MakingOrder::Whole, Check::EveryFrame);
    let made = make(&gpu(), &Painter::default(), &need, how, &watch);
    assert_eq!(made, Ok(()));
    assert_eq!(missing(vec![need], &|| true).unwrap(), []);
}

/// На показе за испорченный кадр стоит форма без края, и о плёнке говорят. Посчитали кадр заново — рисовальщик видит его сам, и говорить больше не о чем.
#[test]
fn a_show_tells_of_the_spoiled_frame_and_sees_the_new_one() {
    let shelf = Shelf::new("spoiled-show");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    let fine = films.fine.clone().unwrap();
    film(&films.rough, &left(0.5));
    film(&fine, &left(0.25));
    spoil(&fine, SPOILED);
    let montage = montage(&cutout);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut shown = |frame: u32| {
        let frame = renderer
            .render(&montage, seen(frame).start, CANVAS)
            .unwrap();
        let has_edge = read_pixels(&frame).at(0.4, 0.5) == BLACK;
        (has_edge, frame.issues)
    };
    assert_eq!(shown(SPOILED - 1), (true, vec![]));
    let trouble = LayerIssue {
        clip: 1,
        error: EngineError::FilmDamaged(fine.clone()),
    };
    assert_eq!(shown(SPOILED), (false, vec![trouble]), "видна форма");
    assert_eq!(shown(SPOILED + 1), (true, vec![]), "соседние целы");
    assert!(fine.exists());

    let mut writer = FilmWriter::open(&fine, &|| true).unwrap();
    writer.add(seen(SPOILED), &left(0.25)).unwrap();
    assert_eq!(shown(SPOILED), (true, vec![]));
}

/// Плёнку обрезали посреди последнего кадра. Сам он уже не появится, и показ говорит об этом, а не ждёт его молча.
#[test]
fn a_show_tells_of_a_film_cut_short() {
    let shelf = Shelf::new("cut-short");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    let fine = films.fine.clone().unwrap();
    film(&films.rough, &left(0.5));
    film(&fine, &left(0.5));
    let (file, record) = record_of(&fine, FRAMES - 1);
    // Точки здесь умещаются в один байт, поэтому режут посреди заголовка.
    file.set_len(record + HEADER as u64 / 2).unwrap();
    let montage = montage(&cutout);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut issues = |frame: u32| {
        let shown = renderer.render(&montage, seen(frame).start, CANVAS);
        shown.unwrap().issues
    };
    assert_eq!(issues(FRAMES - 2), []);
    let trouble = LayerIssue {
        clip: 1,
        error: EngineError::FilmDamaged(fine),
    };
    assert_eq!(issues(FRAMES - 1), [trouble]);
}

/// Кусок ролика на десятой доле скорости. Один кадр файла стоит на экране десять кадров монтажа и плавно сменяется следующим, поэтому маска нужна и следующему, хотя до него ещё
/// далеко.
#[test]
fn a_short_film_of_a_slow_clip_has_every_mask_it_draws() {
    let shelf = Shelf::new("slow-part");
    let cutout = cutout(&shelf);
    let mut montage = montage(&cutout);
    let shown = &mut montage.visual_tracks[0].clips[0];
    let VisualContent::Media(segment) = &mut shown.content else {
        unreachable!("клип — видео");
    };
    segment.frames = FrameFill::Blend;
    segment.pace = Pace::Steady(PlaybackSpeed {
        numerator: 1,
        denominator: 10,
    });
    let target = shelf.0.join("film.mp4");
    let watch = Watch {
        is_wanted: &|| true,
        report: &|_| {},
    };
    let how = (MakingOrder::Whole, Check::EveryFrame);
    // Плёнка растёт от куска к куску: каждому хватает того, что посчитали ради него.
    for last in [16, 19, 21, 30] {
        let settings = ExportSettings {
            range: MediaRange::new(seen(last - 3).start, seen(last - 1).end),
            ..whole_film(&target, &montage)
        };
        let takes = montage.takes_for(&settings.frames());
        let needs: Vec<_> = takes.iter().flat_map(ShownTakes::needs).collect();
        for need in &needs {
            make(&gpu(), &Painter::default(), need, how, &watch).unwrap();
        }
        assert_eq!(missing(needs, &|| true).unwrap(), []);
        assert_eq!(
            exported(&montage, &settings),
            (Ok(()), vec![true; 3]),
            "{last}"
        );
        fs::remove_file(&target).unwrap();
    }
}

/// По дороге понадобилась форма с испорченного кадра: на плёнки больше не надеются, сверяют их и доводят дело до конца.
#[test]
fn a_spoiled_shape_under_a_new_edge_is_counted_again() {
    let shelf = Shelf::new("spoiled-shape");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    film(&films.rough, &left(0.5));
    spoil(&films.rough, SPOILED);
    let need = CutoutNeed {
        cutout,
        span: MediaRange::new(seen(0).start, seen(FRAMES - 1).end),
    };
    let watch = Watch {
        is_wanted: &|| true,
        report: &|_| {},
    };
    let crew = Painter::default();
    let make = |check| make(&gpu(), &crew, &need, (MakingOrder::Whole, check), &watch);
    let damaged = Err(EngineError::FilmDamaged(films.rough.clone()));
    assert_eq!(make(Check::Index), damaged);
    assert_eq!(make(Check::EveryFrame), Ok(()));
    assert_eq!(missing(vec![need.clone()], &|| true).unwrap(), []);
}

/// Рисует предмет левой половиной кадра. Считает нарисованные края.
#[derive(Clone, Default)]
struct Painter(Rc<Cell<u32>>);

impl Crew for Painter {
    fn holder(&self, _: IsWanted<'_>) -> Result<Box<dyn Holder>> {
        Ok(Box::new(self.clone()))
    }

    fn edger(&self, _: &EdgeCare, _: PixelSize, _: u32, _: IsWanted<'_>) -> Result<Box<dyn Edger>> {
        Ok(Box::new(self.clone()))
    }
}

impl Holder for Painter {
    fn side(&self) -> u32 {
        SIDE
    }

    fn show(&mut self, _: &Texture, _: First, _: IsWanted<'_>) -> Result<Cover> {
        Ok(left(0.5))
    }

    fn find(&mut self, _: &Texture, _: IsWanted<'_>) -> Result<Cover> {
        Ok(left(0.5))
    }
}

impl Edger for Painter {
    fn draw(&mut self, _: &Texture, _: &Cover, _: &[Order], _: IsWanted<'_>) -> Result<Cover> {
        self.0.set(self.0.get() + 1);
        Ok(left(0.5))
    }
}
