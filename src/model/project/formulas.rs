//! Формулы на ручках: проверка, имена ссылок, запекание в ключи и возврат.
//!
//! Искать ведущие ручки, следить за кругами и разрезами формуле не приходится: этим занимаются связи
//! ([`super::leads`]), а формула — одна из них.
use super::{Clip, ClipOpError, Project, leads::with_knobs_mut};
use crate::model::{
    ids::ClipId,
    keyframe::{Keyframe, KeyframeParameter, KeyframeTrack, MotionPath, TrackRef},
    lead::{FormulaLink, KeptKeys, KeptMotion, KnobAddress, Lead, LeadFormula, kind_of},
};
use property::KnobValue;

/// Формула, которая помнит себя, но ручку не ведёт.
pub(super) fn asleep(formula: LeadFormula) -> Lead {
    let mut lead = Lead::by_formula(formula);
    lead.is_on = false;
    lead
}

impl Clip {
    /// Своё движение ручки: ключи и значение без них.
    pub(super) fn kept_motion(&self, parameter: KeyframeParameter) -> Option<KeptMotion> {
        let mut alone = self.clone();
        alone.set_lead(parameter, None).ok()?;
        let keys = match alone.keyframe_track(parameter) {
            Some(TrackRef::Path(track)) => KeptKeys::Path(track.clone()),
            Some(TrackRef::Knob(track)) => KeptKeys::Knob(track.clone()),
            Some(TrackRef::Numbers(track)) => KeptKeys::Knob(converted(track, KnobValue::from)),
            None => KeptKeys::Knob(KeyframeTrack::default()),
        };
        // Без ключей ручка показывает то, что под ними.
        alone.drop_keys(parameter);
        Some(KeptMotion {
            own: alone.parameter_at(parameter, alone.start())?,
            keys,
        })
    }

    fn drop_keys(&mut self, parameter: KeyframeParameter) {
        if parameter == KeyframeParameter::Position {
            *self.keyframes.path_mut() = MotionPath::new(KeyframeTrack::default());
            return;
        }
        with_knobs_mut!(self, parameter, (knobs, key) => {
            knobs.replace(key, KeyframeTrack::default())
        });
    }

    fn put_motion(&mut self, parameter: KeyframeParameter, kept: &KeptMotion) {
        self.set_constant(parameter, &kept.own);
        match (&kept.keys, parameter) {
            (KeptKeys::Path(track), _) => {
                *self.keyframes.path_mut() = MotionPath::new(track.clone());
            }
            (KeptKeys::Knob(_), KeyframeParameter::Position) => self.drop_keys(parameter),
            (KeptKeys::Knob(track), _) => {
                with_knobs_mut!(self, parameter, (knobs, key) => {
                    // Вид значений у ручки не меняется, поэтому переводятся все ключи.
                    knobs.replace(key, track.of_kind())
                });
            }
        }
    }

    /// Включённая формула снова ведёт ручку: вместо запечённых ключей возвращается то, что под ней было.
    pub(super) fn awake(&mut self, parameter: KeyframeParameter, lead: Lead) -> Lead {
        let sleeping = lead.formula().filter(|_| lead.is_on);
        let Some(formula) = sleeping.filter(|formula| formula.before().is_some()) else {
            return lead;
        };
        if let Some(before) = formula.before() {
            self.put_motion(parameter, before);
        }
        Lead::by_formula(formula.clone().with_before(None))
    }
}

fn converted<V, W>(track: &KeyframeTrack<V>, value: impl Fn(V) -> W) -> KeyframeTrack<W>
where
    V: crate::model::keyframe::KeyValue,
    W: crate::model::keyframe::KeyValue,
{
    let keys = track.keys().iter().map(|key| Keyframe {
        at: key.at,
        value: value(key.value.clone()),
        easing: key.easing,
    });
    // Времена взяты с готовой дорожки: они уже по порядку и не повторяются.
    let mut same = KeyframeTrack::from_keys(keys.collect()).unwrap_or_default();
    same.set_repeat(track.repeat());
    same
}

impl KeyframeTrack<KnobValue> {
    /// Те же ключи значениями того вида, какого ждёт дорожка ручки.
    fn of_kind<V: crate::model::keyframe::KeyValue>(&self) -> KeyframeTrack<V> {
        let fits = |key: &&Keyframe<KnobValue>| V::from_knob(&key.value).is_some();
        let keys = self.keys().iter().filter(fits);
        let keys = keys.filter_map(|key| {
            Some(Keyframe {
                at: key.at,
                value: V::from_knob(&key.value)?,
                easing: key.easing,
            })
        });
        let mut same = KeyframeTrack::from_keys(keys.collect()).unwrap_or_default();
        same.set_repeat(self.repeat());
        same
    }
}

impl Project {
    /// Годится ли формула этой ручке: текст понятен, вид значения тот, ссылки живы и круга не выйдет.
    pub(super) fn check_formula(
        &self,
        formula: &LeadFormula,
        clip: ClipId,
        parameter: KeyframeParameter,
    ) -> Result<(), ClipOpError> {
        let reader = KnobAddress {
            clip,
            knob: parameter,
        };
        let gives = self
            .clip(clip)
            .and_then(|clip| clip.parameter_at(parameter, clip.start()));
        let fits = gives.as_ref().and_then(kind_of) == Some(formula.gives());
        let is_alive = |link: &FormulaLink| {
            let mut pieces = link.pieces.iter();
            !link.pieces.is_empty() && pieces.all(|piece| self.can_feed(*piece, reader))
        };
        if formula.is_right() && fits && formula.links().iter().all(is_alive) {
            Ok(())
        } else {
            Err(ClipOpError::FormulaRejected)
        }
    }

    /// Новая формула для ручки. Пока её не правили, картинка прежняя.
    pub fn usual_formula(&self, reader: KnobAddress) -> Option<LeadFormula> {
        let clip = self.clip(reader.clip)?;
        if !clip.takes_lead(reader.knob) {
            return None;
        }
        let gives = kind_of(&clip.parameter_at(reader.knob, clip.start())?)?;
        let seed = seed_of(reader);
        Some(LeadFormula::new(
            "value".to_owned(),
            seed,
            gives,
            Vec::new(),
        ))
    }

    /// Ссылка на ручку `source` под именем, которого в формуле ещё нет.
    pub fn formula_link(&self, source: KnobAddress, known: &[FormulaLink]) -> Option<FormulaLink> {
        if let Some(same) = known.iter().find(|link| link.pieces.contains(&source)) {
            return Some(same.clone());
        }
        let clip = self.clip(source.clip)?;
        let kind = kind_of(&clip.parameter_at(source.knob, clip.start())?)?;
        let plain = plain_name(&clip.parameter_label(source.knob)?);
        let is_free = |name: &String| known.iter().all(|link| link.name != *name);
        let numbered = (2..).map(|number| format!("{plain}{number}"));
        let mut names = std::iter::once(plain.clone()).chain(numbered);
        Some(FormulaLink {
            name: names.find(is_free)?,
            kind,
            pieces: vec![source],
        })
    }
}

/// Имя ручки одним словом с большой буквы: «Corner radius» — `CornerRadius`. Слова самого языка пишутся с
/// маленькой, поэтому с ними такое имя не спутать.
fn plain_name(label: &str) -> String {
    let words = label.split(|letter: char| !letter.is_alphanumeric());
    let capital = |word: &str| {
        let mut letters = word.chars();
        let first = letters.next().map(|letter| letter.to_uppercase());
        first
            .into_iter()
            .flatten()
            .chain(letters)
            .collect::<String>()
    };
    let name: String = words.map(capital).collect();
    if name.starts_with(char::is_alphabetic) {
        name
    } else {
        format!("Control{name}")
    }
}

/// Зерно случайного: у каждой ручки своё, а у этой — всегда одно. В документ пишется само число.
fn seed_of(reader: KnobAddress) -> u32 {
    /// Целые до миллиона `f32` хранит точно, и на глаз такого запаса хватает.
    const SEEDS: u64 = 1_000_000;
    let name = format!("{:?}", reader.knob);
    let mixed = name.bytes().fold(reader.clip.value(), |mixed, byte| {
        (mixed ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    });
    (mixed % SEEDS) as u32
}

#[cfg(test)]
#[path = "formulas_tests.rs"]
mod tests;
