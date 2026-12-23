//! Файл весов. Шейдеры ждут числа половинной точности: они вдвое меньше и читаются парами из
//! одного слова.
use crate::{
    checkpoint::{self, Stored},
    error::{NeuralError, Result},
};
use memmap2::Mmap;
use safetensors::{Dtype, SafeTensors};
use std::{borrow::Cow, collections::HashMap, fs::File, path::Path};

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
pub struct Weights<'a>(Layout<'a>);

/// Файлы бывают двух видов.
enum Layout<'a> {
    Safe(SafeTensors<'a>),
    /// Сохранён прямо из PyTorch: так веса раздают те, кто не переложил их в safetensors.
    Checkpoint(&'a [u8], HashMap<String, Stored>),
}

/// Массив, как он лежит в файле.
struct View<'a> {
    shape: Vec<usize>,
    dtype: Dtype,
    bytes: &'a [u8],
}

/// Один массив весов: размеры по осям и числа половинной точности подряд.
pub(crate) struct Weight<'a> {
    pub(crate) shape: Vec<u32>,
    pub(crate) halves: Cow<'a, [u8]>,
}

impl<'a> Weights<'a> {
    pub fn read(file: &'a [u8]) -> Result<Self> {
        if checkpoint::is_checkpoint(file) {
            return Ok(Self(Layout::Checkpoint(file, checkpoint::read(file)?)));
        }
        SafeTensors::deserialize(file)
            .map(|file| Self(Layout::Safe(file)))
            .map_err(|error| NeuralError::Weights(error.to_string()))
    }

    fn view(&self, name: &str) -> Result<View<'a>> {
        let fault =
            |reason: &dyn std::fmt::Display| NeuralError::Weights(format!("{name}: {reason}"));
        match &self.0 {
            Layout::Safe(file) => {
                let view = file.tensor(name).map_err(|error| fault(&error))?;
                Ok(View {
                    shape: view.shape().to_vec(),
                    dtype: view.dtype(),
                    bytes: view.data(),
                })
            }
            Layout::Checkpoint(file, arrays) => {
                let array = arrays
                    .get(name)
                    .ok_or_else(|| fault(&"такого массива нет"))?;
                Ok(View {
                    shape: array.shape.clone(),
                    dtype: array.dtype,
                    bytes: &file[array.bytes.clone()],
                })
            }
        }
    }

    /// Размеры массива по осям.
    pub fn shape(&self, name: &str) -> Result<Vec<usize>> {
        self.view(name).map(|view| view.shape)
    }

    pub fn has(&self, name: &str) -> bool {
        match &self.0 {
            Layout::Safe(file) => file.tensor(name).is_ok(),
            Layout::Checkpoint(_, arrays) => arrays.contains_key(name),
        }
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
        if let Ok(view) = self.view(name)
            && view.dtype == Dtype::F32
        {
            let floats = view.bytes.as_chunks::<4>().0.iter();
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
        let view = self.view(name)?;
        let halves = match view.dtype {
            Dtype::F16 => Cow::Borrowed(view.bytes),
            Dtype::F32 => Cow::Owned(to_halves(view.bytes)),
            other => {
                return Err(NeuralError::Weights(format!(
                    "{name}: вид чисел {other:?}, а нужен F16 или F32"
                )));
            }
        };
        let shape = view
            .shape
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
