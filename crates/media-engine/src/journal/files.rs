//! Файлы клипов: открытие, чтение и перенос кадра в видеопамять.
use crate::decode::stream::DecodePath;
use trace::{FrameTrace, JobId, Label, Level, PlanId, Span, Subsystem, ThisThread, Value};

/// Файл открывают прямо в кадре: заранее не успели или не просили.
pub static OPEN: Label =
    Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.open").with_values(&["clip"]);
/// Файл открывают впрок, в своём потоке, и доводят до первого нужного кадра.
pub static OPEN_AHEAD: Label =
    Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.open_ahead").with_values(&["clip"]);
/// Кадр ждёт файла, который ещё открывается впрок.
pub static WAIT_OPEN: Label =
    Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.wait_open").with_values(&["clip"]);
/// Чтение и декодирование до кадра, который виден в нужный момент.
pub static READ: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.read")
    .with_values(&["clip", "path", "decoded"]);
/// Кадр декодера становится текстурами: без копии или загрузкой из памяти процессора.
pub static IMPORT: Label =
    Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.import").with_values(&["clip"]);
/// Запасной путь: видеокарта этого файла не берёт, и его декодирует процессор. Один раз на открытый файл.
pub static ON_PROCESSOR: Label =
    Label::new(Subsystem::Decoding, Level::Events, "decoding.on_processor").with_values(&["clip"]);

/// Номер самого клипа. Чем он вложен, видно по записям внешнего. Читатель копии или прокси прибавляет к пути клипа
/// своё число у самого края `u64`: это не клип, и в запись оно не идёт.
fn number_of(clip: &[u64]) -> Value {
    let is_clip = |id: &&u64| i64::try_from(**id).is_ok();
    Value::count(clip.iter().rev().find(is_clip).copied().unwrap_or_default())
}

/// Часть работы кадра. Внутри неё есть свои части, и они пишут уже о ней: иначе время вложенного засчиталось бы и ему,
/// и внешнему. О своём внутреннем номере пишет и она сама: пустая внутри часть не должна выглядеть потерянной записью.
pub(crate) struct Part {
    /// С этими номерами работают внутри.
    pub(crate) inside: FrameTrace,
    span: Span<ThisThread>,
}

impl Part {
    pub(crate) fn start(label: &'static Label, frame: FrameTrace, clip: &[u64]) -> Self {
        if !trace::is_recorded(label) {
            return Self {
                inside: frame,
                span: trace::event(label).start(),
            };
        }
        let inside = JobId::fresh();
        Self {
            inside: frame.inside(inside),
            span: trace::event(label)
                .about(frame.work)
                .about(inside)
                .caused_by(inside)
                .value(number_of(clip))
                .start(),
        }
    }

    /// Чтение дошло до нужного кадра: кто декодировал и сколько кадров для этого пришлось разобрать.
    pub(crate) fn read_until(mut self, path: DecodePath, decoded: u64) {
        self.span.value(Value::code(match path {
            DecodePath::Gpu => 1,
            DecodePath::Software => 2,
        }));
        self.span.value(Value::count(decoded));
    }
}

/// Файл, который открывают впрок. Номер едет к потоку вместе с заказом, и кадр, который дождался, называет его
/// причиной.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Opening {
    job: JobId,
    plan: Option<PlanId>,
}

impl Opening {
    pub(crate) fn ordered_by(frame: FrameTrace) -> Self {
        Self {
            job: JobId::fresh(),
            plan: frame.plan,
        }
    }

    /// Поток взялся за этот файл.
    pub(crate) fn begin(self, clip: &[u64]) -> Span<ThisThread> {
        trace::event(&OPEN_AHEAD)
            .about(self.job)
            .caused_by(self.plan)
            .value(number_of(clip))
            .start()
    }

    /// Кадр встал и ждёт его.
    pub(crate) fn wait(self, frame: FrameTrace, clip: &[u64]) -> Span<ThisThread> {
        trace::event(&WAIT_OPEN)
            .about(frame.work)
            .caused_by(self.job)
            .value(number_of(clip))
            .start()
    }
}

pub(crate) fn on_processor(frame: FrameTrace, clip: &[u64]) {
    trace::event(&ON_PROCESSOR)
        .about(frame.work)
        .caused_by(frame.frame)
        .value(number_of(clip))
        .send();
}
