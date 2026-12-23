//! Картинки плиток каталога. Плитку эффекта рисует он сам (`app/effect_tiles`), остальное —
//! условные рисунки: кадры пользователя сюда не попадают.

use crate::config::AppConfig;
use crate::library::{CreativeEntry, Shelves};
use crate::model::effects::{BuiltInEffect, BuiltInTransition, EffectTarget};
use crate::state::effect_tile::EffectTile;
use crate::theme::UNTINTED;
use crate::theme::shape::CARD_RADIUS;
use crate::theme::{SampleArt, SceneColors};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::letter_art;
use egui::epaint::RectShape;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, lerp, pos2, vec2};

pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    entry: CreativeEntry,
    shelves: Shelves<'_>,
    config: &AppConfig,
) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let art = &config.theme.sample;
    match entry {
        CreativeEntry::Title => text(&painter, rect, rect.center(), "Title", 18.0, config),
        CreativeEntry::TitleStyle(place) => {
            painter.rect_filled(rect, CARD_RADIUS, art.title);
            if let Some(template) = shelves.styles.get(place) {
                letter_art::style_sample(&painter, rect, &template.style, "My title");
            }
        }
        CreativeEntry::Subtitle => {
            scene(&painter, rect, art.day);
            let low = rect.center_bottom() - vec2(0.0, 10.0);
            painter.text(
                low,
                Align2::CENTER_CENTER,
                "Subtitle",
                FontId::proportional(10.0),
                art.ink,
            );
        }
        CreativeEntry::Effect { id, target } => {
            let effect = shelves.effects.effect(id);
            let tile = effect.and_then(|effect| shelves.tiles.get(&effect.fingerprint()));
            let sound = BuiltInEffect::from_key(id.as_str());
            match (tile, target, sound) {
                (Some(tile), ..) => paint_tile(&painter, rect, *tile, art),
                (None, EffectTarget::Sound, Some(effect)) => {
                    paint_sound(&painter, rect, effect, config);
                }
                (None, ..) => paint_unknown(&painter, rect, config),
            }
        }
        CreativeEntry::LutFile => {
            let third = rect.width() / 3.0;
            for (index, colors) in [art.day, art.dusk, recolored(art.day, warmer(art))]
                .into_iter()
                .enumerate()
            {
                let left = rect.left() + third * index as f32;
                let part = Rect::from_min_size(pos2(left, rect.top()), vec2(third, rect.height()));
                scene(&painter.with_clip_rect(part), rect, colors);
            }
        }
        CreativeEntry::Transition(transition) => paint_transition(&painter, rect, transition, art),
    }
}

fn text(painter: &Painter, rect: Rect, at: Pos2, label: &str, size: f32, config: &AppConfig) {
    painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
    painter.text(
        at,
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(size),
        config.theme.text_primary,
    );
}

fn scene(painter: &Painter, rect: Rect, colors: SceneColors) {
    painter.rect_filled(rect, CARD_RADIUS, colors.sky);
    let sun = rect.lerp_inside(vec2(0.72, 0.32));
    painter.circle_filled(sun, rect.height() * 0.15, colors.sun);
    painter.add(Shape::convex_polygon(
        vec![
            rect.lerp_inside(vec2(0.0, 0.75)),
            rect.lerp_inside(vec2(0.32, 0.45)),
            rect.lerp_inside(vec2(0.75, 0.85)),
            rect.right_bottom(),
            rect.left_bottom(),
        ],
        colors.hill,
        Stroke::NONE,
    ));
}

fn recolored(colors: SceneColors, change: impl Fn(Color32) -> Color32) -> SceneColors {
    SceneColors {
        sky: change(colors.sky),
        sun: change(colors.sun),
        hill: change(colors.hill),
    }
}

/// Перекрашивает в сторону тёплого светофильтра.
fn warmer(art: &SampleArt) -> impl Fn(Color32) -> Color32 {
    let filter = art.warm_filter;
    move |color| color.lerp_to_gamma(filter, 0.4)
}

/// Картинка, которую нарисовал сам эффект.
fn paint_tile(painter: &Painter, rect: Rect, tile: EffectTile, art: &SampleArt) {
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let show = |painter: &Painter, texture| {
        let shape = RectShape::filled(rect, CARD_RADIUS, UNTINTED);
        painter.add(shape.with_texture(texture, whole));
    };
    painter.rect_filled(rect, CARD_RADIUS, art.shade);
    show(painter, tile.after);
    if let Some(before) = tile.before {
        let left = Rect::from_min_max(rect.min, rect.center_bottom());
        show(
            &painter.with_clip_rect(left.intersect(painter.clip_rect())),
            before,
        );
        divider(painter, rect, art);
    }
}

/// Картинки ещё нет: эффект рисуется, проверяется или рисовать его не вышло.
fn paint_unknown(painter: &Painter, rect: Rect, config: &AppConfig) {
    let art = &config.theme.sample;
    scene(painter, rect, art.day);
    let sign = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
    draw_icon(painter, sign, IconKind::Effects, art.ink);
}

/// Кривая того, что звуковой эффект делает со звуком. Картинку рисует сам эффект.
fn paint_sound(painter: &Painter, rect: Rect, effect: BuiltInEffect, config: &AppConfig) {
    match effect {
        BuiltInEffect::Equalizer => curve(painter, rect, config, |x| {
            0.5 - 0.28 * (x * std::f32::consts::TAU).sin()
        }),
        BuiltInEffect::Compressor => curve(painter, rect, config, |x| {
            // Ниже порога громкость растёт как была, выше — намного медленнее.
            0.88 - x.min(0.5) * 1.1 - (x - 0.5).max(0.0) * 0.25
        }),
        BuiltInEffect::HighPass => {
            curve(painter, rect, config, |x| {
                0.85 - 0.55 * smooth(x, 0.15, 0.45)
            });
        }
        BuiltInEffect::LowPass => {
            curve(painter, rect, config, |x| {
                0.3 + 0.55 * smooth(x, 0.55, 0.85)
            });
        }
        BuiltInEffect::NoiseReduction => curve(painter, rect, config, |x| {
            let noise = if x < 0.5 { 0.22 } else { 0.04 };
            0.5 + noise * (x * 90.0).sin() * (x * 37.0).cos()
        }),
        _ => paint_unknown(painter, rect, config),
    }
}

/// Плавный подъём от 0 до 1 между двумя отметками.
fn smooth(x: f32, from: f32, to: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn divider(painter: &Painter, rect: Rect, art: &SampleArt) {
    painter.vline(rect.center().x, rect.y_range(), Stroke::new(1.0, art.ink));
}

/// Кривая звукового эффекта: `height` отвечает долей высоты сверху вниз.
fn curve(painter: &Painter, rect: Rect, config: &AppConfig, height: impl Fn(f32) -> f32) {
    const POINTS: usize = 60;
    painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
    let points = (0..=POINTS)
        .map(|index| {
            let x = index as f32 / POINTS as f32;
            rect.lerp_inside(vec2(x, height(x)))
        })
        .collect();
    painter.add(Shape::line(
        points,
        Stroke::new(1.5, config.theme.text_primary),
    ));
}

/// Размытая сцена: солнце и холм расплываются слоями.
fn blurred(painter: &Painter, rect: Rect, colors: SceneColors) {
    painter.rect_filled(rect, CARD_RADIUS, colors.sky);
    for layer in 0..6u8 {
        let spread = lerp(1.9..=0.5, f32::from(layer) / 5.0);
        let sun = rect.lerp_inside(vec2(0.72, 0.32));
        painter.circle_filled(
            sun,
            rect.height() * 0.15 * spread,
            colors.sun.gamma_multiply(0.25),
        );
        let hill = rect.lerp_inside(vec2(0.35, 1.0));
        painter.circle_filled(
            hill,
            rect.height() * 0.45 * spread,
            colors.hill.gamma_multiply(0.3),
        );
    }
}

/// Переход на середине пути: уходит день, приходят сумерки.
fn paint_transition(painter: &Painter, rect: Rect, transition: BuiltInTransition, art: &SampleArt) {
    let half = |from: f32, to: f32| {
        Rect::from_min_max(
            rect.lerp_inside(vec2(from, 0.0)),
            rect.lerp_inside(vec2(to, 1.0)),
        )
    };
    let shifted = |by: Vec2| rect.translate(by * rect.size());
    let blend = |other: Color32, share: f32| {
        let mix = |a: Color32, b: Color32| a.lerp_to_gamma(b, 0.5).lerp_to_gamma(other, share);
        SceneColors {
            sky: mix(art.day.sky, art.dusk.sky),
            sun: mix(art.day.sun, art.dusk.sun),
            hill: mix(art.day.hill, art.dusk.hill),
        }
    };
    match transition {
        BuiltInTransition::CrossDissolve => scene(painter, rect, blend(art.shade, 0.0)),
        BuiltInTransition::FadeThroughBlack => scene(painter, rect, blend(art.shade, 0.7)),
        BuiltInTransition::FadeThroughWhite => scene(painter, rect, blend(art.ink, 0.7)),
        BuiltInTransition::WipeLeft | BuiltInTransition::WipeRight => {
            let incoming = if transition == BuiltInTransition::WipeLeft {
                half(0.5, 1.0)
            } else {
                half(0.0, 0.5)
            };
            scene(painter, rect, art.day);
            scene(&painter.with_clip_rect(incoming), rect, art.dusk);
            divider(painter, rect, art);
        }
        BuiltInTransition::SlideLeft | BuiltInTransition::SlideRight => {
            let from = if transition == BuiltInTransition::SlideLeft {
                0.5
            } else {
                -0.5
            };
            scene(painter, shifted(vec2(-from, 0.0)), art.day);
            scene(painter, shifted(vec2(from, 0.0)), art.dusk);
        }
        BuiltInTransition::PushUp => {
            scene(painter, shifted(vec2(0.0, -0.5)), art.day);
            scene(painter, shifted(vec2(0.0, 0.5)), art.dusk);
        }
        BuiltInTransition::CircleOpen => {
            scene(painter, rect, art.day);
            painter.circle_filled(rect.center(), rect.height() * 0.34, art.dusk.sky);
            painter.circle_stroke(
                rect.center(),
                rect.height() * 0.34,
                Stroke::new(1.0, art.ink),
            );
        }
        BuiltInTransition::ZoomIn => {
            scene(painter, rect, art.day);
            scene(painter, rect.shrink2(rect.size() * 0.22), art.dusk);
        }
        BuiltInTransition::Blur => blurred(painter, rect, blend(art.shade, 0.0)),
    }
}
