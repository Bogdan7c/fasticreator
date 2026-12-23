//! Картинки плиток каталога: одна и та же нарисованная сцена, изменённая каждым эффектом.
//!
//! Это условные рисунки, а не обработка видео: кадры пользователя сюда не попадают.

use crate::config::AppConfig;
use crate::library::{CreativeEntry, Shelves};
use crate::model::effects::{BuiltInEffect, BuiltInTransition};
use crate::theme::shape::CARD_RADIUS;
use crate::theme::{SampleArt, SceneColors};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::letter_art;
use egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, Vec2, lerp, pos2, vec2,
};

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
        CreativeEntry::Effect { id, .. } => match BuiltInEffect::from_key(id.as_str()) {
            Some(effect) => paint_effect(&painter, rect, effect, config),
            None => paint_own(&painter, rect, config),
        },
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

fn gray(color: Color32) -> Color32 {
    let level =
        f32::from(color.r()) * 0.21 + f32::from(color.g()) * 0.72 + f32::from(color.b()) * 0.07;
    Color32::from_gray(level as u8)
}

/// Перекрашивает в сторону тёплого светофильтра.
fn warmer(art: &SampleArt) -> impl Fn(Color32) -> Color32 {
    let filter = art.warm_filter;
    move |color| color.lerp_to_gamma(filter, 0.4)
}

fn contrasted(color: Color32) -> Color32 {
    let push = |value: u8| ((f32::from(value) - 128.0) * 1.7 + 128.0).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(push(color.r()), push(color.g()), push(color.b()))
}

/// Эффект из папки: своего рисунка у него нет.
fn paint_own(painter: &Painter, rect: Rect, config: &AppConfig) {
    let art = &config.theme.sample;
    scene(painter, rect, art.day);
    let sign = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
    draw_icon(painter, sign, IconKind::Effects, art.ink);
}

fn paint_effect(painter: &Painter, rect: Rect, effect: BuiltInEffect, config: &AppConfig) {
    let art = &config.theme.sample;
    match effect {
        BuiltInEffect::GaussianBlur => blurred(painter, rect, art.day),
        BuiltInEffect::Sharpen => {
            scene(painter, rect, recolored(art.day, contrasted));
            let sun = rect.lerp_inside(vec2(0.72, 0.32));
            painter.circle_stroke(sun, rect.height() * 0.15, Stroke::new(1.0, art.ink));
        }
        BuiltInEffect::Denoise => {
            scene(painter, rect, art.day);
            // Левая половина — с зерном, правая — очищенная.
            for index in 0..70u32 {
                let spot = vec2(
                    (index * 37 % 100) as f32 / 200.0,
                    (index * 61 % 100) as f32 / 100.0,
                );
                let shade = art.ink.gamma_multiply_u8(40 + (index % 3) as u8 * 40);
                painter.circle_filled(rect.lerp_inside(spot), 0.8, shade);
            }
            divider(painter, rect, art);
        }
        BuiltInEffect::ChromaKey => {
            painter.rect_filled(rect, CARD_RADIUS, art.green_screen);
            let body = rect.lerp_inside(vec2(0.5, 1.05));
            painter.circle_filled(body, rect.height() * 0.42, art.dusk.hill);
            let head = rect.lerp_inside(vec2(0.5, 0.42));
            painter.circle_filled(head, rect.height() * 0.2, art.face);
        }
        BuiltInEffect::Vignette => {
            scene(painter, rect, art.day);
            vignette(painter, rect, art);
        }
        BuiltInEffect::FlipHorizontal | BuiltInEffect::FlipVertical => {
            scene(painter, rect, art.day);
            let axis = if effect == BuiltInEffect::FlipHorizontal {
                Vec2::X
            } else {
                Vec2::Y
            };
            let reach = axis * rect.height() * 0.32;
            for side in [reach, -reach] {
                painter.arrow(rect.center() + side * 0.2, side, Stroke::new(1.5, art.ink));
            }
        }
        BuiltInEffect::ColorAdjust => {
            scene(painter, rect, art.day);
            let right = Rect::from_min_max(rect.center_top(), rect.max);
            scene(
                &painter.with_clip_rect(right),
                rect,
                recolored(art.day, contrasted),
            );
            divider(painter, rect, art);
        }
        BuiltInEffect::Tint => scene(painter, rect, recolored(art.day, warmer(art))),
        BuiltInEffect::Monochrome => scene(painter, rect, recolored(art.day, gray)),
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

/// Затемнение от краёв к середине: по треугольнику на каждую сторону.
fn vignette(painter: &Painter, rect: Rect, art: &SampleArt) {
    let mut mesh = Mesh::default();
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for corner in corners {
        mesh.colored_vertex(corner, art.shade.gamma_multiply_u8(230));
    }
    mesh.colored_vertex(rect.center(), Color32::TRANSPARENT);
    for side in 0..4u32 {
        mesh.add_triangle(side, (side + 1) % 4, 4);
    }
    painter.add(Shape::mesh(mesh));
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
