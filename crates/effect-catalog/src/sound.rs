//! Обработка звука, описанная не папкой эффекта, а узлом графа звука.
//!
//! Ручки, ключи, файл проекта и инспектор у неё те же, что у любого эффекта. Считает её граф, поэтому рисовать здесь
//! нечего: проходов нет.
use crate::{Effect, EffectFiles, EffectTarget, Role, Tile};
use property::{Id, Knob};

/// Что каталогу нужно знать об узле. Самих узлов он не знает.
#[derive(Debug, Clone)]
pub struct SoundEffect<'a> {
    pub id: Id,
    pub version: u32,
    pub name: &'a str,
    pub about: &'a str,
    pub author: Option<&'a str>,
    pub license: Option<&'a str>,
    pub knobs: &'a [Knob],
    /// Тексты узла: по ним узнают, тот же ли это эффект.
    pub files: EffectFiles,
}

/// Раздел каталога, в котором лежит всё, что меняет звук.
const CATEGORY: &str = "Sound";

impl Effect {
    pub fn of_sound(node: SoundEffect<'_>) -> Self {
        Self {
            id: node.id,
            name: node.name.to_owned(),
            about: node.about.to_owned(),
            category: CATEGORY.to_owned(),
            role: Role::Clip,
            target: EffectTarget::Sound,
            tags: Vec::new(),
            version: Some(node.version.to_string()),
            author: node.author.map(str::to_owned),
            license: node.license.map(str::to_owned),
            knobs: node.knobs.to_vec(),
            passes: Vec::new(),
            machine: None,
            tile: Tile::default(),
            fingerprint: node.files.fingerprint(),
            files: node.files,
        }
    }
}
