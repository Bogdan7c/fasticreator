//! Прогон сети кусок за куском. Всё, что сеть помнит между кусками, лежит здесь: память GRU,
//! хвосты прошлых рядов, привычная громкость. Поэтому длинный звук или ролик считается по
//! частям без швов, а два клипа не путают память друг друга.
use crate::{
    error::{NeuralError, Result},
    network::{Network, Place, Storage, TensorId},
};
use gpu::{Buffer, Computation, Dispatch, Gpu, Purpose, Slice};
use std::sync::Arc;

/// Новые ряды для входа сети.
#[derive(Clone, Copy)]
pub enum Input<'a> {
    /// От процессора: звук, числа.
    Numbers(&'a [f32]),
    /// Уже в видеопамяти: кадр, разложенный в буфер, или результат другой сети.
    Buffer(Slice<'a>),
}

pub struct Session {
    network: Arc<Network>,
    storages: Vec<Buffer>,
    states: Vec<Buffer>,
    /// Память ещё не приведена к началу.
    is_fresh: bool,
}

impl Session {
    /// Занимает рабочую память. Если её не хватает, отказывает до выделения.
    pub fn new(gpu: &Gpu, network: Arc<Network>) -> Result<Self> {
        let sizes = network
            .storages
            .iter()
            .map(|storage| network.storage_bytes(storage));
        let state_sizes = network.first_states.iter().map(Buffer::size);
        gpu.make_room(sizes.clone().chain(state_sizes.clone()).sum())?;
        let storage = |bytes| gpu.create_storage(Purpose::Tensor, bytes);
        Ok(Self {
            storages: sizes.map(storage).collect::<gpu::Result<_>>()?,
            states: state_sizes.map(storage).collect::<gpu::Result<_>>()?,
            network,
            is_fresh: true,
        })
    }

    /// Забывает прошлое: следующий прогон начнётся как первый.
    pub fn restart(&mut self) {
        self.is_fresh = true;
    }

    /// Новые ряды этих чисел внутри буфера.
    pub fn rows(&self, tensor: TensorId) -> Slice<'_> {
        let (index, Storage { width, history }) = self.network.storage(tensor);
        Slice {
            buffer: &self.storages[index],
            offset: u64::from(history * width) * 4,
        }
    }

    /// Сколько байт занимают новые ряды.
    pub fn row_bytes(&self, tensor: TensorId) -> u64 {
        u64::from(self.network.shape(tensor).width() * self.network.steps) * 4
    }

    /// Записывает прогон: входы, все операции и перенос хвостов на следующий раз.
    pub fn run(
        &mut self,
        computation: &mut Computation,
        inputs: &[(TensorId, Input<'_>)],
    ) -> Result<()> {
        if self.is_fresh {
            self.record_beginning(computation)?;
        }
        for (tensor, input) in inputs {
            self.record_input(computation, *tensor, *input)?;
        }
        for operation in &self.network.operations {
            let buffers: Vec<&Buffer> = operation
                .places
                .iter()
                .map(|place| match place {
                    Place::Tensor(tensor) => &self.storages[self.network.storage(*tensor).0],
                    Place::Constant(constant) => &self.network.constants[constant.index()],
                    Place::State(state) => &self.states[state.index()],
                })
                .collect();
            let span = computation.begin_span(&operation.label);
            computation.dispatch(&Dispatch {
                pipeline: &operation.pipeline,
                textures: &[],
                buffers: &buffers,
                parameters: &[],
                groups: [operation.groups, 1, 1],
            })?;
            computation.end_span(span);
        }
        self.record_history(computation)?;
        // Веса обязаны дожить до конца работы, даже если модель тем временем вытеснили.
        computation.keep(self.network.clone());
        self.is_fresh = false;
        Ok(())
    }

    fn record_beginning(&self, computation: &mut Computation) -> Result<()> {
        for (storage, buffer) in self.network.storages.iter().zip(&self.storages) {
            if storage.history > 0 {
                computation.clear(buffer);
            }
        }
        for (first, buffer) in self.network.first_states.iter().zip(&self.states) {
            let start = |buffer| Slice { buffer, offset: 0 };
            computation.copy(start(first), start(buffer), buffer.size())?;
        }
        Ok(())
    }

    fn record_input(
        &self,
        computation: &mut Computation,
        tensor: TensorId,
        input: Input<'_>,
    ) -> Result<()> {
        let (to, bytes) = (self.rows(tensor), self.row_bytes(tensor));
        match input {
            Input::Numbers(numbers) => {
                let given: &[u8] = bytemuck::cast_slice(numbers);
                if given.len() as u64 != bytes {
                    return Err(NeuralError::Network {
                        network: self.network.name.clone(),
                        reason: format!("на вход дали {} байт вместо {bytes}", given.len()),
                    });
                }
                computation.write(to, given)?;
            }
            Input::Buffer(from) => computation.copy(from, to, bytes)?,
        }
        Ok(())
    }

    /// Последние ряды этого прогона станут прошлым для следующего.
    fn record_history(&self, computation: &mut Computation) -> Result<()> {
        for (storage, buffer) in self.network.storages.iter().zip(&self.storages) {
            let row = u64::from(storage.width) * 4;
            let from = Slice {
                buffer,
                offset: row * u64::from(self.network.steps),
            };
            let to = Slice { buffer, offset: 0 };
            computation.copy(from, to, row * u64::from(storage.history))?;
        }
        Ok(())
    }
}
