//! Файлы эффекта как они есть: в таком виде он лежит в папке, в проекте и на обмене.
use crate::Fingerprint;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Описание и шейдеры одного эффекта.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectFiles {
    /// Текст `effect.toml`.
    pub description: String,
    /// Тексты шейдеров по именам файлов.
    pub shaders: BTreeMap<String, Arc<str>>,
}

essence::essence! {
    struct EffectFiles { description, shaders }
}

impl EffectFiles {
    pub fn new<'a>(
        description: &str,
        shaders: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Self {
        let shaders = shaders.into_iter();
        Self {
            description: description.to_owned(),
            shaders: shaders
                .map(|(name, text)| (name.to_owned(), Arc::from(text)))
                .collect(),
        }
    }

    /// Отпечаток всего содержимого. Изменилась хоть буква — это уже другой эффект.
    pub fn fingerprint(&self) -> Fingerprint {
        let mut sum = Sha256::new();
        let description = ("effect.toml", self.description.as_str());
        let shaders = self.shaders.iter();
        let shaders = shaders.map(|(name, text)| (name.as_str(), text.as_ref()));
        for (name, text) in std::iter::once(description).chain(shaders) {
            // Длина впереди: иначе буквы можно было бы перенести из одного файла в другой.
            for part in [name, text] {
                sum.update((part.len() as u64).to_le_bytes());
                sum.update(part);
            }
        }
        Fingerprint::from_bytes(sum.finalize().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_change_gives_another_fingerprint() {
        let original = EffectFiles::new("id", [("a.wgsl", "one"), ("b.wgsl", "two")]);
        assert_eq!(original.fingerprint(), original.clone().fingerprint());
        for other in [
            EffectFiles::new("id2", [("a.wgsl", "one"), ("b.wgsl", "two")]),
            EffectFiles::new("id", [("a.wgsl", "one"), ("b.wgsl", "twa")]),
            EffectFiles::new("id", [("a.wgsl", "on"), ("b.wgsl", "etwo")]),
            EffectFiles::new("id", [("a.wgsl", "one"), ("c.wgsl", "two")]),
            EffectFiles::new("id", [("a.wgsl", "one")]),
        ] {
            assert_ne!(other.fingerprint(), original.fingerprint(), "{other:?}");
        }
    }
}
