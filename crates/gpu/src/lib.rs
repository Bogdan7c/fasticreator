//! Видеокарта на голом Vulkan.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `device` | Выбор видеокарты, устройство, видеопамять |
//! | `queue` | [`Gpu`]: отправка работы и ожидание, пока видеокарта её закончит |
//! | `graph` | Кадр как список проходов: лишнее пропускается, память холстов общая |
//! | `recorder` | Запись команд; сам расставляет барьеры между проходами |
//! | `lane` | Две полосы: кадр едет по своей, долгие вычисления — по соседней |
//! | `compute` | Вычислительные шейдеры и запись из одних вычислений |
//! | `tape` | Общая часть любой записи: ресурсы и порядок доступа к буферам |
//! | `texture`, `buffer` | Память, которая освобождается, только когда видеокарта её дочитала |
//! | `pipeline` | Шейдер вместе с настройками рисования |
//! | `reflection` | Описание параметров, прочитанное из самого шейдера |
//! | `shaders` | Тексты шейдеров и их замена на ходу |
//! | `memory`, `timing` | Общий бюджет видеопамяти, вытеснение запасов и время каждого прохода |
//! | `import` | Чужая видеопамять (кадры декодера и кодера) без копирования |
//! | `window` | Вывод готовой картинки в окно |
//!
//! Главное правило: между записями любая текстура лежит в состоянии «её читает шейдер».
//! Запись сама приводит текстуры в нужное состояние и возвращает обратно, поэтому потоки
//! не договариваются друг с другом о состоянии текстур.
mod buffer;
mod coherence;
mod compute;
mod device;
mod error;
mod graph;
mod import;
mod lane;
mod memory;
mod pipeline;
mod queue;
#[cfg(feature = "readback")]
mod readback;
mod recorder;
mod reflection;
mod shaders;
mod spirv;
mod tape;
mod texture;
mod timing;
mod validation;
mod window;

pub use buffer::Buffer;
pub use compute::{
    BufferUse, Computation, ComputeInterface, ComputePipeline, ComputeSpec, Dispatch, Download,
};
pub use error::{GpuError, Result, ShaderFault};
pub use graph::{CanvasPool, Compute, Draw, Graph, GraphReport, Image};
pub use import::{SharedPlane, SharedUse};
pub use lane::Lane;
pub use memory::{Allowance, Evictable, MemoryReport, Purpose, Reservation};
pub use pipeline::{
    Blend, Pipeline, PipelineSpec, ShaderFacts, Topology, VertexAttribute, VertexFormat,
    VertexLayout, check_shader,
};
pub use queue::{Gpu, Submission};
#[cfg(feature = "readback")]
pub use readback::PixelRows;
pub use recorder::{Load, Pass, Recorder, Scissor};
pub use reflection::{Interface, Parameter, ParameterKind, ParameterSource};
pub use shaders::{EmbeddedShader, ShaderOrigin, ShaderTexts};
pub use tape::{OpenSpan, Slice};
pub use texture::{Filter, Format, Region, Sampler, Size, Texture, Wrap};
pub use timing::{Span, Timing};
pub use validation::Validation;
pub use window::{NoFrame, WindowFrame, WindowOutput};
