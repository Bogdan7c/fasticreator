//! Проходы эффекта: какие шейдеры, на каких холстах и с какими картинками рисуют его результат.
use crate::Fingerprint;
use property::{Id, KnobValue, Visibility};
use std::sync::Arc;

/// Один проход. Каждый следующий получает картинку, которую оставил предыдущий.
#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    /// Имя, по которому результат прохода берут следующие.
    pub(crate) id: Option<Id>,
    pub(crate) stage: Stage,
    pub(crate) shader: Shader,
    pub(crate) canvas: Canvas,
    /// Картинка, с которой проход начинает. `None` — та, которую оставил предыдущий.
    pub(crate) over: Option<PassPicture>,
    pub(crate) pictures: Vec<PassPicture>,
    /// Постоянные поля `Params`: так один шейдер служит нескольким проходам.
    pub(crate) values: Vec<(&'static str, KnobValue)>,
    pub(crate) runs_when: Vec<Visibility>,
}

impl Pass {
    pub const fn id(&self) -> Option<Id> {
        self.id
    }

    pub const fn stage(&self) -> Stage {
        self.stage
    }

    pub const fn shader(&self) -> &Shader {
        &self.shader
    }

    pub const fn canvas(&self) -> Canvas {
        self.canvas
    }

    pub const fn over(&self) -> Option<PassPicture> {
        self.over
    }

    /// Картинки, которые шейдер получает после основной.
    pub fn pictures(&self) -> &[PassPicture] {
        &self.pictures
    }

    /// Постоянное значение поля `Params`, если его задаёт описание.
    pub fn value(&self, field: &str) -> Option<&KnobValue> {
        let mut values = self.values.iter();
        values
            .find(|(name, _)| *name == field)
            .map(|(_, value)| value)
    }
}

/// Как проход рисует.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Каждую точку картинки.
    Picture,
    /// По прямоугольнику на каждое место памяти, на прозрачном холсте. Картинку эффекта сам не меняет: её берут по имени.
    Quads { over: Id },
}

/// Текст шейдера одного прохода.
#[derive(Debug, Clone)]
pub struct Shader {
    /// `эффект/файл`: так он назван в сообщениях об ошибках.
    pub(crate) label: Arc<str>,
    /// Готовый текст: перед кодом автора стоят имена вариантов списков.
    pub(crate) text: Arc<str>,
    pub(crate) fingerprint: Fingerprint,
}

impl PartialEq for Shader {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint
    }
}

impl Shader {
    pub(crate) fn new(label: &str, text: String) -> Self {
        Self {
            label: label.into(),
            fingerprint: Fingerprint::of_text(&text),
            text: text.into(),
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub const fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }
}

/// Размер картинки, которую рисует проход.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Canvas {
    /// Доля сторон клипа: 1 — полный размер.
    Share(f32),
    /// Холст вдвое меньше, пока ручка `knob` не уложится в `most` его пикселей. Так широкое
    /// размытие смотрит недалеко и не пропускает точек.
    Within { knob: Id, most: f32 },
}

/// Готовая картинка, на которую проход ссылается по имени.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassPicture {
    /// Какой она была до эффекта. У перехода это уходящий клип.
    Original,
    /// Приходящий клип перехода.
    Incoming,
    /// Какой её оставил названный проход.
    Pass(Id),
}
