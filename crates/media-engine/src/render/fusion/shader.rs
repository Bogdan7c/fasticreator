//! Откуда взялся текст шага: из программы или из каталога эффектов.
use effect_catalog::Fingerprint;
use gpu::{EmbeddedShader, ShaderTexts};

#[derive(Clone, Debug)]
pub(in crate::render) enum EffectShader {
    /// Собственный шаг рендера: проявка, маска, сила слоя.
    Embedded(EmbeddedShader),
    Catalog(effect_catalog::Shader),
}

/// По чему узнаётся шейдер. Текст из каталога не меняется: правка даёт другой отпечаток.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ShaderKey {
    File(&'static str),
    Content(Fingerprint),
}

impl From<EmbeddedShader> for EffectShader {
    fn from(shader: EmbeddedShader) -> Self {
        Self::Embedded(shader)
    }
}

impl From<effect_catalog::Shader> for EffectShader {
    fn from(shader: effect_catalog::Shader) -> Self {
        Self::Catalog(shader)
    }
}

impl EffectShader {
    pub(super) const fn key(&self) -> ShaderKey {
        match self {
            Self::Embedded(shader) => ShaderKey::File(shader.file),
            Self::Catalog(shader) => ShaderKey::Content(shader.fingerprint()),
        }
    }

    /// Имя для сообщений об ошибках.
    pub(super) fn label(&self) -> &str {
        match self {
            Self::Embedded(shader) => shader.file,
            Self::Catalog(shader) => shader.label(),
        }
    }

    pub(super) fn text<'a>(&'a self, texts: &'a mut ShaderTexts) -> &'a str {
        match self {
            Self::Embedded(shader) => texts.text(*shader),
            Self::Catalog(shader) => shader.text(),
        }
    }
}
