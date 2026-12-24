//! Плавные кадры доходят до экрана: предмет стоит там, где ему положено между кадрами файла, а склейки, повторы и
//! подрезка клипа ничего не портят.
#![allow(clippy::unwrap_used)]
use super::{
    make::{Film, paint_part},
    shelf::{About, Filled},
    smear::Smear,
    strip::{Spot, Strip},
    *,
};
use crate::{
    render::{FrameRenderer, OriginalFrame, PACKING, RenderPace},
    test_support::*,
    timeline::{
        FrameFill, MediaSegment, PixelSize, PlaybackSpeed, Timeline, VisualContent, VisualStyle,
    },
};
use neural::Neural;
use std::{
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

const SIZE: PixelSize = PixelSize {
    width: 320,
    height: 180,
};
/// На столько точек предмет уезжает за кадр файла.
const PACE: u32 = 10;

/// Узорный квадрат едет вправо по узорному фону. `place` — его место, выражение FFmpeg от номера кадра `N`.
fn gliding(name: &str, rate: u32, place: &str) -> PathBuf {
    let picture = format!(
        "if(between(X-({place})\\,20\\,67)*between(Y\\,60\\,107)\\,190+30*sin((X-({place}))/3)*cos(Y/4)\\,70+25*sin(X/7)*cos(Y/6))"
    );
    media(
        name,
        &format!(
            "-f lavfi -i color=black:s=320x180:r={rate}:d=2,format=yuv420p,geq=lum='{picture}':cb=128:cr=128 \
-c:v ffv1 -g 30 -color_range tv -colorspace bt709"
        ),
    )
}

/// Папка кеша. Удаляется вместе с проверкой.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("fasticut-smooth-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn shelf(&self) -> SmoothShelf {
        SmoothShelf::open(self.0.clone(), SmoothLook::default(), 0.5)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn smooth(file: PathBuf, start: f64, speed: (i64, i64), shelf: &SmoothShelf) -> MediaSegment {
    let mut source = segment(file, start);
    source.pace = PlaybackSpeed {
        numerator: speed.0,
        denominator: speed.1,
    }
    .into();
    source.frames = FrameFill::Smooth(shelf.clone());
    source
}

fn shown_by(source: MediaSegment) -> Timeline {
    let mut clip = clip(1, VisualContent::Media(source), VisualStyle::default());
    clip.range = range(0.0, 1.0);
    let mut timeline = timeline(vec![vec![clip]]);
    timeline.canvas = SIZE;
    timeline
}

/// Ролик, который пишет сама программа FFmpeg: видеоблок в общем процессе проверок трогать нельзя.
struct PlainFilm {
    path: PathBuf,
    size: PixelSize,
    points: Vec<u8>,
}

impl Film for PlainFilm {
    fn add(&mut self, picture: &gpu::Texture) -> crate::error::Result<()> {
        self.points
            .extend(gpu().read_texture(picture).unwrap().bytes);
        Ok(())
    }

    fn finish(self: Box<Self>) -> crate::error::Result<()> {
        let size = format!("{}x{}", self.size.width, self.size.height);
        let mut program = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgbaf16le",
            ])
            .args(["-s", &size, "-r", "30", "-i", "-"])
            .args([
                "-vf",
                "scale=out_color_matrix=bt709:out_range=tv,format=yuv444p10le",
            ])
            .args([
                "-c:v",
                "ffv1",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
                "-f",
                "nut",
            ])
            .arg(&self.path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        program
            .stdin
            .take()
            .unwrap()
            .write_all(&self.points)
            .unwrap();
        assert!(program.wait().unwrap().success());
        Ok(())
    }
}

fn plain_film(path: &Path, size: PixelSize) -> crate::error::Result<Box<dyn Film>> {
    Ok(Box::new(PlainFilm {
        path: path.to_owned(),
        size,
        points: Vec::new(),
    }))
}

/// Рисует всё, чего не хватает монтажу, и говорит, сколько кусков понадобилось.
fn make_all(shelf: &SmoothShelf, timeline: &Timeline) -> usize {
    let gpu = gpu();
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    let needs = timeline.frames_to_smooth(range(0.0, 1.0));
    let mut count = 0;
    while let Some(part) = shelf.lacking(&needs, MediaTime::ZERO, |_| false) {
        let cancel = AtomicBool::new(false);
        paint_part(
            &gpu,
            &neural,
            shelf,
            &part,
            &plain_film,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        count += 1;
        assert!(count < 20, "кусок записан, а его всё не хватает");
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

/// Насколько картинки похожи, в децибелах.
fn likeness(one: &Pixels, other: &Pixels) -> f64 {
    let (one, other) = (one.tight(), other.tight());
    let missed: f64 = one
        .iter()
        .zip(&other)
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum();
    10.0 * (255.0f64.powi(2) * one.len() as f64 / missed.max(1.0)).log10()
}

/// Главное обещание: на замедлении предмет едет, а не растворяется в одном месте и проявляется в другом. Правда
/// известна: тот же ролик, снятый вдвое чаще.
#[test]
fn a_slowed_clip_shows_what_a_faster_camera_would_have_seen() {
    let folder = Folder::new("slow");
    let shelf = folder.shelf();
    let file = gliding("glide-30.nut", 30, &format!("{PACE}*N"));
    let timeline = shown_by(smooth(file, 0.5, (1, 2), &shelf));
    let half = PACE / 2;
    let truth = gliding("glide-60.nut", 60, &format!("{half}*N"));
    let truth = shown_by(MediaSegment {
        pace: PlaybackSpeed {
            numerator: 1,
            denominator: 2,
        }
        .into(),
        ..segment(truth, 0.5)
    });
    let plain = likeness(&picture(&timeline, 7), &picture(&truth, 7));
    assert_eq!(make_all(&shelf, &timeline), 1);
    for index in [6, 7, 8, 9] {
        let drawn = likeness(&picture(&timeline, index), &picture(&truth, index));
        println!("кадр {index}: {drawn:.1} дБ, а смешение {plain:.1}");
        assert!(drawn > plain + 5.0, "{index}: {drawn:.1} против {plain:.1}");
    }
    // Назад предмет едет по тем же готовым кадрам.
    let back = Folder::new("back");
    let backward = shown_by(smooth(
        gliding("glide-30.nut", 30, &format!("{PACE}*N")),
        1.0,
        (-1, 2),
        &back.shelf(),
    ));
    let needs = backward.frames_to_smooth(range(0.0, 1.0));
    assert!(needs[0].frames[1].at < needs[0].frames[0].at);
}

/// Подрезка и разрез клипа ничего не обнуляют: готовое ищут по моменту файла.
#[test]
fn a_trimmed_clip_reuses_what_is_ready() {
    let folder = Folder::new("trim");
    let shelf = folder.shelf();
    let file = gliding("glide-30.nut", 30, &format!("{PACE}*N"));
    let whole = shown_by(smooth(file.clone(), 0.5, (1, 2), &shelf));
    make_all(&shelf, &whole);
    let need = &whole.frames_to_smooth(range(0.0, 1.0))[0];
    assert_eq!(shelf.share(need), 1.0);
    // Клип начался на шесть кадров монтажа позже.
    let trimmed = shown_by(smooth(file.clone(), 0.6, (1, 2), &shelf));
    let needs = trimmed.frames_to_smooth(range(0.0, 1.0));
    let part = shelf.lacking(&needs, MediaTime::ZERO, |_| false).unwrap();
    assert_eq!(part.frames.len(), 6, "не хватает только нового хвоста");
    // У другой скорости моменты свои.
    let slower = shown_by(smooth(file.clone(), 0.5, (1, 5), &shelf));
    let part = shelf.lacking(
        &slower.frames_to_smooth(range(0.0, 1.0)),
        MediaTime::ZERO,
        |_| false,
    );
    assert!(part.unwrap().frames.len() > 20);
    // О безнадёжном файле не просят.
    assert!(shelf.lacking(&needs, MediaTime::ZERO, |_| true).is_none());
    // Кеш почистили.
    std::fs::remove_dir_all(&folder.0).unwrap();
    std::fs::create_dir_all(&folder.0).unwrap();
    shelf.look_again();
    assert_eq!(shelf.share(need), 0.0);
}

/// Больше кадров, чем в файле, бывает и на обычной скорости: 60 из 30. Настоящие кадры остаются собой.
#[test]
fn a_faster_project_gets_the_missing_frames() {
    let folder = Folder::new("rate");
    let shelf = folder.shelf();
    let file = gliding("glide-30.nut", 30, &format!("{PACE}*N"));
    let mut timeline = shown_by(smooth(file, 0.5, (1, 1), &shelf));
    timeline.frame_rate.numerator = 60;
    let half = PACE / 2;
    let mut truth = shown_by(segment(
        gliding("glide-60.nut", 60, &format!("{half}*N")),
        0.5,
    ));
    truth.frame_rate.numerator = 60;
    make_all(&shelf, &timeline);
    for index in [10, 11, 12, 13] {
        let drawn = likeness(&picture(&timeline, index), &picture(&truth, index));
        println!("кадр {index}: {drawn:.1} дБ");
        assert!(drawn > 28.0, "{index}: {drawn:.1}");
    }
    // Без повторов: соседние кадры разные.
    let [own, next] = [10, 11].map(|index| picture(&timeline, index));
    assert!(likeness(&own, &next) < 27.0);
}

/// Склейка внутри файла: через неё не рисуют, кадр просто сменяется.
#[test]
fn nothing_is_drawn_across_a_cut() {
    let file = media(
        "smooth-cut.nut",
        "-f lavfi -i color=black:s=320x180:r=30:d=1,format=yuv420p,geq=lum='if(lt(N\\,15)\\,60+25*sin((X-3*N)/7)*cos(Y/6)\\,170+40*sin((X-3*N)/9)*cos(Y/11))':cb=128:cr=128 \
-c:v ffv1 -g 30 -color_range tv -colorspace bt709",
    );
    let look = SmoothLook::default();
    let is_real = |look: SmoothLook, frame: f64| {
        let at = seconds(frame / 30.0);
        let mut strip = Strip::open(&gpu(), &file, look, at, 3840).unwrap();
        match strip.spot(at, 1, 0.0).unwrap() {
            Spot::Real(from, _) => Some((from.as_secs_f64() * 30.0).round() as u32),
            Spot::Between(..) => None,
        }
    };
    assert_eq!(
        is_real(look, 14.5),
        Some(14),
        "до склейки стоит прежний план"
    );
    assert_eq!(is_real(look, 13.5), None);
    assert_eq!(is_real(look, 15.5), None);
    // Искать склейки можно и запретить.
    let trusting = SmoothLook {
        cut_jump: 0.0,
        ..look
    };
    assert_eq!(is_real(trusting, 14.5), None);
}

/// Повторённые кадры — не остановка: движение идёт от одного настоящего кадра к следующему настоящему.
#[test]
fn repeated_frames_are_skipped_but_a_real_stop_stays() {
    // Каждый кадр показан дважды, а с двадцатого всё стоит.
    let place = format!("{PACE}*floor(min(N\\,20)/2)");
    let file = gliding("glide-twice.nut", 30, &place);
    let share_at = |look: SmoothLook, frame: f64| {
        let at = seconds(frame / 30.0);
        let mut strip = Strip::open(&gpu(), &file, look, at, 3840).unwrap();
        match strip.spot(at, 1, 0.0).unwrap() {
            Spot::Real(from, _) => Err((from.as_secs_f64() * 30.0).round() as u32),
            Spot::Between(_, share) => Ok((share * 100.0).round() as u32),
        }
    };
    let look = SmoothLook::default();
    assert_eq!(share_at(look, 10.5), Ok(25));
    assert_eq!(
        share_at(look, 11.0),
        Ok(50),
        "на месте повтора предмет едет"
    );
    assert_eq!(share_at(look, 11.5), Ok(75));
    assert!(
        share_at(look, 32.5).is_err(),
        "остановка остаётся остановкой"
    );
    let trusting = SmoothLook { repeats: 0, ..look };
    assert_eq!(share_at(trusting, 10.5), Err(10));
    assert_eq!(share_at(trusting, 11.5), Ok(50));
}

/// Смаз складывается как свет: половина белого и половина чёрного светлее середины шкалы.
#[test]
fn a_smear_adds_up_as_light() {
    let gpu = gpu();
    let size = PixelSize {
        width: 16,
        height: 8,
    };
    let file = gliding("glide-30.nut", 30, &format!("{PACE}*N"));
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let frame = renderer.footage_frame(&file, MediaTime::ZERO).unwrap();
    let original = frame.original.unwrap();
    let flat = |level: f64| {
        let packed = level * PACKING.0 + PACKING.1;
        let bytes: Vec<u8> = (0..size.width * size.height)
            .flat_map(|_| [packed, packed, packed, 1.0])
            .flat_map(|number| ((number * 65535.0).round() as u16).to_le_bytes())
            .collect();
        let row = size.width as usize * 8;
        gpu.upload_texture(
            gpu::Purpose::Source,
            size.into(),
            gpu::Format::Rgba16,
            &bytes,
            row,
        )
        .unwrap()
    };
    let mut smear = Smear::new(&gpu, size, original).unwrap();
    let mixed = smear.mix(&[flat(0.0), flat(1.0)], &[]).unwrap();
    let bytes = gpu.read_texture(&mixed).unwrap().bytes;
    let level = f64::from(half(bytes[0], bytes[1]));
    let expected = 0.5f64.powf(1.0 / color::SCREEN_GAMMA) * PACKING.0 + PACKING.1;
    assert!((level - expected).abs() < 0.01, "{level} вместо {expected}");
}

/// Число половинной точности между нулём и единицей.
fn half(low: u8, high: u8) -> f32 {
    let bits = u16::from_le_bytes([low, high]);
    let power = i32::from(bits >> 10 & 31) - 15;
    (1.0 + f32::from(bits & 1023) / 1024.0) * 2.0f32.powi(power)
}

/// Ускоренный клип смазан движением, а клип со стабилизацией складывают по-старому: каждый кадр выправлен
/// по-своему.
#[test]
fn a_fast_clip_is_smeared_along_its_way() {
    let folder = Folder::new("fast");
    let shelf = folder.shelf();
    let file = gliding("glide-slowly.nut", 30, "4*N");
    let timeline = shown_by(smooth(file, 0.0, (2, 1), &shelf));
    let needs = timeline.frames_to_smooth(range(0.0, 1.0));
    assert!(needs[0].frames.iter().all(|wanted| wanted.is_smeared()));
    make_all(&shelf, &timeline);
    let shown = picture(&timeline, 5);
    // За кадр монтажа квадрат проходит восемь точек, затвор видит половину: край размазан на четыре точки.
    let row = |x: f64| f64::from(shown.at((x + 0.5) / 320.0, 0.5)[0]);
    let left = 20.0 + 4.0 * 10.0;
    let (before, inside, after) = (row(left - 4.0), row(left + 1.5), row(left + 8.0));
    println!("до края {before}, на краю {inside}, внутри {after}");
    assert!(before + 25.0 < inside && inside + 15.0 < after);

    let mut steadied = timeline.clone();
    let clip = &mut steadied.visual_tracks[0].clips[0];
    clip.steady = Some(std::sync::Arc::new(crate::steady::Steadied::shifted(
        [0.0; 2], 1.0, None,
    )));
    assert!(steadied.frames_to_smooth(range(0.0, 1.0)).is_empty());
}

/// Смазанный кадр стоит нескольких: кусок из них короче, иначе прерванная работа теряет минуты.
#[test]
fn a_part_is_measured_by_the_work_and_not_by_the_frames() {
    let folder = Folder::new("parts");
    let shelf = folder.shelf();
    let file = gliding("glide-30.nut", 30, &format!("{PACE}*N"));
    let fast = shown_by(smooth(file.clone(), 0.5, (2, 1), &shelf));
    let needs = fast.frames_to_smooth(range(0.0, 1.0));
    let samples = shelf.look().samples as usize;
    let part = shelf.lacking(&needs, MediaTime::ZERO, |_| false).unwrap();
    assert!(part.frames.iter().all(|wanted| wanted.is_smeared()));
    assert_eq!(part.frames.len(), needs[0].frames.len().min(90 / samples));
}

/// Испорченный ролик не ломает показ: на месте его кадров видно смешение, а кусок сделают заново.
#[test]
fn a_broken_film_is_forgotten_and_made_again() {
    let folder = Folder::new("broken");
    let shelf = folder.shelf();
    let file = gliding("glide-30.nut", 30, &format!("{PACE}*N"));
    let timeline = shown_by(smooth(file.clone(), 0.5, (1, 2), &shelf));
    let needs = timeline.frames_to_smooth(range(0.0, 1.0));
    let part = shelf.lacking(&needs, MediaTime::ZERO, |_| false).unwrap();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let original = renderer.footage_frame(&file, MediaTime::ZERO).unwrap();
    put_broken(&folder, &shelf, &part, original.original.unwrap());
    assert_eq!(shelf.share(&needs[0]), 1.0);
    let edition = shelf.edition();
    picture(&timeline, 7);
    assert_eq!(shelf.share(&needs[0]), 0.0);
    assert!(shelf.edition() > edition);
}

fn put_broken(folder: &Folder, shelf: &SmoothShelf, part: &SmoothPart, original: OriginalFrame) {
    let unfinished = folder.0.join("x.part");
    std::fs::create_dir_all(&unfinished).unwrap();
    std::fs::write(unfinished.join("film"), "это не видео").unwrap();
    std::fs::create_dir_all(shelf.home_of(part).unwrap().parent().unwrap()).unwrap();
    let numbered = part.frames.iter().zip(0..);
    let about = About {
        original,
        frames: numbered
            .map(|(wanted, place)| (*wanted, Filled::Drawn(place)))
            .collect(),
    };
    shelf.put(part, &about, &unfinished).unwrap();
}

#[test]
fn silly_numbers_are_limited() {
    let look = SmoothLook {
        longest: 0,
        samples: 900,
        cut_jump: f32::NAN,
        repeats: 900,
    }
    .limited();
    assert_eq!(look.longest, LEAST_LOOK);
    assert_eq!((look.samples, look.repeats), (MOST_SAMPLES, MOST_REPEATS));
    assert_eq!(look.cut_jump, SmoothLook::default().cut_jump);
    let shelf = SmoothShelf::open(Path::new("/нет").into(), look, f32::NAN);
    assert_eq!(shelf.shutter(), 0.0);
}

/// Живые ролики: `FASTICUT_STRIP` — «файл секунд». Печатает, где найдены склейки и повторы.
#[test]
#[ignore = "нужно видео"]
fn cuts_and_repeats_of_a_real_file() {
    let order = std::env::var("FASTICUT_STRIP").unwrap();
    let (file, length) = order.rsplit_once(' ').unwrap();
    let file = Path::new(file);
    let end = seconds(length.parse().unwrap());
    let mut strip =
        Strip::open(&gpu(), file, SmoothLook::default(), MediaTime::ZERO, 1920).unwrap();
    let mut at = MediaTime::ZERO;
    let (mut count, mut held) = (0, Vec::new());
    while at < end {
        // Середина между кадрами: если рисовать нечего, на ней стоит настоящий.
        let step = strip.spacing().max(1);
        let middle = at.saturating_add(MediaTime::from_ticks(step / 2));
        if let Spot::Real(from, _) = strip.spot(middle, 1, 0.0).unwrap() {
            held.push((from.as_secs_f64() * 100.0).round() / 100.0);
        }
        count += 1;
        at = at.saturating_add(MediaTime::from_ticks(step));
    }
    println!(
        "{}: промежутков {count}, не рисуется {}: {held:?}",
        file.display(),
        held.len()
    );
}
