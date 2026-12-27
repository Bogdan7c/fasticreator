//! Форматы кадра в файле проекта и своё место клипов в них.
use super::{
    error::LoadError,
    keyframes::{path_file, repeat_file, style_animation_file, style_animation_of},
    leads::lead_file,
    read::style_of,
    schema::{
        FitFile, FormatFile, FrameSizeFile, OwnPlaceFile, PlacePartFile, RoomFile, SafeZoneFile,
    },
    text::finite,
    write::style_file,
};
use crate::model::{
    frame_place::{Fit, FramePlaces, OwnPlace, PlacePart, Placement},
    pivot::PivotSpot,
    project::{Clip, FrameFormat, SafeZone},
    settings::FrameSize,
    text::TextRoom,
};
use property::Id;

pub(super) const fn size_file(size: FrameSize) -> FrameSizeFile {
    FrameSizeFile {
        width: size.width(),
        height: size.height(),
    }
}

pub(super) fn size_of(file: &FrameSizeFile) -> Result<FrameSize, LoadError> {
    FrameSize::new(file.width, file.height).map_err(LoadError::Value)
}

pub(super) fn format_file(format: &FrameFormat) -> FormatFile {
    FormatFile {
        id: format.id().as_str().to_owned(),
        name: format.name().to_owned(),
        size: size_file(format.size()),
        zone: format.zone().map(zone_file),
    }
}

pub(super) fn format_of(file: &FormatFile) -> Result<FrameFormat, LoadError> {
    Ok(FrameFormat::restored(
        id_of(&file.id)?,
        file.name.clone(),
        size_of(&file.size)?,
        file.zone.as_ref().and_then(zone_of),
    ))
}

fn id_of(name: &str) -> Result<Id, LoadError> {
    Id::new(name).ok_or_else(|| LoadError::BrokenKnob {
        name: name.to_owned(),
    })
}

pub(super) fn zone_file(zone: &SafeZone) -> SafeZoneFile {
    SafeZoneFile {
        name: zone.name.clone(),
        left: zone.left,
        top: zone.top,
        right: zone.right,
        bottom: zone.bottom,
    }
}

/// Зона, которая не оставляет свободного места, не мешает открыть проект: её просто нет.
pub(super) fn zone_of(file: &SafeZoneFile) -> Option<SafeZone> {
    let zone = SafeZone {
        name: file.name.clone(),
        left: file.left,
        top: file.top,
        right: file.right,
        bottom: file.bottom,
    };
    Some(zone).filter(SafeZone::is_sound)
}

pub(super) fn places_file(clip: &Clip) -> Vec<OwnPlaceFile> {
    let places = clip.frames().iter();
    places
        .map(|(format, own)| {
            let place = own.place();
            let path = place.keyframes.path();
            OwnPlaceFile {
                format: format.as_str().to_owned(),
                fit: match own.fit {
                    Fit::Auto => FitFile::Auto,
                    Fit::Fill => FitFile::Fill,
                    Fit::Whole => FitFile::Whole,
                    Fit::Hold(spot) => FitFile::Hold { at: spot.sides() },
                },
                parts: own.parts().map(part_file).collect(),
                style: style_file(&place.style),
                animation: style_animation_file(&place.keyframes),
                path: path_file(path),
                path_repeat: repeat_file(path.track().repeat()),
                path_link: place.keyframes.place_lead().map(lead_file),
                hidden: !place.is_shown,
                room: place.room.map(|room| RoomFile {
                    longest: room.longest,
                    overflow: room.overflow.into(),
                    smallest: room.smallest,
                    most_lines: room.most_lines,
                    hold: room.hold.map(PivotSpot::sides),
                }),
            }
        })
        .collect()
}

pub(super) fn places_of(files: &[OwnPlaceFile]) -> Result<FramePlaces, LoadError> {
    let mut places = std::collections::BTreeMap::new();
    for file in files {
        let link = file.path_link.as_ref();
        let place = Placement {
            style: style_of(&file.style),
            keyframes: style_animation_of(&file.animation, &file.path, file.path_repeat, link)?,
            is_shown: !file.hidden,
            room: file.room.as_ref().map(room_of).transpose()?,
        };
        let fit = match file.fit {
            FitFile::Auto => Fit::Auto,
            FitFile::Fill => Fit::Fill,
            FitFile::Whole => Fit::Whole,
            // Незнакомая сторона не мешает открыть проект: клип встаёт, как обычно.
            FitFile::Hold { at } => PivotSpot::restored(at).map_or(Fit::Auto, Fit::Hold),
        };
        let parts = file.parts.iter().copied().map(part_of).collect();
        places.insert(id_of(&file.format)?, OwnPlace::restored(fit, parts, &place));
    }
    Ok(FramePlaces::restored(places))
}

fn room_of(file: &RoomFile) -> Result<TextRoom, LoadError> {
    Ok(TextRoom {
        longest: finite(file.longest)?,
        overflow: file.overflow.into(),
        smallest: finite(file.smallest)?,
        most_lines: finite(file.most_lines)?,
        hold: file.hold.and_then(PivotSpot::restored),
    })
}

const fn part_file(part: PlacePart) -> PlacePartFile {
    match part {
        PlacePart::Position => PlacePartFile::Position,
        PlacePart::Size => PlacePartFile::Size,
        PlacePart::Rotation => PlacePartFile::Rotation,
        PlacePart::Crop => PlacePartFile::Crop,
        PlacePart::Shown => PlacePartFile::Shown,
        PlacePart::Room => PlacePartFile::Room,
    }
}

const fn part_of(file: PlacePartFile) -> PlacePart {
    match file {
        PlacePartFile::Position => PlacePart::Position,
        PlacePartFile::Size => PlacePart::Size,
        PlacePartFile::Rotation => PlacePart::Rotation,
        PlacePartFile::Crop => PlacePart::Crop,
        PlacePartFile::Shown => PlacePart::Shown,
        PlacePartFile::Room => PlacePart::Room,
    }
}
