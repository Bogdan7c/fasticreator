//! Скопированный кусок монтажа теми же записями, что и в проекте: буфер, который пережил закрытие программы или
//! пришёл командой со стороны.
use super::{
    effects::{Shelf, copies_of, copy_files_of},
    error::{LoadError, WriteError},
    luts::{lut_files_of, luts_of},
    numbers::Number,
    read::{clip_of, transition_of},
    schema::{ClipFile, EffectCopyFile, FORMAT_VERSION, LutFile, TransitionFile},
    write::{clip_file, transition_file},
};
use crate::model::{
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
    let file = FragmentFile {
        version: FORMAT_VERSION,
        anchor_ticks: fragment.anchor().ticks(),
        clips: clips.collect(),
        transitions: fragment.transitions().iter().map(transition_file).collect(),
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
    });
    restored.map_err(LoadError::Restore)
}
