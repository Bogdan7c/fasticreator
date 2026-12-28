//! Наборы настроек эффектов: удачное положение всех ручек, сохранённое под именем.
//!
//! Набор принадлежит имени эффекта, а не его версии: новая версия возьмёт те ручки, которые в ней
//! остались, а чужие значения не потеряет.
//!
//! Здесь — как набор записан и какие из них видит окно. Меняет файл один хозяин полок: [`crate::shelves`].
use crate::project_file::pieces::{KnobValuesFile, knob_values_file, knob_values_of};
use effect_catalog::KnobValues;
use operations::value_of;
use property::Id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Deserialize)]
struct PresetsFile {
    effects: BTreeMap<String, Vec<PresetFile>>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PresetFile {
    name: String,
    values: KnobValuesFile,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectPreset {
    pub name: String,
    pub values: KnobValues,
}

/// Снимок полки. Копия стоит указателя.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectPresets {
    saved: Arc<BTreeMap<Id, Vec<EffectPreset>>>,
}

impl EffectPresets {
    /// Наборы эффекта в порядке сохранения.
    pub fn of(&self, effect: Id) -> &[EffectPreset] {
        self.saved.get(&effect).map_or(&[], Vec::as_slice)
    }

    /// Все наборы вместе с их эффектами.
    pub fn all(&self) -> impl Iterator<Item = (Id, &EffectPreset)> {
        let effects = self.saved.iter();
        effects.flat_map(|(effect, presets)| presets.iter().map(|preset| (*effect, preset)))
    }
}

/// Читает файл полки. Ошибка — словами разбора: хоть одна негодная запись, и файл не принят целиком.
pub fn parse(file: &Value) -> Result<EffectPresets, String> {
    let file = PresetsFile::deserialize(file).map_err(|error| error.to_string())?;
    let effects = file.effects.into_iter().map(|(effect, presets)| {
        let effect = Id::new(&effect).ok_or_else(|| format!("bad effect id `{effect}`"))?;
        let presets = presets.into_iter().map(|preset| {
            let values = knob_values_of(&preset.values).map_err(|error| format!("{error:?}"))?;
            Ok(EffectPreset {
                name: preset.name,
                values,
            })
        });
        Ok((effect, presets.collect::<Result<_, String>>()?))
    });
    let saved = effects.collect::<Result<BTreeMap<_, _>, String>>()?;
    Ok(EffectPresets {
        saved: Arc::new(saved),
    })
}

/// Набор, каким он ложится в файл.
pub fn record(name: &str, values: &KnobValues) -> Value {
    value_of(&PresetFile {
        name: name.to_owned(),
        values: knob_values_file(values),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::sample_effect;
    use serde_json::json;

    #[test]
    fn a_preset_comes_back_with_values_of_every_kind() {
        let kind = sample_effect();
        let effect = kind.catalog_id().unwrap();
        let values = kind.settings().unwrap().values().clone();
        let file = json!({ "effects": { effect.as_str(): [record("Soft", &values)] } });
        let name = "Soft".to_owned();
        assert_eq!(
            parse(&file).unwrap().of(effect),
            [EffectPreset { name, values }]
        );
    }
}
