//! `[tile]`: на чём и с какими значениями эффект показан в библиотеке.
use super::{
    Problem,
    error::{DescriptionError, Place, expected},
    fields::{SceneField, TileFields},
};
use crate::{Comparison, KnobValues, Role, Scene, Tile};
use property::{
    Knob,
    description::{Problem as KnobProblem, written_value},
};

/// На середине переход виден лучше всего.
const HALFWAY: f32 = 0.5;

pub(super) fn read(
    fields: TileFields,
    role: Role,
    declared: &[Knob],
) -> Result<Tile, DescriptionError> {
    let wrong = |problem: Problem| DescriptionError::new(Place::Field("tile"), problem);
    let progress = match fields.progress {
        None => HALFWAY,
        Some(_) if role != Role::Cut => {
            return Err(wrong(KnobProblem::Excess { field: "progress" }.into()));
        }
        Some(progress) if (0.0..=1.0).contains(&progress) => progress as f32,
        Some(_) => return Err(wrong(expected("progress", "from 0 to 1"))),
    };
    if fields.compare && role == Role::Cut {
        return Err(wrong(KnobProblem::Excess { field: "compare" }.into()));
    }
    let mut values = KnobValues::new();
    for (name, value) in fields.values {
        let Some(knob) = declared.iter().find(|knob| knob.id().as_str() == name) else {
            return Err(wrong(Problem::UnknownKnob(name)));
        };
        let value = written_value(knob, &value)
            .ok_or_else(|| wrong(expected("values", "values these knobs can have")))?;
        values.insert(knob.id(), value);
    }
    Ok(Tile {
        scene: match fields.scene {
            SceneField::Landscape => Scene::Landscape,
            SceneField::GreenScreen => Scene::GreenScreen,
            SceneField::Grain => Scene::Grain,
        },
        comparison: if fields.compare {
            Comparison::BeforeAndAfter
        } else {
            Comparison::After
        },
        progress,
        values,
    })
}
