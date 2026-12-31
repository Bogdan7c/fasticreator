//! Путь цвета рассказывает рисовальщик, и рассказывает то, что сделал. Файлы декодирует процессор: проверки идут и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use std::path::PathBuf;

const HD: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

/// Файл без сжатия с потерями: `tags` — пометки цвета, как их зовёт фильтр `setparams`.
fn film(name: &str, size: &str, tags: &str) -> PathBuf {
    media(
        name,
        &format!(
            "-f lavfi -i color=0x804020:s={size}:r=30:d=1,format=yuv420p,setparams={tags} -c:v ffv1"
        ),
    )
}

fn shown(id: u64, file: PathBuf, effects: Vec<MaskedEffect>) -> VisualClip {
    let content = VisualContent::Media(segment(file, 0.0));
    let mut clip = clip(id, content, VisualStyle::default());
    clip.effects = Effects::Constant(effects);
    clip
}

fn own(origin: u64, effect: VideoEffect) -> MaskedEffect {
    MaskedEffect {
        effect,
        masks: Vec::new(),
        origin: Some(origin),
    }
}

fn path_at(tracks: Vec<Vec<VisualClip>>, size: PixelSize) -> Vec<ColourStage> {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let montage = timeline(tracks);
    let plain = renderer.render(&montage, seconds(0.5), size).unwrap();
    let (frame, path) = renderer
        .render_noting(&montage, seconds(0.5), size)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    let same = read_pixels(&plain).tight() == read_pixels(&frame).tight();
    assert!(same, "записи изменили картинку");
    assert!(renderer.passes.notes.is_none(), "записи остались включены");
    path.0
}

fn source_of(path: &[ColourStage]) -> (SourceColour, Development) {
    let mut sources = path.iter().filter_map(|stage| match stage.step {
        ColourStep::Developed {
            source,
            development,
        } => Some((source, development)),
        _ => None,
    });
    let found = sources.next().expect("проявки в пути нет");
    assert_eq!(sources.next(), None, "проявка одна");
    found
}

/// Что приняли и почему — для каждого свойства записи.
#[test]
fn every_property_of_a_file_says_where_it_came_from() {
    let read = |known: Known| (known.is, known.because);
    let of = |name, size, tags| {
        let clip = shown(1, film(name, size, tags), Vec::new());
        source_of(&path_at(vec![vec![clip]], HD)).0
    };
    // Без единой пометки остаются только голые точки, и то не во всяком файле: Matroska ставит свою.
    let untagged = |name, size: &str| {
        let arguments = format!(
            "-f rawvideo -pix_fmt yuv420p -video_size {size} -framerate 30 -t 1 -i /dev/zero -c:v ffv1"
        );
        let clip = shown(1, media(name, &arguments), Vec::new());
        source_of(&path_at(vec![vec![clip]], HD)).0
    };
    let small = untagged("untagged-small.avi", "640x360");
    assert_eq!(
        read(small.matrix),
        ("bt601", ColourGround::NoTagSmallTakenAsBt601)
    );
    assert_eq!(
        read(small.range),
        ("limited", ColourGround::NoTagTakenAsLimited)
    );
    assert_eq!(
        read(small.curve),
        ("rec709", ColourGround::NoTagTakenAsBt709)
    );
    assert_eq!(
        read(small.primaries),
        ("bt709", ColourGround::NoTagTakenAsBt709)
    );

    let large = untagged("untagged-large.avi", "1280x720");
    assert_eq!(
        read(large.matrix),
        ("bt709", ColourGround::NoTagTakenAsBt709)
    );

    let hdr = of(
        "set-pq.mkv",
        "640x360",
        "range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084",
    );
    assert_eq!(read(hdr.matrix), ("bt2020", ColourGround::FileTag));
    assert_eq!(read(hdr.range), ("limited", ColourGround::FileTag));
    assert_eq!(read(hdr.curve), ("pq", ColourGround::FileTag));
    assert_eq!(read(hdr.primaries), ("bt2020", ColourGround::FileTag));
    assert_eq!(hdr.tone, "hdr");

    let odd = of(
        "set-gamma28.mkv",
        "640x360",
        // Диапазон называют и кодеру: без этого ffmpeg сам переводит картинку в обычный.
        "range=pc:colorspace=bt709:color_primaries=bt470bg:color_trc=bt470bg -color_range pc",
    );
    assert_eq!(read(odd.range), ("full", ColourGround::FileTag));
    assert_eq!(
        read(odd.curve),
        ("rec709", ColourGround::TagUnknownTakenAsBt709)
    );
    assert_eq!(
        read(odd.primaries),
        ("bt709", ColourGround::TagUnknownTakenAsBt709)
    );

    let picture = source_of(&path_at(
        vec![vec![shown(1, solid("336699"), Vec::new())]],
        HD,
    ));
    assert_eq!(
        read(picture.0.matrix),
        ("rgb", ColourGround::NotNeeded),
        "у картинки переводить нечего"
    );
}

/// Профиль, назначенный материалу, важнее пометок файла, и это сказано.
#[test]
fn a_profile_of_the_shot_beats_the_tags() {
    let file = film("set-709.mkv", "640x360", "colorspace=bt709:color_trc=bt709");
    let mut clip = shown(1, file, Vec::new());
    if let VisualContent::Media(segment) = &mut clip.content {
        segment.profile = Some(color::Profile::SLog3);
    }
    let (source, development) = source_of(&path_at(vec![vec![clip]], HD));
    assert_eq!(source.curve.is, "s_log3");
    assert_eq!(source.curve.because, ColourGround::Profile);
    assert_eq!(source.primaries.is, "camera");
    assert_eq!(source.matrix.because, ColourGround::FileTag);
    assert_eq!(source.tone, "camera");
    assert_eq!(development, Development::RecordingDiffers);
}

/// Обычное видео один к одному идёт прямым путём, а уменьшенное — через свет.
#[test]
fn a_plain_film_goes_straight_until_it_is_resized() {
    let tagged = || film("set-709.mkv", "640x360", "colorspace=bt709:color_trc=bt709");
    let straight = path_at(vec![vec![shown(1, tagged(), Vec::new())]], HD);
    assert_eq!(source_of(&straight).1, Development::Straight);
    let steps: Vec<_> = straight.iter().map(|stage| &stage.step).collect();
    assert!(
        matches!(
            steps[..],
            [ColourStep::Developed { .. }, ColourStep::Laid { .. }]
        ),
        "переводить нечего: {steps:?}"
    );

    let small = PixelSize {
        width: 160,
        height: 90,
    };
    let resized = path_at(vec![vec![shown(1, tagged(), Vec::new())]], small);
    assert_eq!(source_of(&resized).1, Development::PictureIsResized);
    let last = &resized[resized.len() - 2].step;
    let to_canvas = ColourStep::Converted {
        from: ColourDomain::Light,
        to: ColourDomain::Screen,
        because: Conversion::CanvasNeeds,
    };
    assert_eq!(*last, to_canvas);
}

/// Правки стоят в пути по порядку, под своими номерами, а перевод назван там, где он нужен.
#[test]
fn effects_stand_in_order_with_the_conversions_they_ask_for() {
    let effects = vec![
        own(11, effect("correction", &[("exposure", 0.5)])),
        own(12, effect("gaussian_blur", &[("radius", 12.0)])),
        own(13, effect("monochrome", &[])),
    ];
    let file = film("set-709.mkv", "640x360", "colorspace=bt709:color_trc=bt709");
    let path = path_at(vec![vec![shown(7, file, effects)]], HD);
    assert!(path.iter().all(|stage| stage.clip == [7]));
    let mut order = Vec::new();
    let mut now = None;
    for stage in &path {
        match &stage.step {
            ColourStep::Worked {
                effect: Some(effect),
                takes,
                gives,
                ..
            } => {
                if order.last() != Some(effect) {
                    order.push(*effect);
                }
                assert!(now.is_none_or(|now| now == *takes), "{path:#?}");
                now = Some(*gives);
            }
            ColourStep::Converted { from, to, .. } => {
                assert!(now.is_none_or(|now| now == *from), "{path:#?}");
                now = Some(*to);
            }
            _ => {}
        }
    }
    assert_eq!(order, [11, 12, 13]);
    assert_eq!(
        now,
        Some(ColourDomain::Screen),
        "холст хранит сигнал экрана"
    );
    assert!(matches!(
        path.last().unwrap().step,
        ColourStep::Laid {
            blend: BlendMode::Normal
        }
    ));
}

/// То, что редактор рисует сам, проявки не проходит, а вложенный клип назван вместе с внешним.
#[test]
fn a_nested_clip_is_named_with_the_one_around_it() {
    let inner = timeline(vec![vec![shown(5, solid("336699"), Vec::new())]]);
    let content = VisualContent::Media(MediaSegment {
        material: Material::Montage(std::sync::Arc::new(inner)),
        ..segment(PathBuf::new(), 0.0)
    });
    let outer = clip(9, content, VisualStyle::default());
    let path = path_at(vec![vec![outer]], HD);
    let developed = path
        .iter()
        .find(|stage| matches!(stage.step, ColourStep::Developed { .. }));
    assert_eq!(developed.unwrap().clip, [9, 5]);
    let drawn = path
        .iter()
        .find(|stage| matches!(stage.step, ColourStep::Drawn { what: "montage" }));
    assert_eq!(drawn.unwrap().clip, [9]);
}

/// Слой коррекции правит готовый холст, и записан он под своим номером после клипа, который под ним.
#[test]
fn a_layer_above_works_on_the_canvas_under_its_own_name() {
    let mut layer = clip(8, VisualContent::Adjustment, VisualStyle::default());
    layer.effects = Effects::Constant(vec![own(21, effect("monochrome", &[]))]);
    let below = shown(1, solid("336699"), Vec::new());
    let path = path_at(vec![vec![below], vec![layer]], HD);
    let laid = path
        .iter()
        .position(|stage| matches!(stage.step, ColourStep::Laid { .. }))
        .unwrap();
    assert_eq!(path[laid].clip, [1]);
    let after = &path[laid + 1..];
    assert!(!after.is_empty() && after.iter().all(|stage| stage.clip == [8]));
    let works = after.iter().filter_map(|stage| match stage.step {
        ColourStep::Worked { effect, .. } => Some(effect),
        _ => None,
    });
    assert_eq!(works.collect::<Vec<_>>(), [Some(21)], "{after:#?}");
}

#[test]
fn a_file_is_written_in_plain_video_colours() {
    let written = WrittenColour::to_file();
    assert_eq!((written.matrix, written.range), ("bt709", "limited"));
}
