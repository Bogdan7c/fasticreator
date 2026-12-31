#![allow(clippy::unwrap_used)]
//! Накидка испортилась на диске, или её нет вовсе. То, что должно пройти перед клипом, не должно ни пропасть из готового файла, ни молча пропасть с экрана.
use super::{
    CELLS, OpenVeil, POINTS, cover_up,
    flat::Gains,
    optics::Filming,
    shelf::{Weaver, path_of},
    tests::{Folder, make},
};
use crate::{
    error::{EngineError, Result},
    export::{
        Container, ExportSettings, IfTaken, Publishing, SoundTrack, VideoCodec,
        stand::export_seen_by,
    },
    render::{FrameRenderer, LayerIssue, RenderPace},
    stacks::{FramePrint, Lack},
    test_support::*,
    time::{MediaRange, MediaTime},
    timeline::*,
};
use projection::Quad;
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};

const FRAMES: u32 = 6;

fn moment(frame: u32) -> MediaTime {
    seconds(f64::from(frame) / 30.0)
}

/// Накидка на неподвижную поверхность во весь кадр. Файл без видеоблока: такой читает и процессор.
fn veil(folder: &Folder) -> Arc<Veil> {
    let source = media(
        "veil-white.mkv",
        "-f lavfi -i color=white:s=640x360:r=30:d=1 -c:v ffv1",
    );
    let frames = (0..FRAMES).map(|frame| VeilFrame {
        from: moment(frame),
        surface: Quad::upright([0.0, 0.0], [1.0, 0.5625]),
        is_sure: true,
    });
    Arc::new(Veil {
        source,
        profile: None,
        frames: frames.collect(),
        shelf: folder.shelf(),
    })
}

/// Пишет накидку, как будто её посчитали: что закрыто на каждом кадре, решает `cover`. Пусто — поверхность не распрямить.
fn lay(veil: &Veil, cover: impl Fn(u32) -> Vec<u8>) {
    let mut weaver = Weaver::default();
    (0..FRAMES).for_each(|frame| weaver.add(moment(frame), &cover(frame)));
    let filming = Filming {
        shutter: 0.0,
        softness: vec![0.0; FRAMES as usize],
    };
    let gains: Vec<Gains> = vec![vec![[1.0; 3]; CELLS * CELLS]; FRAMES as usize];
    weaver
        .write(&path_of(veil).unwrap(), &filming, &gains)
        .unwrap();
}

fn all_covered(_: u32) -> Vec<u8> {
    vec![255; POINTS]
}

/// Белый клип лежит на поверхности под накидкой.
fn montage(veil: &Arc<Veil>) -> Timeline {
    let size = [640.0, 360.0];
    let style = VisualStyle {
        veil: Some(VeilSight {
            moment: MediaTime::ZERO,
            on_frame: Quad::upright([0.0, 0.0], size),
            hides: true,
            settles: false,
        }),
        ..VisualStyle::default()
    };
    let content = VisualContent::Media(segment(veil.source.clone(), 0.0));
    let mut shown = clip(1, content, style);
    shown.veil = Some(veil.clone());
    timeline(vec![vec![shown]])
}

/// Чем кончился экспорт и на каких кадрах клип закрыт: он белый, а закрытый — чёрный.
fn exported(montage: &Timeline, target: &Path) -> (Result<()>, Vec<bool>) {
    let settings = ExportSettings {
        path: target.to_owned(),
        publishing: Publishing {
            if_taken: IfTaken::Refuse,
            folder: None,
        },
        range: MediaRange::new(MediaTime::ZERO, moment(FRAMES)),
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
    let mut covered = Vec::new();
    let outcome = export_seen_by(&gpu(), montage, &settings, |frame| {
        covered.push(read_pixels(frame).at(0.5, 0.5)[1] < 40);
    });
    (outcome, covered)
}

/// Файл короче, чем записали, или в нём другой байт — это порча, а не открытая поверхность. На показе её пересчитают, а готовый файл с нею не выйдет.
#[test]
fn a_damaged_veil_never_opens_the_surface_silently() {
    let folder = Folder::new("damaged");
    let veil = veil(&folder);
    lay(&veil, all_covered);
    let path = path_of(&veil).unwrap();
    let whole = fs::read(&path).unwrap();
    let montage = montage(&veil);
    let target = folder.file("film.mp4");
    let covered = (Ok(()), vec![true; FRAMES as usize]);
    assert_eq!(exported(&montage, &target), covered);
    fs::remove_file(&target).unwrap();

    let damaged = || Err(EngineError::FilmDamaged(path.clone()));
    let mut spoiled = vec![whole[..whole.len() - 2].to_vec(), whole[..40].to_vec()];
    // Мягкость кадра, свет и сами точки.
    for place in [30, 300, whole.len() - 7] {
        let mut other = whole.clone();
        other[place] ^= 1;
        spoiled.push(other);
    }
    for bytes in spoiled {
        fs::write(&path, bytes).unwrap();
        assert_eq!(OpenVeil::open(&veil).map(|_| ()), damaged());
        assert!(!path.exists(), "испорченную убирают: место займёт новая");
    }

    // Прежнюю убрали, а новой ещё нет: последнее слово у рисования.
    let (outcome, _) = exported(&montage, &target);
    assert_eq!(outcome, Err(EngineError::NotCovered { clip: 1 }));
    assert!(!target.exists());

    fs::write(&path, &whole[..whole.len() - 2]).unwrap();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let shown = renderer.render(&montage, MediaTime::ZERO, CANVAS).unwrap();
    let trouble = LayerIssue {
        clip: 1,
        error: EngineError::FilmDamaged(path),
    };
    assert_eq!(shown.issues, vec![trouble]);
    assert_eq!(shown.lacking, BTreeSet::from([Lack::Cover]));
}

/// На кадре, где поверхность не распрямить, не закрыто ничего: точки следующего кадра сюда не попадают.
#[test]
fn a_frame_without_a_surface_does_not_borrow_the_next_one() {
    let folder = Folder::new("unflat");
    let veil = veil(&folder);
    lay(&veil, |frame| {
        if frame == 0 {
            Vec::new()
        } else {
            all_covered(frame)
        }
    });
    let open = OpenVeil::open(&veil).unwrap().unwrap();
    assert_eq!(open.cover(0), None);
    assert_eq!(open.cover(1), Some(all_covered(1)));
}

/// Узнать закрытое здесь не по чему: клип не закрыт ничем и в окне, и в файле, и ждать накидку никому не надо. Второй раз ролик ради этого не смотрят.
#[test]
fn a_surface_nobody_can_read_is_settled_once() {
    let folder = Folder::new("hopeless");
    let mut veil = Veil::clone(&veil(&folder));
    let frames = veil.frames.iter().copied();
    veil.frames = frames
        .map(|frame| VeilFrame {
            is_sure: false,
            ..frame
        })
        .collect();
    let veil = Arc::new(veil);
    let montage = montage(&veil);
    let waiting = BTreeSet::from([Lack::Cover]);
    assert_eq!(
        FramePrint::of(&montage, MediaTime::ZERO).lacking,
        waiting,
        "ещё не смотрели"
    );
    assert_eq!(make(&veil), Ok(()), "файл из-за этого не отменяют");
    let told = cover_up(&gpu(), &veil, u64::MAX, &mut |_| panic!("считают заново"));
    assert_eq!(told, Err(EngineError::NothingToTrack));
    assert_eq!(
        FramePrint::of(&montage, MediaTime::ZERO).lacking,
        BTreeSet::new()
    );
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let shown = renderer.render(&montage, MediaTime::ZERO, CANVAS).unwrap();
    assert_eq!((shown.lacking, shown.issues), (BTreeSet::new(), vec![]));
    let open = (Ok(()), vec![false; FRAMES as usize]);
    assert_eq!(exported(&montage, &folder.file("film.mp4")), open);
}
