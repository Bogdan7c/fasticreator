//! Почему граф не подготовлен или замолчал.
use crate::error::{CardFailure, EngineError};
use sound::{GraphError, Id, NodeKey, ScoreError, TimingError, shader::ShaderRefusal};
use thiserror::Error;

/// Узел не прошёл пробу. Тексты английские: их видит автор узла, а позже и агент.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("node `{node}`: {reason}")]
pub struct NodeFault {
    pub node: Id,
    pub reason: FaultReason,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FaultReason {
    /// В тексте шейдера есть то, чего узлу нельзя, или нет главного.
    #[error(transparent)]
    Refused(#[from] ShaderRefusal),
    /// Шейдер не собрался. Строка считается по `node.wgsl`.
    #[error("node.wgsl{}: {summary}", at_line(*.line))]
    Compile {
        line: Option<u32>,
        summary: String,
        /// Всё, что сказал сборщик.
        report: String,
    },
    /// Собранный шейдер ждёт не тех буферов, что описаны.
    #[error("the shader does not match its description: {0}")]
    Ports(String),
    #[error("the node does not fit any usual sound format: {0}")]
    Format(TimingError),
    #[error("it gives numbers that are not sound (NaN or infinity) {0}")]
    NotANumber(String),
    #[error("it reaches {peak} times full scale {when}, the limit is {limit}")]
    TooLoud {
        peak: String,
        limit: String,
        when: String,
    },
    #[error("it did not finish in time {0}: is there an endless loop?")]
    TooSlow(String),
}

fn at_line(line: Option<u32>) -> String {
    line.map_or_else(String::new, |line| format!(", line {line}"))
}

/// Почему граф нельзя играть.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GraphFailure {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Score(#[from] ScoreError),
    #[error(transparent)]
    Timing(#[from] TimingError),
    #[error(transparent)]
    Node(#[from] NodeFault),
    /// Видеокарты нет, а процессорного эталона у узла не бывает.
    #[error("node {0} needs a video card: it has no processor version")]
    NeedsCard(NodeKey),
    #[error("the video card could not play the graph: {0}")]
    Card(CardFailure),
    /// Файл обязан получить каждый блок, поэтому опоздание для него — ошибка.
    #[error("the video card did not finish a block of the file in time")]
    FileLate,
}

impl From<gpu::GpuError> for GraphFailure {
    fn from(error: gpu::GpuError) -> Self {
        Self::Card(CardFailure {
            fault: error.fault(),
            reason: error.to_string(),
        })
    }
}

impl From<GraphFailure> for EngineError {
    fn from(failure: GraphFailure) -> Self {
        match failure {
            GraphFailure::Card(card) => Self::Gpu(card),
            other => Self::InvalidRequest(format!("sound graph: {other}")),
        }
    }
}
