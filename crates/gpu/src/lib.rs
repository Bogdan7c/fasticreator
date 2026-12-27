//! Видеокарта на голом Vulkan.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `device` | Выбор видеокарты, устройство, видеопамять |
//! | `queue` | [`Gpu`]: отправка работы и ожидание, пока видеокарта её закончит |
//! | `graph` | Кадр как список проходов: лишнее пропускается, память холстов общая |
//! | `recorder` | Запись команд; сам расставляет барьеры между проходами |
//! | `lane`, `seat` | Полосы кадра, фона и звука: какая очередь каждой досталась и почему |
//! | `compute` | Вычислительные шейдеры и запись из одних вычислений |
//! | `draft` | Работа разных хозяев, которую вносят в одну запись целиком или никак |
//! | `tape` | Общая часть любой записи: ресурсы и порядок доступа к буферам |
//! | `host` | Память, которую видят сразу процессор и шейдер: вход и выход к сроку |
//! | `transfers` | Учёт переносов: сколько байтов куда переехало и ради чего |
//! | `feed`, `timing`, `stopwatch`, `clock` | Замеры проходов для любого числа подписчиков |
//! | `journal` | Что видеокарта пишет в общий журнал и чьи часы при этом идут |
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
mod clock;
mod coherence;
mod compute;
mod device;
mod draft;
mod error;
mod feed;
mod graph;
mod host;
mod import;
pub mod journal;
mod lane;
mod memory;
mod pipeline;
mod queue;
#[cfg(feature = "readback")]
mod readback;
mod recorder;
mod reflection;
mod seat;
mod shaders;
mod spirv;
mod stopwatch;
mod tape;
mod texture;
mod timing;
mod transfers;
mod validation;
mod window;

pub use buffer::Buffer;
pub use clock::CardMoment;
pub use compute::{
    BufferUse, Computation, ComputeInterface, ComputePipeline, ComputeSpec, Dispatch, Download,
};
pub use draft::Draft;
pub use error::{GpuError, GpuFault, Result, ShaderFault};
pub use feed::{TimingFeed, TimingNews};
pub use graph::{CanvasPool, Compute, Draw, Graph, GraphReport, Image};
pub use host::{HostAccess, HostInput, HostOutput};
pub use import::{SharedPlane, SharedUse};
pub use lane::{Lane, LaneProgress};
pub use memory::{Allowance, Evictable, MemoryReport, Purpose, Reservation};
pub use pipeline::{
    Blend, Pipeline, PipelineSpec, ShaderFacts, Topology, VertexAttribute, VertexFormat,
    VertexLayout, check_shader,
};
pub use queue::{Gpu, Readiness, Submission};
#[cfg(feature = "readback")]
pub use readback::PixelRows;
pub use recorder::{Load, Pass, Recorder, Scissor};
pub use reflection::{Interface, Parameter, ParameterKind, ParameterSource};
pub use seat::{LaneSeat, QueueRank, QueueShare, SeatShortfall};
pub use shaders::{EmbeddedShader, ShaderOrigin, ShaderTexts};
pub use tape::{OpenSpan, Slice};
pub use texture::{Filter, Format, Region, Sampler, Size, Texture, Wrap};
pub use timing::{Span, SpanMoments, Timing, busy_together};
pub use transfers::{TransferDirection, TransferReason, TransferReport, Transferred};
pub use validation::Validation;
pub use window::{FrameFate, NoFrame, PresentTicket, Presented, WindowFrame, WindowOutput};
