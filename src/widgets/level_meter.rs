//! Индикатор громкости: полоски левого и правого каналов с задержанным пиком.
//!
//! Полоска взлетает сразу, а опускается плавно, как стрелка прибора: иначе она мелькала бы
//! быстрее, чем успевает глаз. Черта держит самое громкое место ещё немного дольше.

use crate::config::AppConfig;
use crate::model::volume_scale::{peak_db, share_of_db};
use crate::widgets::deadline::wake_after;
use egui::{Color32, Context, Id, Painter, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use std::time::Duration;

/// Размер индикатора в строке транспорта.
const SIZE: Vec2 = Vec2::new(56.0, 11.0);
/// Толщина одной полоски: между двумя остаётся просвет.
const BAR_HEIGHT: f32 = 4.5;
const HOLD_MARK: f32 = 1.5;
/// Тише этого уровня полоска пуста.
const FLOOR_DB: f64 = -60.0;
/// С этого уровня звук близок к искажению.
const LOUD_DB: f64 = -6.0;
/// На этом уровне и выше звук искажается.
const CLIP_DB: f64 = -0.1;
/// Полоска опускается на столько децибел за секунду.
const FALL_PER_SECOND: f64 = 26.0;
const HOLD_SECONDS: f64 = 1.2;
/// Как часто перерисовывать опускающуюся полоску, когда больше ничего не происходит.
const FALL_REPAINT: Duration = Duration::from_millis(33);
/// Меньшая работа ограничителя не слышна.
const AUDIBLE_REDUCTION_DB: f32 = 0.1;

/// Один канал: полоска и черта над ней, в децибелах.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterChannel {
    level: f64,
    held: f64,
    held_at: f64,
}

/// Что индикатор показывает сейчас.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeterReading {
    channels: [MeterChannel; 2],
    at: f64,
}

impl MeterReading {
    fn silent(now: f64) -> Self {
        let silent = MeterChannel {
            level: FLOOR_DB,
            held: FLOOR_DB,
            held_at: now,
        };
        Self {
            channels: [silent; 2],
            at: now,
        }
    }

    /// Показания в момент `now`, когда звук дошёл до `peaks`.
    fn followed_by(self, peaks: [f32; 2], now: f64) -> Self {
        let fall = (now - self.at).max(0.0) * FALL_PER_SECOND;
        let mut next = self;
        next.at = now;
        for (channel, peak) in next.channels.iter_mut().zip(peaks) {
            let heard = peak_db(peak).max(FLOOR_DB);
            channel.level = (channel.level - fall).max(heard);
            if channel.level >= channel.held {
                channel.held = channel.level;
                channel.held_at = now;
            } else if now - channel.held_at > HOLD_SECONDS {
                channel.held = (channel.held - fall).max(channel.level);
            }
        }
        next
    }

    fn is_falling(&self) -> bool {
        self.channels.iter().any(|channel| channel.held > FLOOR_DB)
    }
}

/// Ведёт индикатор `id` за звуком и просит кадры, пока полоска не опустится.
pub fn follow_level(ctx: &Context, id: Id, peaks: [f32; 2]) -> MeterReading {
    let now = ctx.input(|input| input.time);
    let before = ctx.data(|data| data.get_temp::<MeterReading>(id));
    let reading = before
        .unwrap_or_else(|| MeterReading::silent(now))
        .followed_by(peaks, now);
    ctx.data_mut(|data| data.insert_temp(id, reading));
    if reading.is_falling() {
        wake_after(ctx, FALL_REPAINT);
    }
    reading
}

/// Куда растёт полоска.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterAxis {
    Rightward,
    Upward,
}

/// Рисует две полоски в `rect` на шкале ползунка громкости: уровень и ползунок читаются вместе.
pub fn paint_beside_fader(
    painter: &Painter,
    rect: Rect,
    axis: MeterAxis,
    reading: &MeterReading,
    config: &AppConfig,
) {
    paint(painter, rect, axis, reading, share_of_db, config);
}

fn paint(
    painter: &Painter,
    rect: Rect,
    axis: MeterAxis,
    reading: &MeterReading,
    share: impl Fn(f64) -> f32,
    config: &AppConfig,
) {
    let across = match axis {
        MeterAxis::Rightward => rect.height(),
        MeterAxis::Upward => rect.width(),
    };
    let thickness = (across * BAR_HEIGHT / SIZE.y).max(1.0);
    for (channel, side) in reading.channels.iter().zip([0.0, across - thickness]) {
        let (track, part): (Rect, &dyn Fn(f32, f32) -> Rect) = match axis {
            MeterAxis::Rightward => {
                let track = Rect::from_min_size(
                    rect.min + Vec2::new(0.0, side),
                    Vec2::new(rect.width(), thickness),
                );
                (track, &move |from, to| {
                    let x = |share: f32| track.left() + track.width() * share;
                    Rect::from_x_y_ranges(x(from)..=x(to), track.y_range())
                })
            }
            MeterAxis::Upward => {
                let track = Rect::from_min_size(
                    rect.min + Vec2::new(side, 0.0),
                    Vec2::new(thickness, rect.height()),
                );
                (track, &move |from, to| {
                    let y = |share: f32| track.bottom() - track.height() * share;
                    Rect::from_x_y_ranges(track.x_range(), y(to)..=y(from))
                })
            }
        };
        painter.rect_filled(track, 1.0, config.theme.slider_track);
        let level = share(channel.level);
        if level > 0.0 {
            painter.rect_filled(part(0.0, level), 1.0, level_color(channel.level, config));
        }
        let held = share(channel.held);
        if held > 0.0 {
            let length = track.width().max(track.height());
            let mark = part((held - HOLD_MARK / length).max(0.0), held);
            painter.rect_filled(mark, 0.0, level_color(channel.held, config));
        }
    }
}

/// Показывает пики каналов общего выхода: 1.0 — предел цифрового звука.
/// `reduction_db` — на сколько прямо сейчас убавлено, чтобы звук не хрипел.
pub fn level_meter(ui: &mut Ui, peaks: [f32; 2], reduction_db: f32, config: &AppConfig) {
    let (rect, response) = ui.allocate_exact_size(SIZE, Sense::hover());
    let reading = follow_level(ui.ctx(), response.id, peaks);
    let painter = ui.painter();
    paint(
        painter,
        rect,
        MeterAxis::Rightward,
        &reading,
        filled_share,
        config,
    );
    let louder = peak_db(peaks[0].max(peaks[1]));
    let mut text = if louder <= FLOOR_DB {
        "Audio level: silence".to_owned()
    } else {
        format!("Audio level: {louder:.0} dB")
    };
    if reduction_db > AUDIBLE_REDUCTION_DB {
        text += &format!("\nToo loud: turned down by {reduction_db:.1} dB");
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ProgressIndicator, true, &text));
    response.on_hover_text(text);
}

/// Какая доля полоски в транспорте закрашена: шкала там без запаса над нулём.
fn filled_share(db: f64) -> f32 {
    (1.0 - db / FLOOR_DB).clamp(0.0, 1.0) as f32
}

fn level_color(db: f64, config: &AppConfig) -> Color32 {
    match db {
        level if level >= CLIP_DB => config.theme.conflict,
        level if level >= LOUD_DB => config.theme.level_loud,
        _ => config.theme.level_normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_goes_from_silence_to_the_digital_limit() {
        let share = |peak| filled_share(peak_db(peak));
        assert_eq!(share(0.0), 0.0);
        assert_eq!(share(1.0), 1.0);
        // −20 дБ — треть шкалы от её верха.
        assert!((share(0.1) - 2.0 / 3.0).abs() < 1e-3);
        assert_eq!(share(4.0), 1.0, "перегрузка не выходит за полоску");
    }

    #[test]
    fn dangerous_levels_change_colour() {
        let config = AppConfig::default();
        let color = |peak| level_color(peak_db(peak), &config);
        assert_eq!(color(0.1), config.theme.level_normal);
        assert_eq!(color(0.7), config.theme.level_loud);
        assert_eq!(color(1.0), config.theme.conflict);
    }

    /// Щелчок виден глазу: полоска опускается плавно, а черта ещё держит самое громкое место.
    #[test]
    fn a_click_jumps_up_at_once_and_falls_slowly() {
        let start = MeterReading::silent(0.0);
        let loud = start.followed_by([1.0, 0.0], 0.0);
        assert_eq!((loud.channels[0].level, loud.channels[0].held), (0.0, 0.0));
        assert_eq!(loud.channels[1].level, FLOOR_DB, "каналы не смешиваются");
        let later = loud.followed_by([0.0; 2], 1.0);
        assert_eq!(later.channels[0].level, -FALL_PER_SECOND);
        assert_eq!(later.channels[0].held, 0.0);
        let mut silent = later;
        for step in 1..200 {
            silent = silent.followed_by([0.0; 2], 1.0 + f64::from(step) * 0.033);
        }
        assert!(
            !silent.is_falling(),
            "в тишине индикатор больше не просит кадров"
        );
    }
}
