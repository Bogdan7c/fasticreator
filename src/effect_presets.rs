//! Наборы настроек эффектов: удачное положение всех ручек, сохранённое под именем.
//!
//! Набор принадлежит имени эффекта, а не его версии: новая версия возьмёт те ручки, которые в ней
//! остались, а чужие значения не потеряет.
use crate::{
    personal_file::{KeepError, PersonalFile},
    project_file::pieces::{KnobValuesFile, knob_values_file, knob_values_of},
};
use effect_catalog::KnobValues;
use property::Id;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

const FILE_NAME: &str = "effect-presets.json";

#[derive(Debug, Serialize, Deserialize)]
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

type Presets = BTreeMap<Id, Vec<EffectPreset>>;

#[derive(Debug, Clone, Default)]
pub struct EffectPresets {
    file: PersonalFile,
    saved: Presets,
}

impl EffectPresets {
    /// Читает наборы из папки настроек.
    pub fn load(folder: Option<PathBuf>) -> Self {
        let (file, saved) = PersonalFile::open(folder, FILE_NAME, decode);
        Self {
            file,
            saved: saved.unwrap_or_default(),
        }
    }

    /// Наборы эффекта в порядке сохранения.
    pub fn of(&self, effect: Id) -> &[EffectPreset] {
        self.saved.get(&effect).map_or(&[], Vec::as_slice)
    }

    /// Прежний набор с тем же именем заменяется.
    pub fn save(&mut self, effect: Id, name: &str, values: KnobValues) -> Result<(), KeepError> {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return Err(KeepError::NoName);
        }
        let mut next = self.saved.clone();
        let presets = next.entry(effect).or_default();
        match presets.iter_mut().find(|preset| preset.name == name) {
            Some(same) => same.values = values,
            None => presets.push(EffectPreset { name, values }),
        }
        self.replace(next)
    }

    pub fn forget(&mut self, effect: Id, name: &str) -> Result<(), KeepError> {
        let mut next = self.saved.clone();
        if let Some(presets) = next.get_mut(&effect) {
            presets.retain(|preset| preset.name != name);
        }
        next.retain(|_, presets| !presets.is_empty());
        self.replace(next)
    }

    /// Сначала диск, потом память: окно не показывает того, что не сохранилось.
    fn replace(&mut self, next: Presets) -> Result<(), KeepError> {
        self.file.write(&encode(&next))?;
        self.saved = next;
        Ok(())
    }
}

fn encode(presets: &Presets) -> PresetsFile {
    let effects = presets.iter().map(|(effect, presets)| {
        let presets = presets.iter().map(|preset| PresetFile {
            name: preset.name.clone(),
            values: knob_values_file(&preset.values),
        });
        (effect.as_str().to_owned(), presets.collect())
    });
    PresetsFile {
        effects: effects.collect(),
    }
}

fn decode(file: PresetsFile) -> Result<Presets, String> {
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
    effects.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, sample_effect};

    #[test]
    fn presets_come_back_with_values_of_every_kind() {
        let folder = TempDir::new("effect-presets");
        let place = Some(folder.path().join("new-folder"));
        let kind = sample_effect();
        let effect = kind.catalog_id().unwrap();
        let values = kind.settings().unwrap().values().clone();
        let mut presets = EffectPresets::load(place.clone());
        presets.save(effect, " Soft ", values.clone()).unwrap();
        presets.save(effect, "Soft", values.clone()).unwrap();
        presets.save(effect, "Hard", KnobValues::new()).unwrap();
        presets.forget(effect, "Hard").unwrap();
        assert_eq!(
            presets.save(effect, " ", values.clone()),
            Err(KeepError::NoName)
        );

        let read = EffectPresets::load(place);
        let name = "Soft".to_owned();
        assert_eq!(read.of(effect), [EffectPreset { name, values }]);
    }

    #[test]
    fn a_broken_file_is_never_overwritten() {
        let folder = TempDir::new("effect-presets-broken");
        let file = folder.file(FILE_NAME);
        std::fs::write(&file, b"{ not a preset").unwrap();
        let mut presets = EffectPresets::load(Some(folder.path().to_owned()));
        let effect = Id::new("vignette").unwrap();
        let refused = presets.save(effect, "Mine", KnobValues::new());
        assert!(matches!(refused, Err(KeepError::Unreadable(_))));
        assert_eq!(std::fs::read(&file).unwrap(), b"{ not a preset");
    }
}
