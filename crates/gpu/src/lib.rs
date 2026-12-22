//! Видеокарта на голом Vulkan.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `device` | Выбор видеокарты, устройство, видеопамять |
//! | `queue` | [`Gpu`]: отправка работы и ожидание, пока видеокарта её закончит |
//! | `graph` | Кадр как список проходов: лишнее пропускается, память холстов общая |
//! | `recorder` | Запись команд; сам расставляет барьеры между проходами |
//! | `texture`, `buffer` | Память, которая освобождается, только когда видеокарта её дочитала |
//! | `pipeline` | Шейдер вместе с настройками рисования |
//! | `reflection` | Описание параметров, прочитанное из самого шейдера |
//! | `shaders` | Тексты шейдеров и их замена на ходу |
//! | `memory`, `timing` | Учёт видеопамяти и время каждого прохода |
//! | `import` | Чужая видеопамять (кадры декодера и кодера) без копирования |
//! | `window` | Вывод готовой картинки в окно |
//!
//! Главное правило: между записями любая текстура лежит в состоянии «её читает шейдер».
//! Запись сама приводит текстуры в нужное состояние и возвращает обратно, поэтому потоки
//! не договариваются друг с другом о состоянии текстур.
mod buffer;
mod device;
mod error;
mod graph;
mod import;
mod memory;
mod pipeline;
mod queue;
#[cfg(feature = "readback")]
mod readback;
mod recorder;
mod reflection;
mod shaders;
mod texture;
mod timing;
mod validation;
mod window;

pub use buffer::Buffer;
pub use error::{GpuError, Result};
pub use graph::{CanvasPool, Draw, Graph, GraphReport, Image};
pub use import::{SharedPlane, SharedUse};
pub use memory::{Allowance, MemoryReport, Purpose, Reservation};
pub use pipeline::{
    Blend, Pipeline, PipelineSpec, Topology, VertexAttribute, VertexFormat, VertexLayout,
};
pub use queue::{Gpu, Submission};
#[cfg(feature = "readback")]
pub use readback::PixelRows;
pub use recorder::{Load, OpenSpan, Pass, Recorder, Scissor};
pub use reflection::{Interface, Parameter, ParameterKind, ParameterSource};
pub use shaders::{EmbeddedShader, ShaderOrigin, ShaderTexts};
pub use texture::{Filter, Format, Region, Sampler, Size, Texture, Wrap};
pub use timing::{Span, Timing};
pub use validation::Validation;
pub use window::{NoFrame, WindowFrame, WindowOutput};
