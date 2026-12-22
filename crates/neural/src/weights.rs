//! Файл весов. Внутри числа половинной точности: файл вдвое меньше, а шейдер читает их
//! парами из одного слова.
use crate::error::{NeuralError, Result};
use safetensors::{Dtype, SafeTensors};

/// Разобранный файл весов.
pub struct Weights<'a>(SafeTensors<'a>);

/// Один массив весов: размеры по осям и числа половинной точности подряд.
pub(crate) struct Weight<'a> {
    pub(crate) shape: Vec<u32>,
    pub(crate) halves: &'a [u8],
}

impl<'a> Weights<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self> {
        SafeTensors::deserialize(file)
            .map(Self)
            .map_err(|error| NeuralError::Weights(error.to_string()))
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.0.tensor(name).is_ok()
    }

    /// Отдаёт массив с ожидаемым числом осей.
    pub(crate) fn get<const AXES: usize>(&self, name: &str) -> Result<([u32; AXES], &[u8])> {
        let weight = self.tensor(name)?;
        let axes = weight.shape.len();
        let shape = weight.shape.try_into().map_err(|_| {
            NeuralError::Weights(format!("{name}: осей {axes}, а должно быть {AXES}"))
        })?;
        Ok((shape, weight.halves))
    }

    fn tensor(&self, name: &str) -> Result<Weight<'_>> {
        let view = self
            .0
            .tensor(name)
            .map_err(|error| NeuralError::Weights(format!("{name}: {error}")))?;
        if view.dtype() != Dtype::F16 {
            return Err(NeuralError::Weights(format!(
                "{name}: вид чисел {:?}, а нужен F16",
                view.dtype()
            )));
        }
        let shape = view
            .shape()
            .iter()
            .map(|side| u32::try_from(*side))
            .collect::<std::result::Result<_, _>>()
            .map_err(|error| NeuralError::Weights(format!("{name}: {error}")))?;
        Ok(Weight {
            shape,
            halves: view.data(),
        })
    }
}
