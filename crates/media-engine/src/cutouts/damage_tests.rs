#![allow(clippy::unwrap_used)]
//! Кадр плёнки испортился на диске. Фон, который человек убрал, не должен вернуться ни в готовый файл, ни молча на экран.
use super::{
    Check, Films, MakingOrder,
    film::{Cover, FilmWriter, HEADER, MARK},
    making::{Watch, make},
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
    time::MediaRange,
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
    let mut writer = FilmWriter::open(path, &|| true).unwrap();
    (0..FRAMES).for_each(|frame| writer.add(seen(frame), cover).unwrap());
}

/// Один байт в точках кадра стал другим: так портится и файл на больном диске. Все кадры плёнки — `cover`.
fn spoil(path: &Path, cover: &Cover, frame: u32) {
    let record = (HEADER + cover.pack().len()) as u64;
    let place = MARK.len() as u64 + record * u64::from(frame) + HEADER as u64;
    let file = fs::File::options().read(true).write(true).open(path);
    let file = file.unwrap();
    let mut byte = [0];
    file.read_exact_at(&mut byte, place).unwrap();
    file.write_all_at(&[!byte[0]], place).unwrap();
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
    let settings = ExportSettings {
        path: target.clone(),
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
    };
    let export = || {
        let mut cut = Vec::new();
        let outcome = export_seen_by(&gpu(), &montage, &settings, |frame| {
            cut.push(is_cut(&read_pixels(frame)));
        });
        (outcome, cut)
    };
    let whole = (Ok(()), vec![true; FRAMES as usize]);
    assert_eq!(export(), whole);
    fs::remove_file(&target).unwrap();

    // Кадр испортился: файла нет, и отказ называет клип.
    spoil(&fine, &left(0.5), SPOILED);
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

/// На показе за испорченный кадр стоит форма без края, и о плёнке говорят. Посчитали кадр заново — рисовальщик видит его сам, и говорить больше не о чем.
#[test]
fn a_show_tells_of_the_spoiled_frame_and_sees_the_new_one() {
    let shelf = Shelf::new("spoiled-show");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    let fine = films.fine.clone().unwrap();
    film(&films.rough, &left(0.5));
    film(&fine, &left(0.25));
    spoil(&fine, &left(0.25), SPOILED);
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

/// По дороге понадобилась форма с испорченного кадра: на плёнки больше не надеются, сверяют их и доводят дело до конца.
#[test]
fn a_spoiled_shape_under_a_new_edge_is_counted_again() {
    let shelf = Shelf::new("spoiled-shape");
    let cutout = cutout(&shelf);
    let films = Films::of(&cutout).unwrap();
    film(&films.rough, &left(0.5));
    spoil(&films.rough, &left(0.5), SPOILED);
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
