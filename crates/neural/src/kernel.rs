//! Веса одного слоя обычными числами. Файлы хранят сеть такой, какой её учили: со сдвигами
//! и растяжениями отдельными слоями. Для работы всё это складывается в одну таблицу.
use crate::{
    error::{NeuralError, Result},
    weights::Weights,
};

/// Добавка к разбросу у слоёв, которые при обучении выравнивали числа.
const EVEN_EPSILON: f32 = 1e-5;

/// Таблица `[выходов, входов на группу, side, side]` и сдвиг каждого выхода.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kernel {
    pub(crate) outputs: u32,
    /// Сколько каналов видит один выход.
    pub(crate) inputs: u32,
    /// Сторона окна в точках.
    pub(crate) side: u32,
    pub(crate) weight: Vec<f32>,
    pub(crate) bias: Vec<f32>,
}

impl Kernel {
    /// Свёртка по картинке со своим сдвигом.
    pub(crate) fn window(weights: &Weights<'_>, name: &str) -> Result<Self> {
        let ([outputs, inputs, side, wide], weight) =
            weights.floats::<4>(&format!("{name}.weight"))?;
        if side != wide {
            return Err(fault(name, format!("окно {side}×{wide} не квадратное")));
        }
        Self::with_bias(weights, name, [outputs, inputs, side], weight)
    }

    /// Полносвязный слой.
    pub(crate) fn dense(weights: &Weights<'_>, name: &str) -> Result<Self> {
        let ([outputs, inputs], weight) = weights.floats::<2>(&format!("{name}.weight"))?;
        Self::with_bias(weights, name, [outputs, inputs, 1], weight)
    }

    fn with_bias(
        weights: &Weights<'_>,
        name: &str,
        [outputs, inputs, side]: [u32; 3],
        weight: Vec<f32>,
    ) -> Result<Self> {
        let bias = format!("{name}.bias");
        let bias = if weights.has(&bias) {
            weights.floats::<1>(&bias)?.1
        } else {
            vec![0.0; outputs as usize]
        };
        if bias.len() != outputs as usize {
            return Err(fault(name, format!("сдвигов {}", bias.len())));
        }
        Ok(Self {
            outputs,
            inputs,
            side,
            weight,
            bias,
        })
    }

    /// Свёртка, за которой при обучении стояло выравнивание: `name.c` и `name.bn`.
    pub(crate) fn evened(weights: &Weights<'_>, name: &str) -> Result<Self> {
        let mut kernel = Self::window(weights, &format!("{name}.c"))?;
        let part = |part: &str| {
            let name = format!("{name}.bn.{part}");
            let ([count], numbers) = weights.floats::<1>(&name)?;
            if count == kernel.outputs {
                Ok(numbers)
            } else {
                Err(fault(&name, format!("чисел {count}")))
            }
        };
        let (scale, shift) = (part("weight")?, part("bias")?);
        let (mean, spread) = (part("running_mean")?, part("running_var")?);
        let scale: Vec<f32> = scale
            .iter()
            .zip(&spread)
            .map(|(scale, spread)| scale / (spread + EVEN_EPSILON).sqrt())
            .collect();
        kernel.stretch(&scale);
        for (output, bias) in kernel.bias.iter_mut().enumerate() {
            *bias += shift[output] - mean[output] * scale[output];
        }
        Ok(kernel)
    }

    /// Умножает каждый выход на своё число.
    pub(crate) fn stretch(&mut self, scale: &[f32]) {
        let row = self.row();
        for (row, scale) in self.weight.chunks_exact_mut(row).zip(scale) {
            row.iter_mut().for_each(|weight| *weight *= scale);
        }
        for (bias, scale) in self.bias.iter_mut().zip(scale) {
            *bias *= scale;
        }
    }

    /// Прибавляет к середине окна свёртку в одну точку: её ответ складывался с ответом этой.
    pub(crate) fn join_point(&mut self, point: &Self) -> Result<()> {
        if point.side != 1 || point.outputs != self.outputs || point.inputs != self.inputs {
            return Err(fault("свёртка", "складываются разные размеры".into()));
        }
        let window = (self.side * self.side) as usize;
        for (index, weight) in point.weight.iter().enumerate() {
            self.weight[index * window + window / 2] += weight;
        }
        for (bias, other) in self.bias.iter_mut().zip(&point.bias) {
            *bias += other;
        }
        Ok(())
    }

    /// Прибавляет сам вход: слой складывал его со своим ответом. Каждый выход видит один канал.
    pub(crate) fn join_input(&mut self) {
        let window = (self.side * self.side) as usize;
        for row in self.weight.chunks_exact_mut(window) {
            row[window / 2] += 1.0;
        }
    }

    /// Два слоя в одну точку подряд: сначала `first`, потом этот.
    pub(crate) fn after(&self, first: &Self) -> Result<Self> {
        if self.side != 1 || first.side != 1 || self.inputs != first.outputs {
            return Err(fault("свёртка", "слои не стыкуются".into()));
        }
        let inputs = first.inputs as usize;
        let mut joined = Self {
            outputs: self.outputs,
            inputs: first.inputs,
            side: 1,
            weight: vec![0.0; self.outputs as usize * inputs],
            bias: self.bias.clone(),
        };
        let rows = self.weight.chunks_exact(self.inputs as usize);
        for (output, row) in rows.enumerate() {
            let sums = &mut joined.weight[output * inputs..][..inputs];
            for (middle, weight) in row.iter().enumerate() {
                let through = &first.weight[middle * inputs..][..inputs];
                for (sum, through) in sums.iter_mut().zip(through) {
                    *sum += weight * through;
                }
                joined.bias[output] += weight * first.bias[middle];
            }
        }
        Ok(joined)
    }

    /// Числа половинной точности, как их ждут полносвязные слои.
    pub(crate) fn halves(&self) -> Vec<u8> {
        let weight = self.weight.iter();
        weight
            .flat_map(|weight| half::f16::from_f32(*weight).to_le_bytes())
            .collect()
    }

    fn row(&self) -> usize {
        (self.inputs * self.side * self.side) as usize
    }
}

fn fault(name: &str, reason: String) -> NeuralError {
    NeuralError::Weights(format!("{name}: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(outputs: u32, inputs: u32, weight: &[f32], bias: &[f32]) -> Kernel {
        Kernel {
            outputs,
            inputs,
            side: 1,
            weight: weight.to_vec(),
            bias: bias.to_vec(),
        }
    }

    fn apply(kernel: &Kernel, input: &[f32]) -> Vec<f32> {
        let rows = kernel.weight.chunks_exact(kernel.inputs as usize);
        rows.zip(&kernel.bias)
            .map(|(row, bias)| row.iter().zip(input).map(|(a, b)| a * b).sum::<f32>() + bias)
            .collect()
    }

    #[test]
    fn two_layers_become_one() {
        let first = point(3, 2, &[1.0, 2.0, 0.0, -1.0, 3.0, 0.5], &[1.0, 0.0, -2.0]);
        let second = point(2, 3, &[2.0, 0.0, 1.0, -1.0, 4.0, 0.0], &[0.5, 0.0]);
        let input = [0.7, -1.3];
        let joined = second.after(&first).unwrap();
        let expected = apply(&second, &apply(&first, &input));
        for (expected, given) in expected.iter().zip(apply(&joined, &input)) {
            assert!((expected - given).abs() < 1e-5);
        }
        // Первый отдаёт три числа, а сам ждёт два: за собой он встать не может.
        assert!(first.after(&first).is_err());
    }

    #[test]
    fn side_answers_land_in_the_middle_of_the_window() {
        let mut kernel = Kernel {
            outputs: 1,
            inputs: 1,
            side: 3,
            weight: vec![0.0; 9],
            bias: vec![1.0],
        };
        kernel.join_point(&point(1, 1, &[2.0], &[0.5])).unwrap();
        kernel.join_input();
        assert_eq!((kernel.weight[4], kernel.bias[0]), (3.0, 1.5));
        assert_eq!(kernel.weight.iter().sum::<f32>(), 3.0);
    }
}
