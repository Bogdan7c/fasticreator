//! Файл весов. Шейдеры ждут числа половинной точности: они вдвое меньше и читаются парами из
//! одного слова.
use crate::error::{NeuralError, Result};
use safetensors::{Dtype, SafeTensors};
use std::borrow::Cow;

/// Разобранный файл весов.
pub struct Weights<'a>(SafeTensors<'a>);

/// Один массив весов: размеры по осям и числа половинной точности подряд.
pub(crate) struct Weight<'a> {
    pub(crate) shape: Vec<u32>,
    pub(crate) halves: Cow<'a, [u8]>,
}

impl<'a> Weights<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self> {
        SafeTensors::deserialize(file)
            .map(Self)
            .map_err(|error| NeuralError::Weights(error.to_string()))
    }

    /// Размеры массива по осям.
    pub fn shape(&self, name: &str) -> Result<Vec<usize>> {
        let view = self.0.tensor(name);
        view.map(|view| view.shape().to_vec())
            .map_err(|error| NeuralError::Weights(format!("{name}: {error}")))
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.tensor(name).is_ok()
    }

    /// Отдаёт массив с ожидаемым числом осей.
    pub(crate) fn get<const AXES: usize>(
        &self,
        name: &str,
    ) -> Result<([u32; AXES], Cow<'a, [u8]>)> {
        let weight = self.tensor(name)?;
        let axes = weight.shape.len();
        let shape = weight.shape.try_into().map_err(|_| {
            NeuralError::Weights(format!("{name}: осей {axes}, а должно быть {AXES}"))
        })?;
        Ok((shape, weight.halves))
    }

    fn tensor(&self, name: &str) -> Result<Weight<'a>> {
        let view = self
            .0
            .tensor(name)
            .map_err(|error| NeuralError::Weights(format!("{name}: {error}")))?;
        let halves = match view.dtype() {
            Dtype::F16 => Cow::Borrowed(view.data()),
            Dtype::F32 => Cow::Owned(to_halves(view.data())),
            other => {
                return Err(NeuralError::Weights(format!(
                    "{name}: вид чисел {other:?}, а нужен F16 или F32"
                )));
            }
        };
        let shape = view
            .shape()
            .iter()
            .map(|side| u32::try_from(*side))
            .collect::<std::result::Result<_, _>>()
            .map_err(|error| NeuralError::Weights(format!("{name}: {error}")))?;
        Ok(Weight { shape, halves })
    }
}

/// Обычные числа в числа половинной точности: часть моделей раздают только такими.
fn to_halves(floats: &[u8]) -> Vec<u8> {
    let floats = floats.as_chunks::<4>().0.iter();
    floats
        .flat_map(|float| half::f16::from_f32(f32::from_le_bytes(*float)).to_le_bytes())
        .collect()
}
