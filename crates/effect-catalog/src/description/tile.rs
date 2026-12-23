//! `[tile]`: на чём и с какими значениями эффект показан в библиотеке.
use super::{
    Problem,
    error::{DescriptionError, Place},
    fields::{SceneField, TileFields},
    knobs,
};
use crate::{Comparison, Knob, KnobValues, Scene, Tile};

pub(super) fn read(fields: TileFields, declared: &[Knob]) -> Result<Tile, DescriptionError> {
    let wrong = |problem| DescriptionError::new(Place::Field("tile"), problem);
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
        values,
    })
}
