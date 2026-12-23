//! `[tile]`: на чём и с какими значениями эффект показан в библиотеке.
use super::{
    Problem,
    error::{DescriptionError, Place},
    fields::{SceneField, TileFields},
    knobs,
};
use crate::{Comparison, Knob, KnobValues, Role, Scene, Tile};

/// На середине переход виден лучше всего.
const HALFWAY: f32 = 0.5;

pub(super) fn read(
    fields: TileFields,
    role: Role,
    declared: &[Knob],
) -> Result<Tile, DescriptionError> {
    let wrong = |problem| DescriptionError::new(Place::Field("tile"), problem);
    let progress = match fields.progress {
        None => HALFWAY,
        Some(_) if role != Role::Cut => {
            return Err(wrong(Problem::Excess { field: "progress" }));
        }
        Some(progress) if (0.0..=1.0).contains(&progress) => progress as f32,
        Some(_) => return Err(wrong(knobs::expected("progress", "from 0 to 1"))),
    };
    if fields.compare && role == Role::Cut {
        return Err(wrong(Problem::Excess { field: "compare" }));
    }
    let mut values = KnobValues::new();
    for (name, value) in fields.values {
        let Some(knob) = declared.iter().find(|knob| knob.id().as_str() == name) else {
            return Err(wrong(Problem::UnknownKnob(name)));
        };
        let value = knobs::written_value(knob, &value).ok_or_else(|| {
            let expected = "values these knobs can have";
            wrong(knobs::expected("values", expected))
        })?;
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
