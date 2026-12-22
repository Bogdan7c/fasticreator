//! Что может пойти не так, словами.
use gpu::GpuError;

pub type Result<T, E = NeuralError> = std::result::Result<T, E>;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NeuralError {
    #[error(transparent)]
    Gpu(#[from] GpuError),
    /// Файл весов испорчен или не от той модели.
    #[error("веса модели: {0}")]
    Weights(String),
    /// Описание сети не сходится само с собой.
    #[error("сеть {network}: {reason}")]
    Network { network: String, reason: String },
    /// Поток вычислений закончился: программа закрывается или он упал.
    #[error("очередь нейросетей остановлена")]
    Stopped,
}
