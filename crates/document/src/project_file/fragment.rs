//! Скопированный кусок монтажа теми же записями, что и в проекте: буфер, который пережил закрытие программы или
//! пришёл командой со стороны.
use super::{
    effects::{Shelf, copies_of, copy_files_of},
    error::{LoadError, WriteError},
    luts::{lut_files_of, luts_of},
    music::{InstrumentFile, PatternFile, band_files, instruments_of, patterns_of},
    numbers::Number,
    read::{clip_of, transition_of},
    schema::{ClipFile, EffectCopyFile, FORMAT_VERSION, LutFile, TransitionFile},
    write::{clip_file, transition_file},
};
use crate::model::{
    band::Band,
    ids::TrackId,
    project::{ClipClipboard, restore::FragmentRestore},
    time::Time,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentFile {
    /// Версия формата проекта: записи клипов те же.
    version: u32,
    anchor_ticks: i64,
    clips: Vec<CopiedClipFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    transitions: Vec<TransitionFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    instruments: Vec<InstrumentFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    patterns: Vec<PatternFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    luts: Vec<LutFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    effects: Vec<EffectCopyFile>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CopiedClipFile {
    track: Number,
    /// Лежал на главной дорожке.
    from_main: bool,
    clip: ClipFile,
}

/// Записывает кусок целиком: с эффектами и таблицами цвета, на которые ссылаются его клипы.
pub fn encode_fragment(fragment: &ClipClipboard) -> Result<Vec<u8>, WriteError> {
    let clips = fragment.copied().map(|copied| CopiedClipFile {
        track: copied.track.into(),
        from_main: copied.from_main,
        clip: clip_file(copied.clip),
    });
    let (instruments, patterns) = band_files(fragment.band());
    let file = FragmentFile {
        version: FORMAT_VERSION,
        anchor_ticks: fragment.anchor().ticks(),
        clips: clips.collect(),
        transitions: fragment.transitions().iter().map(transition_file).collect(),
        instruments,
        patterns,
        luts: lut_files_of(fragment.effect_kinds()),
        effects: copy_files_of(fragment.effect_kinds()),
    };
    serde_json::to_vec(&file).map_err(|error| WriteError::NotSerializable {
        message: error.to_string(),
    })
}

pub fn decode_fragment(bytes: &[u8]) -> Result<ClipClipboard, LoadError> {
    let file: FragmentFile = serde_json::from_slice(bytes).map_err(super::read::malformed)?;
    if file.version == 0 || file.version > FORMAT_VERSION {
        return Err(LoadError::UnsupportedVersion {
            found: file.version,
            supported: FORMAT_VERSION,
        });
    }
    let shelf = Shelf {
        luts: luts_of(file.luts)?,
        copies: copies_of(file.effects),
    };
    let clips = file.clips.iter().map(|copied| {
        let clip = clip_of(&copied.clip, &shelf)?;
        Ok((TrackId::from(copied.track), copied.from_main, clip))
    });
    let clips = clips.collect::<Result<_, LoadError>>()?;
    let transitions = file.transitions.iter();
    let transitions = transitions.map(|transition| transition_of(transition, &shelf));
    let restored = ClipClipboard::restored(FragmentRestore {
        anchor: Time::from_ticks(file.anchor_ticks),
        clips,
        transitions: transitions.collect::<Result<_, _>>()?,
        band: Band::restored(
            instruments_of(&file.instruments)?,
            patterns_of(&file.patterns)?,
        ),
    });
    restored.map_err(LoadError::Restore)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::model::{
        creative::EffectKind,
        effects::BuiltInEffect,
        ids::ClipId,
        media::{MediaSourceSpec, MediaStreams},
        project::{ClipSpec, LinkPolicy, MediaPlace, NewTrackPlace, Project, Speed},
        time::TimeRange,
    };

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    /// Ролик со звуком и эффектом.
    fn filmed() -> (Project, ClipId) {
        let mut project = Project::new(Default::default());
        let streams = MediaStreams {
            video: true,
            audio: true,
        };
        let source = MediaSourceSpec::new("film", streams, seconds(60.0));
        let media = project.add_source(source).unwrap();
        let range = TimeRange::new(Time::ZERO, seconds(10.0)).unwrap();
        let spec = ClipSpec::media("film", media, range, Time::ZERO, Speed::NORMAL);
        let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
        let clip = project.insert_media(spec, place).unwrap().main.clip;
        let tint = EffectKind::from(BuiltInEffect::Tint);
        project.add_clip_effect(clip, tint).unwrap();
        (project, clip)
    }

    /// Кусок, который пережил запись, вставляется так же, как снятый только что.
    #[test]
    fn a_written_fragment_is_pasted_as_the_copied_one() {
        let (project, clip) = filmed();
        let copied = project.copy_clip_fragment(&[clip]).unwrap();
        let read = decode_fragment(&encode_fragment(&copied).unwrap()).unwrap();
        let paste = |fragment: &ClipClipboard| {
            let mut pasted = project.clone();
            let links = LinkPolicy::PreserveLinks;
            let clips = pasted.paste_clip_fragment(fragment, seconds(20.0), links);
            (pasted, clips.unwrap())
        };
        let (once, clips) = paste(&read);
        assert_eq!((&once, &clips), (&paste(&copied).0, &clips));
        let effects = clips.iter().map(|clip| once.clip(*clip).unwrap().effects());
        assert_eq!(effects.map(|own| own.instances().len()).sum::<usize>(), 1);
    }

    #[test]
    fn a_fragment_of_a_newer_program_is_refused() {
        let version = FORMAT_VERSION + 1;
        let newer = format!(r#"{{"version":{version},"anchor_ticks":0,"clips":[]}}"#);
        let refused = decode_fragment(newer.as_bytes());
        assert!(matches!(refused, Err(LoadError::UnsupportedVersion { .. })));
        assert!(matches!(
            decode_fragment(b"{"),
            Err(LoadError::Malformed { .. })
        ));
    }
}
