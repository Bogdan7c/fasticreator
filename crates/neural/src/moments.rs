//! Свёртка по времени: каждый ответ видит несколько соседних моментов.
use crate::{
    error::Result,
    layers::{Activation, number},
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    weights::Weights,
};

/// Как окно свёртки идёт по времени.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moments {
    /// Через сколько моментов встаёт следующее окно: во столько раз их станет меньше.
    pub(crate) stride: u32,
    /// Сколько моментов окна лежит раньше своего ответа. За краями прогона — нули.
    pub(crate) before: u32,
}

impl<'w> NetworkBuilder<'w> {
    /// Свёртка по местам ряда и дальше по рядам: для неё это одна непрерывная лента моментов.
    pub(crate) fn moments(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        source: TensorId,
        window: Moments,
        activation: Activation,
    ) -> Result<TensorId> {
        let Shape { places, channels } = self.shape(source);
        let ([outputs, inputs, near], halves) = weights.get(&format!("{name}.weight"))?;
        let stride = window.stride;
        if inputs != channels || !channels.is_multiple_of(4) || !places.is_multiple_of(stride) {
            return Err(self.error(format!(
                "{name}: на входе {places} мест по {channels} каналов, а веса ждут {inputs}, шаг {stride}"
            )));
        }
        let wide = self.tensor(Shape {
            places: places / stride,
            channels: channels * near,
        });
        let results = self.steps() * places / stride;
        self.operation(Operation {
            label: format!("{name}.neighbours"),
            body: include_str!("shaders/neighbours.wgsl"),
            constants: vec![
                ("MOMENTS", number(self.steps() * places)),
                ("RESULTS", number(results)),
                ("CHANNELS", number(channels)),
                ("NEAR", number(near)),
                ("STRIDE", number(stride)),
                ("BEFORE", number(window.before)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, source),
                Binding::writes("result", wide),
            ],
            groups: (results * near * channels / 4).div_ceil(64),
        });
        let weight = self.constant(moments_together(&halves, inputs, near).into());
        let bias = self.bias(weights, name, outputs)?;
        let sizes = [outputs, channels * near];
        self.dense_by(name, wide, (weight, sizes), bias, activation)
    }
}

/// В файле у каждого входа подряд лежат все моменты окна, а рядам нужны подряд все входы одного
/// момента. Числа половинной точности.
pub(crate) fn moments_together(halves: &[u8], inputs: u32, near: u32) -> Vec<u8> {
    let (inputs, near) = (inputs as usize, near as usize);
    halves
        .chunks_exact(inputs * near * 2)
        .flat_map(|output| {
            (0..near).flat_map(move |moment| {
                (0..inputs).flat_map(move |input| {
                    let at = (input * near + moment) * 2;
                    [output[at], output[at + 1]]
                })
            })
        })
        .collect()
}
