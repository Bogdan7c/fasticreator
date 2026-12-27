//! Замеры: когда видеокарта начала и закончила каждый подписанный проход.
use crate::{
    clock::{CardMoment, ClockMatch, TickScale},
    lane::Lane,
    queue::Submission,
};
use std::time::{Duration, Instant};

/// Один проход на часах видеокарты.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub label: String,
    /// Такт, на котором проход начался. Такты идут по кругу: расстояние между ними считает [`Timing`].
    pub begin: u64,
    pub end: u64,
    pub milliseconds: f64,
}

/// Проход на часах процессора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpanMoments {
    pub begin: CardMoment,
    pub end: CardMoment,
}

/// Края всей отправки на часах видеокарты.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Whole {
    pub(crate) begin: u64,
    pub(crate) end: u64,
}

/// Замеры одной отправки, по порядку начала проходов.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub submission: Submission,
    /// Когда процессор отдал запись видеокарте. До начала первого прохода она стояла в очереди.
    pub sent: Instant,
    pub spans: Vec<Span>,
    /// Подписанные проходы, о времени которых ничего не известно: не хватило места в наборе отметок, проход не
    /// закончен или очередь этой полосы мерить не умеет.
    pub unmeasured: u32,
    /// `None`: в отправке не было ни одного подписанного прохода, и её края не отмечали.
    pub(crate) whole: Option<Whole>,
    /// `None`: очередь отметок не ставит, и проходов со временем здесь нет.
    pub(crate) scale: Option<TickScale>,
    /// `None`: связь часов видеокарты и процессора неизвестна.
    pub(crate) clock: Option<ClockMatch>,
}

impl Timing {
    pub fn lane(&self) -> Lane {
        self.submission.lane()
    }

    /// Когда проход шёл по часам процессора. `None`: драйвер не связывает свои часы с процессорными.
    pub fn moments(&self, span: &Span) -> Option<SpanMoments> {
        let (scale, clock) = (self.scale?, self.clock?);
        Some(SpanMoments {
            begin: clock.moment(scale, span.begin)?,
            end: clock.moment(scale, span.end)?,
        })
    }

    /// Когда видеокарта закончила отправку целиком, вместе с работой без подписи: последний проход бывает не последним
    /// её делом. `None`: краёв не отмечали или драйвер не связывает свои часы с процессорными.
    pub fn finished(&self) -> Option<CardMoment> {
        self.clock?.moment(self.scale?, self.whole?.end)
    }

    /// Сколько времени заняли измеренные проходы. Перекрытия считаются один раз.
    pub fn busy(&self) -> Duration {
        self.scale
            .map(|scale| covered(scale, &self.spans))
            .unwrap_or_default()
    }
}

/// Сколько времени видеокарта была занята хоть одним проходом из замеров разных полос: одновременная работа
/// считается один раз, а проходы без времени ([`Timing::unmeasured`]) сюда не входят. `None`: отметки разных полос
/// сравнивать нельзя, драйвер не обещает им общих часов.
pub fn busy_together<'a>(timings: impl IntoIterator<Item = &'a Timing>) -> Option<Duration> {
    let mut scale: Option<TickScale> = None;
    let mut spans = Vec::new();
    for timing in timings
        .into_iter()
        .filter(|timing| !timing.spans.is_empty())
    {
        // Общие часы у всех очередей обещает то же расширение, что сводит их с процессором.
        timing.clock?;
        let own = timing.scale?;
        scale = Some(scale.map_or(own, |scale| scale.common(own)));
        spans.extend(&timing.spans);
    }
    Some(scale.map_or(Duration::ZERO, |scale| covered(scale, spans)))
}

/// Длина объединения отрезков.
fn covered<'a>(scale: TickScale, spans: impl IntoIterator<Item = &'a Span>) -> Duration {
    let mut spans = spans.into_iter().peekable();
    let Some(origin) = spans.peek().map(|span| span.begin) else {
        return Duration::ZERO;
    };
    let mut pieces: Vec<_> = spans
        .map(|span| [span.begin, span.end].map(|tick| scale.distance(origin, tick)))
        .collect();
    pieces.sort_unstable();
    let mut total = 0;
    let mut reached = i64::MIN;
    for [begin, end] in pieces {
        total += (end - begin.max(reached)).max(0);
        reached = reached.max(end);
    }
    scale.duration(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(lane: Lane, spans: &[(u64, u64)], clock: Option<ClockMatch>) -> Timing {
        Timing {
            submission: Submission { lane, number: 1 },
            sent: Instant::now(),
            spans: spans
                .iter()
                .map(|(begin, end)| Span {
                    label: "проход".into(),
                    begin: *begin,
                    end: *end,
                    milliseconds: 0.0,
                })
                .collect(),
            unmeasured: 0,
            whole: None,
            scale: TickScale::new(1000.0, 40),
            clock,
        }
    }

    #[test]
    fn overlapping_work_is_counted_once() {
        // Второй проход внутри первого, третий начался до конца первого, четвёртый стоит отдельно.
        let one = timing(
            Lane::Picture,
            &[(100, 200), (120, 150), (190, 230), (300, 310)],
            None,
        );
        assert_eq!(one.busy(), Duration::from_micros(140));
    }

    #[test]
    fn lanes_without_common_clocks_are_not_compared() {
        let spans = [(0, 10)];
        let apart = [
            timing(Lane::Picture, &spans, None),
            timing(Lane::Background, &spans, None),
        ];
        assert_eq!(busy_together(&apart), None);
        assert_eq!(busy_together(&[]), Some(Duration::ZERO));
    }
}
