//! Рисование формы волны: одно правило для карточек библиотеки и клипов таймлайна.
use crate::media::payload::Waveform;
use egui::{Color32, Mesh, Painter, Pos2, Rect};

/// Доля высоты, которую занимает самый громкий звук.
const LOUDEST_SHARE: f32 = 0.92;
/// Тишина видна тонкой линией: клип не должен выглядеть пустым.
const SILENCE_HEIGHT: f32 = 1.0;

/// Какой кусок файла изображает прямоугольник, в секундах источника.
/// У клипа, который идёт назад, начало позже конца.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SourceSpan {
    pub(super) start: f64,
    pub(super) end: f64,
}

impl SourceSpan {
    pub(super) fn whole(waveform: &Waveform) -> Self {
        Self {
            start: 0.0,
            end: waveform.range().duration().as_secs_f64(),
        }
    }
}

/// Рисует волну столбиками в один пиксель. Стоимость зависит от видимой ширины,
/// а не от длины файла, поэтому часовая запись рисуется так же быстро, как короткая.
pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    waveform: &Waveform,
    span: SourceSpan,
    gain: f32,
    color: Color32,
) {
    let visible = rect.intersect(painter.clip_rect());
    if !visible.is_positive() || span.end == span.start {
        return;
    }
    let step = 1.0 / painter.pixels_per_point();
    let columns = (visible.width() / step).ceil() as usize;
    let seconds_per_point = (span.end - span.start) / f64::from(rect.width());
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(columns * 4);
    mesh.reserve_triangles(columns * 2);
    for column in 0..columns {
        let left = visible.left() + column as f32 * step;
        let start = span.start + f64::from(left - rect.left()) * seconds_per_point;
        let end = start + f64::from(step) * seconds_per_point;
        let loudness = peak_between(waveform, start.min(end), start.max(end));
        let half =
            ((loudness * gain).min(1.0) * rect.height() * LOUDEST_SHARE).max(SILENCE_HEIGHT) / 2.0;
        mesh.add_colored_rect(
            Rect::from_min_max(
                Pos2::new(left, rect.center().y - half),
                Pos2::new(left + step, rect.center().y + half),
            ),
            color,
        );
    }
    painter.add(mesh);
}

/// Самый громкий момент между двумя секундами файла.
fn peak_between(waveform: &Waveform, start: f64, end: f64) -> f32 {
    let peaks = waveform.peaks();
    let length = waveform.range().duration().as_secs_f64();
    if peaks.is_empty() || length <= 0.0 || end <= 0.0 || start >= length {
        return 0.0;
    }
    let per_second = peaks.len() as f64 / length;
    let first = ((start.max(0.0) * per_second) as usize).min(peaks.len() - 1);
    let last = ((end * per_second).ceil() as usize).clamp(first + 1, peaks.len());
    peaks[first..last]
        .iter()
        .map(|peak| peak.max().max(-peak.min()))
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        media::payload::WaveformPeak,
        model::time::{Time, TimeRange},
    };

    fn waveform() -> Waveform {
        let end = Time::try_from_secs_f64(4.0).unwrap();
        Waveform::new(
            TimeRange::new(Time::ZERO, end).unwrap(),
            [0.1, 0.9, 0.2, 0.3]
                .map(|peak| WaveformPeak::new(-peak, peak))
                .to_vec(),
        )
    }

    #[test]
    fn a_column_never_loses_a_loud_moment_inside_it() {
        let waveform = waveform();
        assert_eq!(peak_between(&waveform, 0.0, 4.0), 0.9);
        assert_eq!(peak_between(&waveform, 2.0, 2.01), 0.2);
        assert_eq!(peak_between(&waveform, 3.5, 9.0), 0.3);
    }

    #[test]
    fn outside_the_file_is_silence() {
        let waveform = waveform();
        assert_eq!(peak_between(&waveform, -2.0, -1.0), 0.0);
        assert_eq!(peak_between(&waveform, 4.0, 5.0), 0.0);
    }

    #[test]
    fn an_hour_costs_as_much_as_the_visible_width() {
        let context = egui::Context::default();
        let hour = Time::try_from_secs_f64(3600.0).unwrap();
        let long = Waveform::new(
            TimeRange::new(Time::ZERO, hour).unwrap(),
            vec![WaveformPeak::new(-0.5, 0.5); 360_000],
        );
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(100.0, 20.0));
            let painter = ui.ctx().debug_painter().with_clip_rect(rect);
            let span = SourceSpan::whole(&long);
            paint(&painter, rect, &long, span, 1.0, Color32::WHITE);
        });
        output.textures_delta.clear();
        let vertices: usize = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => Some(mesh.vertices.len()),
                _ => None,
            })
            .sum();
        assert_eq!(vertices, 100 * 4);
    }
}
