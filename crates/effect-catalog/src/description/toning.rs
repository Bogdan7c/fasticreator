//! Круги и границы зон из описания.
use super::{
    error::Problem,
    fields::KnobFields,
    knobs::{expected, required, single, span},
};
use crate::{TonesKnob, WheelKnob};

/// `limits` — пределы яркости в ступенях. Заводской круг всегда стоит в покое.
pub(super) fn wheel(fields: &mut KnobFields) -> Result<WheelKnob, Problem> {
    let brightness = span(required(&mut fields.limits, "limits")?, "limits")?;
    if !brightness.contains(0.0) {
        return Err(expected("limits", "a range that includes 0"));
    }
    Ok(WheelKnob { brightness })
}

pub(super) fn tones(fields: &mut KnobFields) -> Result<TonesKnob, Problem> {
    const HINT: &str = "two numbers: where shadows end and where highlights begin";
    let limits = span(required(&mut fields.limits, "limits")?, "limits")?;
    let written = required(&mut fields.default, "default")?;
    let borders = written.as_array().map(Vec::as_slice);
    let default = match borders {
        Some([shadows, highlights]) => single(shadows).zip(single(highlights)),
        _ => None,
    };
    let (shadows, highlights) = default
        .filter(|(shadows, highlights)| shadows <= highlights)
        .ok_or(expected("default", HINT))?;
    let default = [shadows, highlights];
    if !default.iter().all(|border| limits.contains(*border)) {
        return Err(Problem::DefaultOutsideLimits);
    }
    Ok(TonesKnob { default, limits })
}
