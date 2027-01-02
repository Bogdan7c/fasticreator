//! Монтаж «со всем сразу» для проверки «готовый файл = превью»: ролик с цветом, стабилизацией и маской, составной клип из
//! фигур, титр с движением, снег и звук с ключами громкости.
//!
//! Числа здесь — данные проверки, а не настройки: человек их не выбирает.

use document::{
    editor::EditorCommand,
    model::{
        creative::EffectKind,
        effects::BuiltInEffect,
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
        knowledge::Knowledge,
        mask::{MaskOwner, MaskShape, MaskTemplate},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{
            ClipSpec, LinkPolicy, MaskEdit, MediaPlace, NewTrackPlace, Project, Speed, TrackKind,
        },
        settings::{FrameSize, SettingsEdit},
        shape::{Shape, ShapeKind, ShapeKnob},
        simulation::ParticlePreset,
        steadiness::Steadiness,
        time::{Time, TimeRange},
    },
    project_file::{AtomicProjectWriter, save_document},
    test_support::{DirectEdits as _, Viewer},
};
use media_engine::test_support::media;
use property::Id;
use std::path::{Path, PathBuf};

/// Кадр проекта и видео: небольшой, чтобы программная карта и кодер справлялись быстро.
pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 360;
pub const FPS: u32 = 30;
/// Две секунды монтажа.
pub const FRAMES: u32 = 2 * FPS;
pub const RATE: u32 = 48_000;

/// Чем снят ролик монтажа.
#[derive(Clone, Copy)]
pub enum Footage {
    /// H.264, как с камеры: на настоящей карте его раскодирует видеоблок.
    Camera,
    /// Формат без потерь, который видеоблок не берёт: раскодирует процессор. Единственный путь там, где карты нет.
    ProcessorOnly,
}

/// Что в монтаже нарочно не так. Проверка обязана заметить каждую порчу, иначе она ничего не проверяет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    Intact,
    /// Пропала маска ролика.
    NoMask,
    /// Другой цвет: ролик засвечен сильнее.
    OtherColor,
    /// Звук в начале громче, чем задано ключом.
    LouderStart,
}

fn at(seconds: f64) -> Time {
    Time::try_from_secs_f64(seconds).unwrap()
}

/// Тряская камера над неподвижной тёплой фактурой: есть за что зацепиться стабилизации и есть что убирать.
fn video(footage: Footage) -> PathBuf {
    let scene = "-f lavfi -i color=gray:s=800x480:r=30:d=2,format=gray,noise=c0s=100:c0_seed=7,gblur=sigma=2.5,\
                 eq=contrast=2.5,format=gbrp,colorchannelmixer=rr=0.9:gg=0.65:bb=0.4 \
                 -vf crop=640:360:x=80+14*sin(n*1.9):y=60+10*cos(n*2.7),scale=out_color_matrix=bt709:out_range=tv,\
                 format=yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv";
    match footage {
        Footage::Camera => media("same-camera.mp4", &format!("{scene} -c:v libx264 -crf 8")),
        Footage::ProcessorOnly => media("same-camera.mkv", &format!("{scene} -c:v ffv1")),
    }
}

/// Скользящий тон: в нём нет двух одинаковых мест, поэтому сдвиг звука виден однозначно.
fn chirp() -> PathBuf {
    media(
        "same-chirp.wav",
        "-f lavfi -i aevalsrc=0.4*sin(2*PI*(200+150*t)*t):s=48000:d=2 -ac 2 -c:a pcm_s16le",
    )
}

fn shape(project: &mut Project, kind: ShapeKind, size: f32, place: [f32; 2]) -> ClipId {
    let track = project.add_track(TrackKind::Text, "Shape");
    let mut drawn = Shape::new(kind);
    drawn.set_constant(ShapeKnob::Width.id(), &size.into());
    drawn.set_constant(ShapeKnob::Height.id(), &size.into());
    let clip = ClipSpec::shape(drawn, whole());
    let clip = project.add_clip(track, clip).unwrap();
    let mut style = project.clip(clip).unwrap().style().clone();
    (style.pos_x, style.pos_y) = (place[0], place[1]);
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    clip
}

fn whole() -> TimeRange {
    TimeRange::new(Time::ZERO, at(2.0)).unwrap()
}

/// Ключи ручки стиля: момент в секундах и значение.
fn keys(project: &mut Project, clip: ClipId, knob: StyleParameter, keys: &[(f64, f32)]) {
    for (moment, value) in keys {
        let knob = KeyframeParameter::Style(knob);
        project
            .set_clip_keyframe(clip, knob, at(*moment), *value)
            .unwrap();
    }
}

/// Составной клип из двух фигур, который едет по нижней части кадра.
fn compound(project: &mut Project) {
    let round = shape(project, ShapeKind::Ellipse, 70.0, [-220.0, 110.0]);
    let square = shape(project, ShapeKind::Rectangle, 50.0, [-150.0, 110.0]);
    let folded = project
        .fold_into_compound(&[round, square], LinkPolicy::PreserveLinks)
        .unwrap();
    let picture = folded.clips[0];
    keys(
        project,
        picture,
        StyleParameter::PositionX,
        &[(0.0, 0.0), (2.0, 240.0)],
    );
}

/// Титр едет слева направо и въезжает движением из набора.
fn title(project: &mut Project) {
    let track = project.add_track(TrackKind::Text, "Title");
    let spec = ClipSpec::text("title", "PREVIEW = FILE", whole());
    let clip = project.add_clip(track, spec).unwrap();
    keys(
        project,
        clip,
        StyleParameter::PositionX,
        &[(0.0, -120.0), (2.0, 120.0)],
    );
    keys(
        project,
        clip,
        StyleParameter::PositionY,
        &[(0.0, -110.0), (2.0, -90.0)],
    );
}

fn snow(project: &mut Project) {
    let frame = project.settings().frame_size();
    let preset = ParticlePreset::find(Id::new("snow").unwrap()).unwrap();
    let track = project.add_track(TrackKind::Text, "Snow");
    let spec = ClipSpec::simulation(preset.name(), preset.simulation(frame), whole());
    project.add_clip(track, spec).unwrap();
}

/// Ролик под всей графикой: стабилизация, цветокоррекция и круглая маска. Отдаёт его клип.
fn filmed(project: &mut Project, footage: Footage, damage: Damage) -> ClipId {
    let file = video(footage);
    let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("camera", streams, at(2.0))
        .with_video_frame_size(size)
        .with_path(file.to_str().unwrap());
    let source = project.add_source(source).unwrap();
    let spec = ClipSpec::media_stream(
        "camera",
        source,
        MediaKind::Video,
        whole(),
        Time::ZERO,
        Speed::NORMAL,
    );
    let below = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let clip = project.insert_media(spec, below).unwrap().main.clip;
    let exposure = if damage == Damage::OtherColor {
        0.9
    } else {
        0.4
    };
    let correction = EffectKind::from(BuiltInEffect::Correction)
        .with_value(Id::new("exposure").unwrap(), &exposure.into())
        .unwrap();
    project.add_clip_effect(clip, correction).unwrap();
    if damage != Damage::NoMask {
        let frame = (WIDTH as f32 * 2.0, HEIGHT as f32 * 2.0);
        let template = MaskTemplate::centered(MaskShape::Ellipse, frame);
        let edit = MaskEdit::Add {
            owner: MaskOwner::Clip,
            template,
        };
        project.edit_clip_mask(clip, edit).unwrap();
    }
    clip
}

/// Звук с ключами громкости под всем монтажом.
fn sound(project: &mut Project, damage: Damage) {
    let file = chirp();
    let streams = MediaStreams::only(MediaKind::Audio);
    let source = MediaSourceSpec::new("chirp", streams, at(2.0)).with_path(file.to_str().unwrap());
    let source = project.add_source(source).unwrap();
    let spec = ClipSpec::media("chirp", source, whole(), Time::ZERO, Speed::NORMAL)
        .with_stream(MediaKind::Audio);
    let below = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    let clip = project.insert_media(spec, below).unwrap().main.clip;
    // Громкость клипа считается в процентах: тихое начало, полный голос на первой секунде и спад к концу.
    let first = if damage == Damage::LouderStart {
        60.0
    } else {
        20.0
    };
    let volume = [(0.0, first), (1.0, 100.0), (2.0, 40.0)];
    keys(project, clip, StyleParameter::Volume, &volume);
}

/// Собирает монтаж и кладёт его проектом в `folder`. Отдаёт путь проекта и клип ролика.
pub fn build(folder: &Path, footage: Footage, damage: Damage) -> (PathBuf, ClipId) {
    let mut project = Project::new(Default::default());
    let size = FrameSize::new(WIDTH, HEIGHT).unwrap();
    project
        .edit_settings(&[SettingsEdit::FrameSize(size)])
        .unwrap();
    compound(&mut project);
    snow(&mut project);
    title(&mut project);
    let filmed = filmed(&mut project, footage, damage);
    sound(&mut project, damage);
    // Тряску убирают командой редактора, той же, что и человек.
    let mut editor = Viewer::new(project);
    let steady = EditorCommand::SetClipSteadiness {
        clip: filmed,
        steadiness: Some(Steadiness::default()),
    };
    editor.apply(steady).unwrap();
    let path = folder.join(format!("{damage:?}.fcreator"));
    save_document(editor.document(), &path, &AtomicProjectWriter::new()).unwrap();
    (path, filmed)
}
