//! Правка ручек инструмента. Правило ключей то же, что у фигур и частиц: у ручки с анимацией меняется ключ клипа на курсоре, у
//! остальных — постоянное значение, а оно общее всем клипам этого инструмента.
use super::{EditorCommand, style_edit::EditMoment};
use crate::model::{
    keyframe::KeyframeParameter,
    project::{Clip, InstrumentEdit},
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

/// Команда, после которой ручка инструмента на курсоре стоит так, как просят. `None` — она так и стоит.
pub fn command_for_instrument(
    clip: &Clip,
    key: Id,
    wanted: &KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let performance = clip.performance()?;
    let parameter = KeyframeParameter::Instrument(key);
    let accepted = performance.knob(key)?.accepted(wanted)?;
    let own = clip.own_for_shown(parameter, accepted, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = performance.found()?.value(key) != Some(&own);
    is_new.then(|| EditorCommand::EditInstrument {
        instrument: performance.instrument(),
        edit: InstrumentEdit::SetKnobs(KnobValues::from([(key, own)])),
    })
}
