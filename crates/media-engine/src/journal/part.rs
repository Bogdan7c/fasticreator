//! Части работы. Внутри части есть свои, и они пишут уже о ней, а она называет их причиной: иначе время вложенного
//! засчиталось бы и ему, и внешнему. О своём внутреннем номере пишет и она сама: часть, пустая внутри, не должна
//! выглядеть потерянной записью.
use trace::{FrameTrace, JobId, Label, Span, ThisThread, Value};

pub(crate) struct Part {
    /// С этими номерами работают внутри.
    pub(crate) inside: FrameTrace,
    pub(super) span: Span<ThisThread>,
}

impl Part {
    pub(crate) fn start(label: &'static Label, work: FrameTrace) -> Self {
        Self::begin(label, work, None)
    }

    /// То же о работе ради одного клипа.
    pub(crate) fn of_clip(label: &'static Label, work: FrameTrace, clip: &[u64]) -> Self {
        Self::begin(label, work, Some(clip))
    }

    fn begin(label: &'static Label, work: FrameTrace, clip: Option<&[u64]>) -> Self {
        let mut event = trace::event(label);
        if !trace::is_recorded(label) {
            return Self {
                inside: work,
                span: event.start(),
            };
        }
        let inside = JobId::fresh();
        let mut event = event.about(work.work).about(inside).caused_by(inside);
        if let Some(clip) = clip {
            event = event.value(number_of(clip));
        }
        Self {
            inside: work.inside(inside),
            span: event.start(),
        }
    }

    /// Заканчивает часть здесь. То же делает конец её жизни, но так конец видно в коде.
    pub(crate) fn end(self) {}
}

/// Номер самого клипа. Чем он вложен, видно по записям внешнего. Читатель копии или прокси прибавляет к пути клипа
/// своё число у самого края `u64`: это не клип, и в запись оно не идёт.
pub(super) fn number_of(clip: &[u64]) -> Value {
    let is_clip = |id: &&u64| i64::try_from(**id).is_ok();
    Value::count(clip.iter().rev().find(is_clip).copied().unwrap_or_default())
}
