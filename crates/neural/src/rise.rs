//! Увеличить картинку вдвое, положить рядом с подробной и свернуть обе окном 3 × 3. Так сети, которые
//! рисуют точный край, спускаются от грубого к мелкому.
use crate::{
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    picture::{Grid, all_quads},
};

/// Сколько вычислений в группе.
const GROUP: u32 = 64;

impl NetworkBuilder<'_> {
    /// `kernel` видит сначала каналы подробной картинки `details`, потом каналы увеличенной `small`.
    /// Ответ — размером с подробную. Увеличение плавное, как у PyTorch без `align_corners`.
    pub(crate) fn rise(
        &mut self,
        name: &str,
        kernel: &Kernel,
        (small, grid): (TensorId, Grid),
        details: TensorId,
        activation: Activation,
    ) -> Result<TensorId> {
        let [seen, near] = [small, details].map(|picture| self.shape(picture));
        let large = grid.doubled();
        let fits = self.steps() == 1
            && kernel.side == 3
            && kernel.inputs == seen.channels + near.channels
            && [seen.channels, near.channels, kernel.outputs]
                .iter()
                .all(|channels| channels.is_multiple_of(4))
            && seen.places == grid.places()
            && near.places == large.places();
        if !fits {
            return Err(self.error(format!(
                "{name}: {seen:?} на {grid:?} и {near:?}, а веса {}×{}×{}",
                kernel.outputs, kernel.inputs, kernel.side
            )));
        }
        let weight = self.table(&all_quads(kernel));
        let bias = self.table(&kernel.bias);
        let output = self.tensor(Shape {
            places: large.places(),
            channels: kernel.outputs,
        });
        let count = large.places() * kernel.outputs / 4;
        self.operation(Operation {
            label: name.to_owned(),
            body: include_str!("shaders/rise.wgsl"),
            constants: vec![
                ("WIDTH", number(large.width)),
                ("HEIGHT", number(large.height)),
                ("DETAILS", number(near.channels / 4)),
                ("SMALLS", number(seen.channels / 4)),
                ("OUTPUTS", number(kernel.outputs / 4)),
                ("COUNT", number(count)),
            ],
            helpers: activation.wgsl(),
            bindings: vec![
                Binding::reads("details", Element::Float4, details),
                Binding::reads("smalls", Element::Float4, small),
                Binding::constant("weight", Element::Float4, weight),
                Binding::constant("bias", Element::Float4, bias),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }
}
