//! Файл весов. Шейдеры ждут числа половинной точности: они вдвое меньше и читаются парами из
//! одного слова.
use crate::error::{NeuralError, Result};
use memmap2::Mmap;
use safetensors::{Dtype, SafeTensors};
use std::{borrow::Cow, fs::File, path::Path};

/// Открывает файлы модели. На диске они большие, поэтому читаются по мере надобности.
pub(crate) fn open_files<const COUNT: usize>(
    folder: &Path,
    names: [&str; COUNT],
) -> Result<[Mmap; COUNT]> {
    let open = |name: &str| {
        let path = folder.join(name);
        // SAFETY: файлы модели после скачивания не меняются: новая версия кладётся в другую
        // папку. Отображение живёт только до конца загрузки.
        let bytes = File::open(&path).and_then(|file| unsafe { Mmap::map(&file) });
        bytes.map_err(|error| NeuralError::Weights(format!("{}: {error}", path.display())))
    };
    let files = names.into_iter().map(open).collect::<Result<Vec<_>>>()?;
    // Файлов ровно столько, сколько имён.
    files
        .try_into()
        .map_err(|_| NeuralError::Weights(folder.display().to_string()))
}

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

    /// То же обычными числами: для весов, которые перед отправкой надо пересчитать. Полную
    /// точность файла не теряет.
    pub(crate) fn floats<const AXES: usize>(&self, name: &str) -> Result<([u32; AXES], Vec<f32>)> {
        let (shape, halves) = self.get(name)?;
        if let Ok(view) = self.0.tensor(name)
            && view.dtype() == Dtype::F32
        {
            let floats = view.data().as_chunks::<4>().0.iter();
            return Ok((
                shape,
                floats.map(|float| f32::from_le_bytes(*float)).collect(),
            ));
        }
        let halves = halves.as_chunks::<2>().0.iter();
        let floats = halves.map(|half| half::f16::from_le_bytes(*half).to_f32());
        Ok((shape, floats.collect()))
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
