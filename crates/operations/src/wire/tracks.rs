//! Движения ручек одной части клипа: ключи, повтор и тот, кто ручку ведёт.
use super::{
    Around, Wire,
    ids::Key,
    keys::{KnobKey, Repeat, track_of},
    leads::Lead,
};
use crate::{fault::Fault, reasons};
use document::model::{
    keyframe::{KeyValue, Keyframe, KeyframeTrack, KnobKeyframes, ParameterTracks},
    lead::Lead as ModelLead,
};
use property::{Id, Knob};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Движение одной ручки: её ключи, повтор после последнего и тот, кто её ведёт.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KnobMotion {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KnobKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// Кто ведёт ручку. Во входе его не бывает: ведущего ставит `knob.lead`, и там же его проверяет документ.
    #[serde(skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub lead: Option<Lead>,
}

/// Движения ручек по именам.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(extend("x-refusals" = ["key.outside_clip", "key.place_taken", "knob.unknown", "knob.value_wrong", "time.negative"]))]
pub struct KnobTracks(pub BTreeMap<Key, KnobMotion>);

/// То же у ручек, где значение всегда число: титр, вид клипа, маска.
pub type NumberTracks = KnobTracks;

impl KnobTracks {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Сверяет имена ручек с описаниями.
    pub(super) fn check<'a>(
        &self,
        described: impl Fn(Id) -> Option<&'a Knob>,
    ) -> Result<(), Fault> {
        let mut names = self.0.keys();
        let stranger = names.find(|name| name.id().and_then(&described).is_none());
        stranger.map_or(Ok(()), |name| {
            let unknown = Fault::new(reasons::KNOB_UNKNOWN);
            Err(unknown.inside(&name.0).inside("animation"))
        })
    }

    /// Собирает дорожки. `parameter` переводит имя ручки, а значение каждого ключа обязано подойти её виду.
    pub(super) fn read_with<K, V>(
        self,
        parameter: impl Fn(&str) -> Result<K, Fault>,
        around: &Around<'_>,
    ) -> Result<ParameterTracks<K, V>, Fault>
    where
        K: Ord + Copy,
        V: KeyValue,
    {
        let mut tracks = Vec::new();
        for (name, motion) in self.0 {
            let inside = |fault: Fault| fault.inside(&name.0);
            let own = parameter(&name.0).map_err(inside)?;
            if !motion.keys.is_empty() {
                let track = track_of("keys", motion.keys, motion.repeat, around).map_err(inside)?;
                tracks.push((own, converted(&track).map_err(inside)?));
            }
        }
        Ok(ParameterTracks::from_tracks(tracks))
    }
}

/// Дорожка с тем видом значений, какой хранит владелец ручки.
fn converted<V: KeyValue>(
    track: &KeyframeTrack<property::KnobValue>,
) -> Result<KeyframeTrack<V>, Fault> {
    let wrong = || Fault::new(reasons::KNOB_VALUE_WRONG).inside("keys");
    let keys = track.keys().iter().map(|key| {
        Ok(Keyframe {
            at: key.at,
            value: V::from_knob(&key.value).ok_or_else(wrong)?,
            easing: key.easing,
        })
    });
    let keys = keys.collect::<Result<Vec<_>, Fault>>()?;
    let made = KeyframeTrack::from_keys(keys).map_err(crate::refusals::fault_of_keyframe)?;
    Ok(made.repeating(track.repeat()))
}

/// Движения ручек, которые хранит этот владелец.
pub(crate) fn tracks_of_numbers<K, V>(
    tracks: &ParameterTracks<K, V>,
    name: impl Fn(K) -> &'static str,
) -> KnobTracks
where
    K: Ord + Copy,
    V: KeyValue,
{
    tracks_of(tracks.iter(), tracks.leads(), name)
}

/// То же из отдельных дорожек и ведущих.
pub(crate) fn tracks_of<'a, K: Copy, V: KeyValue + 'a>(
    tracks: impl Iterator<Item = (K, &'a KeyframeTrack<V>)>,
    leads: impl Iterator<Item = (K, &'a ModelLead)>,
    name: impl Fn(K) -> &'static str,
) -> KnobTracks {
    let mut all: BTreeMap<Key, KnobMotion> = BTreeMap::new();
    for (parameter, track) in tracks {
        let keys = track.keys().iter().map(|key| {
            KnobKey::write(&Keyframe {
                at: key.at,
                value: key.value.as_knob(),
                easing: key.easing,
            })
        });
        let motion = all.entry(Key(name(parameter).to_owned())).or_default();
        motion.keys = keys.collect();
        motion.repeat = Wire::write(&track.repeat());
    }
    for (parameter, lead) in leads {
        let motion = all.entry(Key(name(parameter).to_owned())).or_default();
        motion.lead = Some(Lead::write(lead));
    }
    KnobTracks(all)
}

impl Wire for KnobTracks {
    type Model = KnobKeyframes;

    fn read(self, around: &Around<'_>) -> Result<KnobKeyframes, Fault> {
        let name = |name: &str| Id::new(name).ok_or_else(|| Fault::unreadable("key"));
        self.read_with(name, around)
    }

    fn write(model: &KnobKeyframes) -> Self {
        tracks_of_numbers(model, Id::as_str)
    }
}
