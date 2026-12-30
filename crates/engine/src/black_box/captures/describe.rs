//! Снимок словами и числами, по которым его прочтут без программы. Имён из проекта здесь нет: клип назван номером, а именем и
//! местом на таймлайне его зовёт окно, у которого проект перед глазами.
use super::desk::{Shown, Viewer};
use media_engine::{
    snaps::{Snap, SnapColour, SnapContent, SnapNumbers, SnapPixel, SnapPoint, SnapSide, Stretch},
    timeline::PixelSize,
};
use recorder::{
    CaptureColor, CaptureLayout, CaptureNote, CapturePixel, CapturePoint, Captured, DrawnFor,
    Reduction,
};
use std::sync::Arc;
use trace::{Id, Moment};

pub(super) const fn point_of(point: SnapPoint) -> CapturePoint {
    match point {
        SnapPoint::Source => CapturePoint::Source,
        SnapPoint::Clip => CapturePoint::Clip,
        SnapPoint::Mask => CapturePoint::Mask,
        SnapPoint::Matter => CapturePoint::Matter,
        SnapPoint::Frame => CapturePoint::Frame,
    }
}

/// Что снимать в кадре ради такой точки. У звука кадра нет.
pub(super) const fn snap_of(point: CapturePoint) -> Option<SnapPoint> {
    match point {
        CapturePoint::Source => Some(SnapPoint::Source),
        CapturePoint::Clip => Some(SnapPoint::Clip),
        CapturePoint::Mask => Some(SnapPoint::Mask),
        CapturePoint::Matter => Some(SnapPoint::Matter),
        CapturePoint::Frame => Some(SnapPoint::Frame),
        CapturePoint::Sound => None,
    }
}

pub(super) fn picture(shown: &Shown, snap: &Snap, content: Arc<[u8]>) -> Captured {
    let snaps = &shown.snaps;
    let drawn_for = match shown.viewer {
        Viewer::Window => None,
        Viewer::Client(asked) => Some(DrawnFor {
            client: asked.client.0,
            branch: asked.variant.0,
        }),
    };
    let (layout, reduced) = match snap.content {
        SnapContent::Picture {
            size,
            from,
            pixel,
            colour,
        } => (picture_of(size, pixel, colour), scaled(size, from)),
        SnapContent::Numbers {
            what,
            side,
            words,
            of,
        } => {
            let meaning = meaning_of(what, side);
            let cut = (words < of).then_some(Reduction::Cut { of_words: of });
            (CaptureLayout::Numbers { words, meaning }, cut)
        }
    };
    Captured {
        title: title_of(snap, drawn_for),
        note: CaptureNote {
            point: point_of(snap.point),
            clip: snap.clip.clone(),
            frame: snaps.frame.frame.map(|frame| Id::from(frame).to_string()),
            at_seconds: Some(snaps.at.as_secs_f64()),
            drawn_for,
            taken: shown.at,
            layout,
            reduced: reduced.into_iter().collect(),
        },
        content,
    }
}

/// Отрезок звука без разрывов. `missed` — сколько кусков лента пропустила за всё время.
pub(super) fn sound(heard: &Stretch, missed: u64, until: Moment) -> Captured {
    let channels = heard.format.channels.max(1);
    let samples = heard.samples.iter();
    let bytes: Vec<u8> = samples.flat_map(|sample| sample.to_le_bytes()).collect();
    let missed = (missed > 0).then_some(Reduction::MissedBlocks { blocks: missed });
    let frames = heard.samples.len() as u64 / u64::from(channels);
    let seconds = frames as f64 / f64::from(heard.format.sample_rate.max(1));
    Captured {
        title: format!("Sound sent to the sound card, {seconds:.1} s"),
        note: CaptureNote {
            point: CapturePoint::Sound,
            clip: Vec::new(),
            frame: None,
            at_seconds: None,
            drawn_for: None,
            taken: until,
            layout: CaptureLayout::Sound {
                sample_rate: heard.format.sample_rate,
                channels,
                frames,
            },
            reduced: missed.into_iter().collect(),
        },
        content: bytes.into(),
    }
}

fn title_of(snap: &Snap, drawn_for: Option<DrawnFor>) -> String {
    let clip = snap.clip.last().copied().unwrap_or_default();
    let title = match snap.point {
        SnapPoint::Source => format!("Clip {clip}, just decoded"),
        SnapPoint::Clip => format!("Clip {clip}, after its effects and color"),
        SnapPoint::Mask => format!("Mask of clip {clip}"),
        SnapPoint::Matter => format!("Physics of clip {clip}"),
        SnapPoint::Frame => "Finished frame".to_owned(),
    };
    match drawn_for {
        // Человек такого кадра не видел: он ушёл другой программе.
        Some(DrawnFor { client, branch }) => {
            format!("{title}, drawn for connection {client}, branch {branch}")
        }
        None => title,
    }
}

fn picture_of(size: PixelSize, pixel: SnapPixel, colour: SnapColour) -> CaptureLayout {
    let pixel = match pixel {
        SnapPixel::Rgba8 => CapturePixel::Rgba8,
        SnapPixel::Rgba16Float => CapturePixel::Rgba16Float,
        SnapPixel::R16Float => CapturePixel::R16Float,
    };
    let [stage, primaries, transfer] = match colour {
        // Основные цвета — `color::WORKING`.
        SnapColour::Light => ["scene", "bt709", "linear"],
        SnapColour::Screen => ["display", "bt709", "bt709"],
        SnapColour::Coverage => ["coverage", "none", "linear"],
    };
    CaptureLayout::Picture {
        width: size.width,
        height: size.height,
        pixel: pixel.name().to_owned(),
        color: CaptureColor {
            stage: stage.to_owned(),
            primaries: primaries.to_owned(),
            transfer: transfer.to_owned(),
        },
    }
}

fn scaled(size: PixelSize, from: PixelSize) -> Option<Reduction> {
    (size != from).then_some(Reduction::Scaled {
        from_width: from.width,
        from_height: from.height,
    })
}

fn meaning_of(what: SnapNumbers, side: SnapSide) -> String {
    let side = match side {
        SnapSide::Before => "The last computed step before the shown moment.",
        SnapSide::After => "The first computed step after the shown moment.",
    };
    match what {
        SnapNumbers::Grains { corner, sides } => format!(
            "One word is one grain: x in the low 16 bits, y in the high 16, as shares of the basin where 65534 is \
             1. All ones: there is no grain. The basin starts at {corner:?} from the middle of the frame and is \
             {sides:?} project points. {side}"
        ),
        SnapNumbers::Smoke { size } => format!(
            "One word is two neighbouring cells, 16 bits each: the square root of the density, 65535 is 1. The grid is \
             {}x{} cells, row by row. {side}",
            size[0], size[1]
        ),
        SnapNumbers::Flame { size } => format!(
            "One word is two neighbouring cells, 16 bits each: the low byte is the square root of the density, the \
             high byte is the square root of the heat, 255 is 1. The grid is {}x{} cells, row by row. {side}",
            size[0], size[1]
        ),
    }
}
