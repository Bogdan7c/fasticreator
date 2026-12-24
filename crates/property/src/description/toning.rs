//! Ручки цветокоррекции из описания.
use super::{
    error::Problem,
    fields::KnobFields,
    knobs::{expected, required, single, span},
};
use crate::{Grid, RangeKnob, TonesKnob, WarperKnob, WheelKnob};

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

/// `default` — середина диапазона на круге оттенков, `limits` — где она может стоять.
pub(super) fn range(fields: &mut KnobFields) -> Result<RangeKnob, Problem> {
    let places = span(required(&mut fields.limits, "limits")?, "limits")?;
    let home = single(&required(&mut fields.default, "default")?)
        .ok_or(expected("default", "a place on the hue circle from 0 to 1"))?;
    if !places.contains(home) {
        return Err(Problem::DefaultOutsideLimits);
    }
    Ok(RangeKnob { home, places })
}

/// `size` — сколько оттенков по кругу и сколько колец насыщенности.
pub(super) fn warper(fields: &mut KnobFields) -> Result<WarperKnob, Problem> {
    let size = required(&mut fields.size, "size")?;
    let at_rest = Grid::at_rest(size)
        .filter(|_| size[0] >= WarperKnob::FEWEST_HUES)
        .ok_or(expected("size", "hues from 3 to 12 and rings from 2 to 12"))?;
    Ok(WarperKnob { at_rest })
}
