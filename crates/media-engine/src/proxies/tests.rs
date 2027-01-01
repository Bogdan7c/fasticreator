//! Лёгкие копии: стоят ровно на месте исходных кадров, не меняют цвет и не прыгают на стыках.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{
    error::EngineError,
    films::{
        Film, FilmCoder, FilmFormat, FilmMatrix, FilmQuality, FilmRate, FilmRecipe, FilmWriter,
    },
    render::{Detail, FrameRenderer, RenderPace},
    test_support::*,
    timeline::{MediaSegment, VisualStyle},
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const fn share(divisor: u32) -> ProxyScale {
    ProxyScale::Share {
        divisor,
        least_side: 1280,
    }
}

const HALF: ProxyScale = share(2);
const QUARTER: ProxyScale = share(4);

pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(name: &str) -> Self {
        let name = format!("fasticreator-proxies-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub(crate) fn shelf(&self) -> ProxyShelf {
        ProxyShelf::open(self.0.join("proxies"), HALF)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn montage(source: PathBuf, profile: Option<color::Profile>) -> Timeline {
    let segment = MediaSegment {
        profile,
        ..segment(source, 0.0)
    };
    let mut whole = clip(1, VisualContent::Media(segment), VisualStyle::default());
    whole.range = range(0.0, 6.0);
    timeline(vec![vec![whole]])
}

#[test]
fn footage_is_listed_with_its_range_even_inside_a_compound() {
    let mut inner = montage(counter(), None);
    inner.duration = seconds(6.0);
    let nested = MediaSegment::new(
        Material::Montage(std::sync::Arc::new(inner)),
        MediaTime::ZERO,
    );
    let mut compound = clip(7, VisualContent::Media(nested), VisualStyle::default());
    compound.range = range(1.0, 3.0);
    let mut backwards = segment(counter(), 5.0);
    backwards.pace = steady(-2);
    let mut reversed = clip(8, VisualContent::Media(backwards), VisualStyle::default());
    reversed.range = range(3.0, 4.0);
    let used = timeline(vec![vec![compound, reversed]]).footage();
    assert_eq!(used.len(), 2);
    assert_eq!(
        (used[0].range, used[0].shown),
        (range(0.0, 6.0), range(1.0, 3.0))
    );
    assert_eq!(
        (used[1].range, used[1].shown),
        (range(3.0, 5.0), range(3.0, 4.0))
    );
    assert_eq!((used[0].speed, used[1].speed), (1.0, 2.0));
    let parts = ProxyPart::covering(&counter(), HALF, range(9.0, 20.0));
    let numbers: Vec<_> = parts.iter().map(|part| part.number).collect();
    assert_eq!(numbers, [0, 1], "двадцатая секунда уже не входит");
}

#[test]
fn a_copy_is_smaller_but_never_tiny() {
    let size = |width, height| PixelSize { width, height };
    let half = |width, height| HALF.of(size(width, height));
    assert_eq!(half(8192, 4320), size(4096, 2160));
    assert_eq!(half(6008, 3168), size(3004, 1584));
    assert_eq!(half(1920, 1080), size(1280, 720));
    assert_eq!(half(1080, 1920), size(720, 1280), "снято стоя");
    assert_eq!(half(640, 360), size(640, 360), "мелкое не растёт");
    let quarter = |width, height| QUARTER.of(size(width, height));
    assert_eq!(quarter(8192, 4320), size(2048, 1080));
    assert_eq!(quarter(3840, 2160), size(1280, 720));
    assert_eq!(share(1).of(size(3840, 2160)), size(3840, 2160));
}

#[test]
fn a_named_resolution_is_kept_for_any_frame_shape() {
    let size = |width, height| PixelSize { width, height };
    let small = ProxyScale::LongSide(640);
    assert_eq!(small.of(size(3840, 2160)), size(640, 360));
    assert_eq!(small.of(size(2160, 3840)), size(360, 640), "снято стоя");
    assert_eq!(small.of(size(8192, 4096)), size(640, 320), "пропорции свои");
    assert_eq!(small.of(size(320, 180)), size(320, 180), "мелкое не растёт");
    assert_eq!(
        ProxyScale::LongSide(1920).of(size(6008, 3168)),
        size(1920, 1012)
    );
    assert_ne!(small.numbers(), ProxyScale::LongSide(960).numbers());
}

/// Кладёт на полку кусок из готового файла: для проверок, где кодировать нельзя.
fn put(shelf: &ProxyShelf, source: &Path, number: u32, starts: &[f64], end: Option<f64>) {
    put_film(shelf, source, &counter(), number, starts, end);
}

pub(crate) fn put_film(
    shelf: &ProxyShelf,
    source: &Path,
    film: &Path,
    number: u32,
    starts: &[f64],
    end: Option<f64>,
) {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.footage_frame(source, MediaTime::ZERO).unwrap();
    let part = ProxyPart {
        source: source.to_owned(),
        look: HALF,
        number,
    };
    let folder = shelf.folder_of(&part).unwrap().with_extension("part");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(film, folder.join(crate::copies::FILM)).unwrap();
    let ticks = |at: f64| seconds(at).ticks();
    let about = crate::copies::About {
        original: frame.original.unwrap(),
        starts: starts.iter().copied().map(ticks).collect(),
        end: end.map(ticks),
        matrix: FilmMatrix::Bt709,
    };
    shelf.put(&part, &about, &folder).unwrap();
}

#[test]
fn a_frame_is_found_by_its_own_time_across_the_joint_of_parts() {
    let folder = Folder::new("joint");
    let shelf = folder.shelf();
    let source = counter();
    assert!(
        shelf.frame(&source, seconds(1.0)).is_none(),
        "копии ещё нет"
    );
    put(&shelf, &source, 0, &[0.0, 4.0, 9.9], Some(10.3));
    let place = |at| {
        let frame = shelf.frame(&source, seconds(at)).unwrap();
        (frame.part, frame.from, frame.until)
    };
    let second = |at: f64| seconds(at);
    assert_eq!(place(5.0), (0, second(4.0), Some(second(9.9))));
    assert_eq!(place(9.95), (0, second(9.9), Some(second(10.3))));
    assert!(
        shelf.frame(&source, second(10.1)).is_none(),
        "второго куска ещё нет"
    );
    // Кадр, который виден на границе, есть в обоих кусках: клип бывает обрезан ровно по ней.
    put(&shelf, &source, 1, &[9.9, 10.3, 11.0], None);
    assert_eq!(place(10.1), (1, second(9.9), Some(second(10.3))));
    assert_eq!(place(12.0), (1, second(11.0), None));
    assert!(<ProxyScale as crate::copies::CopyLook>::PART > second(9.0));
}

#[test]
fn a_forbidden_file_is_shown_from_the_original_even_with_a_copy() {
    let folder = Folder::new("forbidden");
    let shelf = folder.shelf();
    put(&shelf, &counter(), 0, &[0.0], None);
    let strict = shelf.without(&[counter()]);
    assert!(strict.frame(&counter(), seconds(1.0)).is_none());
    assert!(shelf.frame(&counter(), seconds(1.0)).is_some());
    assert_ne!(strict, shelf, "проигрыватель заметит перемену");
    assert_eq!(strict.without(&[]), shelf);
}

#[test]
fn a_file_that_changed_gets_no_old_copy() {
    let folder = Folder::new("changed");
    let shelf = folder.shelf();
    let source = folder.0.join("clip.mp4");
    std::fs::copy(counter(), &source).unwrap();
    put(&shelf, &source, 0, &[0.0], None);
    assert!(shelf.frame(&source, seconds(1.0)).is_some());
    std::fs::copy(quadrants(), &source).unwrap();
    shelf.look_again();
    assert!(shelf.frame(&source, seconds(1.0)).is_none());
}

#[test]
fn a_spoiled_copy_gives_way_to_the_original() {
    let folder = Folder::new("spoiled");
    let shelf = folder.shelf();
    let source = counter();
    put(&shelf, &source, 0, &[0.0], None);
    let film = shelf.frame(&source, MediaTime::ZERO).unwrap().film;
    std::fs::write(&film, "не видео").unwrap();
    let timeline = montage(source.clone(), None);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    renderer.set_detail(Detail::Fast(Some(shelf.clone())));
    let frame = renderer
        .render(&timeline, seconds(0.51), timeline.canvas)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    assert!(!frame.is_rough);
    let gray = counter_gray(15).round() as u8;
    assert_color(read_pixels(&frame).at(0.5, 0.5), [gray; 3]);
    assert!(shelf.frame(&source, MediaTime::ZERO).is_none());
}

fn part(source: PathBuf) -> ProxyPart {
    ProxyPart {
        source,
        look: HALF,
        number: 0,
    }
}

/// Кадр по оригиналу и по копии: они обязаны совпасть.
fn compare(shelf: &ProxyShelf, timeline: &Timeline, at: f64) {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut shoot = |detail| {
        renderer.set_detail(detail);
        let frame = renderer.render(timeline, seconds(at), timeline.canvas);
        let frame = frame.unwrap();
        assert_eq!(frame.issues, vec![]);
        (frame.is_rough, read_pixels(&frame))
    };
    let (_, exact) = shoot(Detail::Exact);
    let (is_rough, light) = shoot(Detail::Fast(Some(shelf.clone())));
    assert!(is_rough, "кадр взят не из копии");
    for (x, y) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
        assert_color(light.at(x, y), exact.at(x, y));
    }
}

fn make(folder: &Folder, source: PathBuf, recipe: &FilmRecipe) -> ProxyShelf {
    let shelf = folder.shelf();
    let cancel = AtomicBool::new(false);
    let mut shares = Vec::new();
    let part = part(source);
    make_proxy(&gpu(), &shelf, &part, recipe, &cancel, &mut |share| {
        shares.push(share);
    })
    .unwrap();
    assert!(shelf.has(&part) && shares.is_sorted());
    shelf
}

#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn a_card_copy_shows_the_same_frames_and_colours() {
    let folder = Folder::new("card");
    let shelf = make(&folder, counter(), &FilmRecipe::default());
    for at in [0.01, 1.51, 5.95] {
        compare(&shelf, &montage(counter(), None), at);
    }
}

#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn a_copy_keeps_the_light_above_video_white() {
    // Самые яркие коды логарифмической записи лежат выше белого уровня видео.
    let bright = media(
        "proxy-bright.mp4",
        "-f lavfi -i color=black:s=640x360:r=30:d=1,format=yuv420p10le,\
geq=lum=if(lt(X\\,320)\\,if(lt(Y\\,180)\\,64\\,400)\\,if(lt(Y\\,180)\\,940\\,1015)):cb=512:cr=512 \
-c:v libx265 -x265-params lossless=1 -color_range tv -colorspace bt709 -tag:v hvc1",
    );
    let folder = Folder::new("bright");
    let shelf = make(&folder, bright.clone(), &FilmRecipe::default());
    compare(&shelf, &montage(bright, Some(color::Profile::SLog3)), 0.5);
}

fn on_processor(name: &str, options: &str, rate: FilmRate) -> FilmRecipe {
    FilmRecipe {
        coder: FilmCoder::Processor(name.to_owned()),
        rate,
        key_every: 1,
        options: options.to_owned(),
    }
}

#[test]
#[ignore = "рисует кадры в поверхности видеоблока: только отдельным процессом"]
fn any_ffmpeg_coder_can_write_a_copy() {
    let quality = FilmRate::Quality(FilmQuality::High);
    let recipes = [
        on_processor("dnxhd", "profile=dnxhr_hq:pix_fmt=yuv422p", quality),
        on_processor("mjpeg", "", quality),
        on_processor("libx264", "preset=veryfast", FilmRate::Megabits(20)),
        on_processor("cfhd", "", quality),
        on_processor("ffv1", "", quality),
        on_processor("utvideo", "pix_fmt=gbrp", quality),
    ];
    for (number, recipe) in recipes.into_iter().enumerate() {
        eprintln!("{:?}", recipe.coder);
        let folder = Folder::new(&format!("processor-{number}"));
        let shelf = make(&folder, quadrants(), &recipe);
        compare(&shelf, &montage(quadrants(), None), 1.0);
    }
}

/// То же, что на видеокарте, но без видеоблока: и ролик, и копию читает процессор. JPEG и SpeedHQ пишут в BT.601, остальное — в BT.709.
#[test]
fn a_copy_by_a_coder_of_the_processor_keeps_the_colours() {
    let quality = FilmRate::Quality(FilmQuality::High);
    let source = media(
        "quadrants-whole-colour.mp4",
        "-f lavfi -i color=red:s=640x360:r=30:d=1,\
drawbox=x=320:y=0:w=320:h=180:color=lime:t=fill,\
drawbox=x=0:y=180:w=320:h=180:color=blue:t=fill,\
drawbox=x=320:y=180:w=320:h=180:color=white:t=fill,\
scale=out_color_matrix=bt709:out_range=tv,format=yuv444p \
-c:v libx264 -crf 4 -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv",
    );
    let coders = [
        ("mjpeg", "pix_fmt=yuvj422p"),
        ("mjpeg", "pix_fmt=yuvj444p"),
        ("dnxhd", "profile=dnxhr_hq:pix_fmt=yuv422p"),
        ("speedhq", ""),
        // Его кадры лежат снизу вверх.
        ("amv", ""),
        ("cfhd", ""),
        ("ffv1", ""),
        ("utvideo", "pix_fmt=gbrp"),
    ];
    for (number, (name, options)) in coders.into_iter().enumerate() {
        eprintln!("{name} {options}");
        let recipe = on_processor(name, options, quality);
        let folder = Folder::new(&format!("plain-{number}"));
        let (shelf, part) = (folder.shelf(), part(source.clone()));
        let open = |path: &Path, size, _| -> Result<Box<dyn Film>, EngineError> {
            let film = FilmWriter::create_plain(gpu(), path, size, (name, &recipe))?;
            Ok(Box::new(film))
        };
        let cancel = AtomicBool::new(false);
        proxy_part(&gpu(), (&shelf, &part), &open, &cancel, &mut |_| {}).unwrap();
        compare(&shelf, &montage(source.clone(), None), 0.5);
    }
}

/// Прежние копии в MJPEG лежат в BT.709, хотя декодер называет их BT.601. Показывают их так, как записали.
#[test]
fn an_old_copy_is_not_read_by_the_tag_of_its_decoder() {
    let flat = |name: &str, color: &str, coded: &str| {
        media(
            name,
            &format!("-f lavfi -i color={color}:s=640x360:r=30:d=0.2,{coded}"),
        )
    };
    let source = flat(
        "flat-red.mkv",
        "0xFF0000",
        "scale=out_color_matrix=bt709:out_range=tv,format=yuv444p -c:v ffv1 -colorspace bt709 -color_range tv",
    );
    // Тот же красный, уложенный для копии: с запасом по краям.
    let film = flat(
        "flat-red-copy.avi",
        "0xEA1515",
        "scale=out_color_matrix=bt709:out_range=pc,format=yuvj422p -c:v mjpeg -q:v 2",
    );
    let folder = Folder::new("old-matrix");
    let shelf = folder.shelf();
    put_film(&shelf, &source, &film, 0, &[0.0], None);
    compare(&shelf, &montage(source, None), 0.1);
}

/// Матрица записана рядом с роликом. В описаниях, сделанных до этого, её нет, и такие копии лежат в BT.709: выбрасывать их не за что.
#[test]
fn an_old_description_of_a_copy_means_the_usual_matrix() {
    let about = crate::copies::About {
        original: crate::render::OriginalFrame::plain(),
        starts: vec![0],
        end: None,
        matrix: FilmMatrix::Bt601,
    };
    let mut written = serde_json::to_value(&about).unwrap();
    let read = |written: &serde_json::Value| -> crate::copies::About {
        serde_json::from_value(written.clone()).unwrap()
    };
    assert_eq!(read(&written), about);
    written.as_object_mut().unwrap().remove("matrix").unwrap();
    assert_eq!(read(&written).matrix, FilmMatrix::Bt709);
}

#[test]
fn a_wrong_coder_name_is_refused_and_leaves_nothing() {
    let folder = Folder::new("wrong");
    let shelf = folder.shelf();
    let recipe = on_processor("betamax", "", FilmRate::Quality(FilmQuality::High));
    let cancel = AtomicBool::new(false);
    let made = make_proxy(
        &gpu(),
        &shelf,
        &part(quadrants()),
        &recipe,
        &cancel,
        &mut |_| {},
    );
    assert!(made.is_err());
    let left = std::fs::read_dir(folder.0.join("proxies")).unwrap().count();
    assert_eq!(left, 0, "недописанного не остаётся");
    // Формат видеокарты описывается так же.
    assert_eq!(
        FilmRecipe::on_card(FilmFormat::Av1).coder,
        FilmCoder::Card(FilmFormat::Av1)
    );
}

#[test]
fn a_file_is_weighed_against_its_own_frame_rate() {
    let cancel = AtomicBool::new(false);
    let mut quiet = |_| ();
    let pace = file_pace(&gpu(), &counter(), MediaTime::ZERO, &cancel, &mut quiet).unwrap();
    let pace = pace.unwrap();
    let frame = pace.frame.as_secs_f64();
    assert!((frame - 1.0 / 30.0).abs() < 1e-3, "{frame}");
    assert!(!pace.takes.is_zero());
    // По одной картинке о темпе не судят.
    assert_eq!(
        file_pace(
            &gpu(),
            &solid("FF0000"),
            MediaTime::ZERO,
            &cancel,
            &mut quiet
        ),
        Ok(None)
    );
}

/// Замер задерживают на каждом кадре, как это делает показ. Стояние кадру не приписывают: иначе лёгкий файл показался бы тяжёлым и получил бы ненужную копию. А остановка
/// слышна сразу.
#[test]
fn a_weighed_file_does_not_answer_for_the_pauses() {
    const PAUSE: Duration = Duration::from_millis(40);
    let cancel = AtomicBool::new(false);
    let mut told = 0;
    let pace = file_pace(&gpu(), &counter(), MediaTime::ZERO, &cancel, &mut |_| {
        told += 1;
        std::thread::sleep(PAUSE);
    });
    let pace = pace.unwrap().unwrap();
    assert!(told > 10, "о ходе сказано {told} раз");
    assert!(pace.takes < PAUSE, "{pace:?}");
    let mut told = 0;
    let stopped = file_pace(&gpu(), &counter(), MediaTime::ZERO, &cancel, &mut |_| {
        told += 1;
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!((stopped, told), (Err(EngineError::Cancelled), 1));
}

/// Настоящий кусок посреди файла, у которого кадры не попадают на границу.
#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn a_part_in_the_middle_holds_the_frame_seen_at_its_start() {
    // Соседние кадры разной яркости: промах на один кадр сразу виден.
    let uneven = media(
        "proxy-uneven-steps.mp4",
        "-f lavfi -i color=black:s=320x180:r=24000/1001:d=12,format=yuv420p,\
geq=lum=30+mod(N*37\\,200):cb=128:cr=128 -c:v libx264 -qp 4 -g 12",
    );
    let folder = Folder::new("middle");
    let shelf = folder.shelf();
    let second = ProxyPart {
        number: 1,
        ..part(uneven.clone())
    };
    let cancel = AtomicBool::new(false);
    let recipe = FilmRecipe::default();
    make_proxy(&gpu(), &shelf, &second, &recipe, &cancel, &mut |_| {}).unwrap();
    let first = shelf.frame(&uneven, seconds(10.0)).unwrap();
    assert!(first.from < seconds(10.0) && first.until > Some(seconds(10.0)));
    let mut whole = montage(uneven, None);
    if let VisualContent::Media(segment) = &mut whole.visual_tracks[0].clips[0].content {
        segment.source_start = seconds(10.0);
    }
    for at in [0.0, 0.02, 1.0] {
        compare(&shelf, &whole, at);
    }
}
