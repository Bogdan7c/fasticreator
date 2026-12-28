//! Картинки плиток каталога. Плитку эффекта рисует он сам (`app/effect_tiles`), остальное —
//! условные рисунки: кадры пользователя сюда не попадают.

use super::{chart_art, creative::TileSource, sound_art, world_art};
use crate::config::AppConfig;
use crate::library::{CreativeEntry, Shelves};
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::shape::ShapeKind;
use crate::model::simulation::ParticlePreset;
use crate::model::sound_nodes;
use crate::state::effect_tile::{EffectTile, TileKey};
use crate::theme::UNTINTED;
use crate::theme::shape::{CARD_RADIUS, LARGE_ICON};
use crate::theme::{SampleArt, SceneColors};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::{letter_art, particle_art, shape_art};
use egui::epaint::RectShape;
use egui::{
    Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2,
};
use property::Id;

/// Поле вокруг фигуры на плитке, доля её высоты.
const SHAPE_MARGIN: f32 = 0.2;

pub(super) fn paint(
    painter: &Painter,
    rect: Rect,
    entry: CreativeEntry,
    source: TileSource<'_>,
    config: &AppConfig,
) {
    let shelves = source.shelves;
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
        CreativeEntry::Shape(kind) => {
            painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
            let room = rect.shrink(rect.height() * SHAPE_MARGIN);
            shape_art::paint(&painter, room, kind, config.theme.text_primary);
        }
        CreativeEntry::Particles(id) => {
            painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
            if let Some(preset) = ParticlePreset::find(id) {
                particle_art::paint(&painter, rect, preset, config.theme.text_primary);
            }
        }
        CreativeEntry::World(piece) => {
            painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
            world_art::paint(&painter, rect, piece, config);
        }
        CreativeEntry::Chart(kind) => {
            painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
            let room = rect.shrink(rect.height() * SHAPE_MARGIN);
            chart_art::paint(&painter, room, kind, config);
        }
        CreativeEntry::Instrument(kind) => sound_art::instrument(&painter, rect, kind, config),
        CreativeEntry::Counter => text(&painter, rect, rect.center(), "12 500", 18.0, config),
        CreativeEntry::Drawing(compound) => {
            let mut drawings = shelves.drawings.iter();
            let known = drawings.find(|drawing| drawing.compound == compound);
            let key = known.map(|drawing| TileKey::Drawing(drawing.print));
            match key.and_then(|key| source.pictures.get(&key)) {
                Some(drawn) => paint_effect(&painter, rect, Some(drawn), config),
                None => {
                    painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
                    let room = rect.shrink(rect.height() * SHAPE_MARGIN);
                    shape_art::paint(
                        &painter,
                        room,
                        ShapeKind::Drawing,
                        config.theme.text_primary,
                    );
                }
            }
        }
        CreativeEntry::Template(key) => {
            let template = shelves
                .template(key)
                .and_then(|it| it.content.as_ref().ok());
            let tile = template.map(|it| TileKey::Template(it.mark));
            match tile.and_then(|tile| source.pictures.get(&tile)) {
                Some(drawn) => paint_effect(&painter, rect, Some(drawn), config),
                // Картинка ещё рисуется, или файл не прочёлся: об этом говорит знак в углу.
                None => {
                    painter.rect_filled(rect, CARD_RADIUS, config.theme.field_bg);
                }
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
            match (target, BuiltInEffect::from_key(id.as_str())) {
                (EffectTarget::Sound, Some(effect)) => paint_sound(&painter, rect, effect, config),
                (EffectTarget::Sound, None) if sound_nodes::effect(id).is_some() => {
                    sound_art::effect(&painter, rect, id, config);
                }
                _ => paint_own(&painter, rect, effect_key(shelves, id), source, config),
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
        CreativeEntry::Transition(id) => {
            paint_own(&painter, rect, effect_key(shelves, id), source, config);
        }
        CreativeEntry::Lut(key) => {
            paint_own(&painter, rect, Some(TileKey::Lut(key)), source, config);
        }
    }
}

fn effect_key(shelves: Shelves<'_>, id: Id) -> Option<TileKey> {
    let effect = shelves.effects.effect(id)?;
    Some(TileKey::Effect(effect.fingerprint()))
}

fn paint_own(
    painter: &Painter,
    rect: Rect,
    key: Option<TileKey>,
    source: TileSource<'_>,
    config: &AppConfig,
) {
    let drawn = key.and_then(|key| source.pictures.get(&key));
    paint_effect(painter, rect, drawn, config);
}

/// Картинка, которую нарисовал сам эффект или таблица; пока её нет — значок.
pub fn paint_effect(painter: &Painter, rect: Rect, drawn: Option<&EffectTile>, config: &AppConfig) {
    match drawn {
        Some(EffectTile::Drawn { before, after }) => {
            paint_tile(painter, rect, *before, *after, &config.theme.sample);
        }
        Some(EffectTile::Refused(_)) | None => paint_unknown(painter, rect, config),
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

/// `before` закрывает левую половину: слева картинка без эффекта.
fn paint_tile(
    painter: &Painter,
    rect: Rect,
    before: Option<TextureId>,
    after: TextureId,
    art: &SampleArt,
) {
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let show = |painter: &Painter, texture| {
        let shape = RectShape::filled(rect, CARD_RADIUS, UNTINTED);
        painter.add(shape.with_texture(texture, whole));
    };
    painter.rect_filled(rect, CARD_RADIUS, art.shade);
    show(painter, after);
    if let Some(before) = before {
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
    let sign = Rect::from_center_size(rect.center(), Vec2::splat(LARGE_ICON));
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
