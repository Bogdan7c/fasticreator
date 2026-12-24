//! Веса одного слоя обычными числами. Файлы хранят сеть такой, какой её учили: со сдвигами
//! и растяжениями отдельными слоями. Для работы всё это складывается в одну таблицу.
use crate::{
    error::{NeuralError, Result},
    weights::Weights,
};
use std::ops::Range;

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
        Self::evened_by(weights, &format!("{name}.c"), &format!("{name}.bn"))
    }

    /// То же, но имена свёртки `window` и её выравнивания `even` у сети свои.
    pub(crate) fn evened_by(weights: &Weights<'_>, window: &str, even: &str) -> Result<Self> {
        let mut kernel = Self::window(weights, window)?;
        let part = |part: &str| {
            let name = format!("{even}.{part}");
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

    /// Прибавляет сам вход, когда каждый выход видит все каналы, а выходов столько же.
    pub(crate) fn join_same(&mut self) -> Result<()> {
        if self.inputs != self.outputs {
            return Err(fault("свёртка", "вход и ответ разного размера".into()));
        }
        let window = (self.side * self.side) as usize;
        let row = self.row();
        for (channel, row) in self.weight.chunks_exact_mut(row).enumerate() {
            row[channel * window + window / 2] += 1.0;
        }
        Ok(())
    }

    /// Два слоя подряд: сначала `first` с любым окном, потом этот, он видит одну точку.
    pub(crate) fn after(&self, first: &Self) -> Result<Self> {
        if self.side != 1 || self.inputs != first.outputs {
            return Err(fault("свёртка", "слои не стыкуются".into()));
        }
        let through_row = first.row();
        let mut joined = Self {
            outputs: self.outputs,
            inputs: first.inputs,
            side: first.side,
            weight: vec![0.0; self.outputs as usize * through_row],
            bias: self.bias.clone(),
        };
        let rows = self.weight.chunks_exact(self.inputs as usize);
        for (output, row) in rows.enumerate() {
            let sums = &mut joined.weight[output * through_row..][..through_row];
            for (middle, weight) in row.iter().enumerate() {
                let through = &first.weight[middle * through_row..][..through_row];
                for (sum, through) in sums.iter_mut().zip(through) {
                    *sum += weight * through;
                }
                joined.bias[output] += weight * first.bias[middle];
            }
        }
        Ok(joined)
    }

    /// Тот же слой без сдвига: когда складывают два ответа, сдвиг нужен один раз.
    pub(crate) fn without_bias(mut self) -> Self {
        self.bias.fill(0.0);
        self
    }

    /// Только эти выходы.
    pub(crate) fn part(&self, outputs: Range<u32>) -> Result<Self> {
        if outputs.is_empty() || outputs.end > self.outputs {
            return Err(fault("слой", format!("нет выходов {outputs:?}")));
        }
        let [start, end] = [outputs.start, outputs.end].map(|output| output as usize);
        Ok(Self {
            outputs: outputs.len() as u32,
            weight: self.weight[start * self.row()..end * self.row()].to_vec(),
            bias: self.bias[start..end].to_vec(),
            ..*self
        })
    }

    /// Только эти входы, без сдвига: его несёт другая часть того же слоя.
    pub(crate) fn seeing(&self, inputs: Range<u32>) -> Result<Self> {
        if inputs.is_empty() || inputs.end > self.inputs {
            return Err(fault("слой", format!("нет входов {inputs:?}")));
        }
        let window = (self.side * self.side) as usize;
        let [start, end] = [inputs.start, inputs.end].map(|input| input as usize * window);
        let rows = self.weight.chunks_exact(self.row());
        Ok(Self {
            inputs: inputs.len() as u32,
            weight: rows.flat_map(|row| &row[start..end]).copied().collect(),
            bias: vec![0.0; self.bias.len()],
            ..*self
        })
    }

    /// Дополняет выходы нулями до числа, кратного четырём: шейдеры считают их четвёрками.
    pub(crate) fn in_quads(mut self) -> Self {
        let outputs = self.outputs.next_multiple_of(4);
        self.weight.resize(outputs as usize * self.row(), 0.0);
        self.bias.resize(outputs as usize, 0.0);
        self.outputs = outputs;
        self
    }

    /// Те же выходы в другом порядке: на месте `place` встаёт выход `order(place)`.
    pub(crate) fn reordered(&self, order: impl Fn(usize) -> usize) -> Self {
        let row = self.row();
        let places = || (0..self.outputs as usize).map(&order);
        let rows = places().flat_map(|output| &self.weight[output * row..][..row]);
        Self {
            weight: rows.copied().collect(),
            bias: places().map(|output| self.bias[output]).collect(),
            ..*self
        }
    }

    /// Слой, который каждую точку превращает в квадрат точек, без перекрытия. Ответ складывает их
    /// наборами каналов по строкам: левая верхняя, следующая за ней и так далее.
    pub(crate) fn spread(weights: &Weights<'_>, name: &str) -> Result<Self> {
        let ([inputs, outputs, tall, wide], given) =
            weights.floats::<4>(&format!("{name}.weight"))?;
        let (_, bias) = weights.floats::<1>(&format!("{name}.bias"))?;
        if tall != wide || bias.len() != outputs as usize {
            return Err(fault(name, format!("окно {tall}×{wide} не квадратное")));
        }
        let points = (tall * wide) as usize;
        let mut weight = vec![0.0; given.len()];
        for (index, number) in given.iter().enumerate() {
            let point = index % points;
            let output = index / points % outputs as usize;
            let input = index / points / outputs as usize;
            weight[(point * outputs as usize + output) * inputs as usize + input] = *number;
        }
        Ok(Self {
            outputs: outputs * tall * wide,
            inputs,
            side: 1,
            weight,
            bias: bias.repeat(points),
        })
    }

    /// Складывает эту свёртку с плавным увеличением картинки вдвое, которое шло перед ней.
    /// Ответ — каждая вторая точка большой картинки, но считается он прямо по маленькой.
    pub(crate) fn after_doubling(&self) -> Result<Self> {
        /// Из каких точек маленькой картинки складывается точка большой слева от чётной, она сама
        /// и точка справа.
        const MIX: [[f32; 3]; 3] = [[0.75, 0.25, 0.0], [0.25, 0.75, 0.0], [0.0, 0.75, 0.25]];
        const WINDOW: usize = 9;
        if self.side != 3 {
            return Err(fault(
                "свёртка",
                format!("окно {0}×{0}, а не 3×3", self.side),
            ));
        }
        let mut weight = vec![0.0; self.weight.len()];
        let windows = self.weight.as_chunks::<WINDOW>().0;
        for (near, big) in weight.as_chunks_mut::<WINDOW>().0.iter_mut().zip(windows) {
            for (small, sum) in near.iter_mut().enumerate() {
                *sum = (0..WINDOW)
                    .map(|point| big[point] * MIX[point / 3][small / 3] * MIX[point % 3][small % 3])
                    .sum();
            }
        }
        Ok(Self {
            weight,
            ..self.clone()
        })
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
    fn a_layer_is_cut_by_outputs_and_by_inputs() {
        let whole = point(3, 2, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[7.0, 8.0, 9.0]);
        assert_eq!(
            whole.part(1..3).unwrap(),
            point(2, 2, &[3.0, 4.0, 5.0, 6.0], &[8.0, 9.0])
        );
        assert_eq!(
            whole.seeing(1..2).unwrap(),
            point(3, 1, &[2.0, 4.0, 6.0], &[0.0; 3])
        );
        let quads = whole.clone().in_quads();
        assert_eq!(
            (quads.outputs, quads.weight.len(), quads.bias.len()),
            (4, 8, 4)
        );
        assert!(whole.part(2..4).is_err() && whole.seeing(0..0).is_err());
    }

    #[test]
    fn doubling_and_a_window_become_one_window() {
        // Ряд точек, одинаковый по высоте: хватает одной строки.
        let small = [1.0, 5.0, -2.0, 4.0];
        let near = |numbers: &[f32], place: i32| {
            numbers[place.clamp(0, numbers.len() as i32 - 1) as usize]
        };
        let big: Vec<f32> = (0..8)
            .map(|place: i32| {
                let own = place / 2;
                let beside = if place % 2 == 0 { own - 1 } else { own + 1 };
                0.75 * near(&small, own) + 0.25 * near(&small, beside)
            })
            .collect();
        let kernel = Kernel {
            outputs: 1,
            inputs: 1,
            side: 3,
            weight: vec![0.1, 0.2, 0.3, -1.0, 0.5, 2.0, 0.0, 0.7, -0.4],
            bias: vec![0.0],
        };
        let joined = kernel.after_doubling().unwrap();
        let answer = |weight: &[f32], numbers: &[f32], place: i32| -> f32 {
            let point = |index| weight[index] * near(numbers, place + (index % 3) as i32 - 1);
            (0..9).map(point).sum()
        };
        for place in 0..4 {
            let expected = answer(&kernel.weight, &big, place * 2);
            let given = answer(&joined.weight, &small, place);
            assert!(
                (expected - given).abs() < 1e-5,
                "{place}: {expected} {given}"
            );
        }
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
