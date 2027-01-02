//! Плитка над картинкой: лица обведены сразу, предмет или поверхность загорается под рукой.
use super::{
    canvas::{CanvasPlacement, ViewportTransform},
    hint, object_canvas,
    track_canvas::Brush,
};
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::hand::hand_modifiers;
use crate::{
    config::AppConfig,
    library::{CreativeEntry, DraggedMaterial},
    model::{
        effects::EffectTarget,
        mask::MaskVector,
        media::MediaKind,
        project::{Material, Project},
    },
    state::{
        UiState,
        aim::{Aim, AimTool, Cargo, FoundFace, Hand, Target},
        surface_search::SurfacePhase,
    },
};
use egui::{
    Align2, Context, DragAndDrop, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};
use std::f32::consts::TAU;

/// Точек в овале: на глаз он уже гладкий.
const OVAL_POINTS: usize = 48;
/// Лица, над которыми руки нет, обведены тоньше и бледнее.
const QUIET_LINE: f32 = 1.5;
const QUIET: f32 = 0.7;
const GLOW: f32 = 0.22;
/// Подпись стоит над рукой: под ней едет сама плитка.
const LABEL_LIFT: f32 = 26.0;
const LABEL_MARGIN: Vec2 = Vec2::new(10.0, 5.0);

/// Как картинку зовут чтецы экрана, пока над ней что-то несут.
pub(crate) const LANDING: &str = "Drop on the picture";
/// Брошенное встаёт на таймлайн, под руку и возле цели, а путь за ней ищут следом.
const LEADS_TO: &[&str] = &[
    "clip.connect",
    "clip.insert",
    "effect.add",
    "material.place",
    "clip.set_look",
    "tracking.attach",
    "tracking.object.search",
];

const HINT: &str = "Drop on a face or an object to make it follow";
const EFFECT_HINT: &str = "Drop on a face or an object to change only it";
const ON_SURFACE: &str = "Drop on a flat surface to lay it there";
const NO_OBJECTS: &str = "Download the object network in Settings to pick objects, not only faces";
const NO_SURFACES: &str = "Download the surface network in Settings to lay things on surfaces";

/// Отвечает, несут ли что-нибудь над картинкой: тогда остальным инструментам холста делать нечего.
pub(super) fn show(
    ui: &Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &Project,
    config: &AppConfig,
) -> bool {
    let carried = cargo(ui.ctx(), document);
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let pointer = pointer.filter(|pointer| placement.stage.contains(*pointer));
    let (Some(cargo), Some(pointer)) = (carried, pointer) else {
        state.aim.leave();
        return false;
    };
    let brush = Brush {
        painter: ui.painter().with_clip_rect(placement.stage),
        viewport,
        config,
    };
    let landing = ui.interact(placement.stage, ui.id().with("landing"), Sense::hover());
    landing.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, LANDING));
    let _ = landing.leads_to(LEADS_TO);
    let hand = Hand {
        cargo,
        at: brush.in_project(pointer),
        aim: aim_of(ui, &state.aim, cargo),
    };
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        state.aim.release(hand);
        return true;
    }
    state.aim.carry(hand);
    paint(&brush, &state.aim, hand);
    if let Some(label) = label(&state.aim, cargo) {
        paint_label(&brush, pointer, label);
    }
    let text = hint_for(&state.aim, hand);
    hint::paint(&brush.painter, placement.stage, &text, config);
    true
}

/// Что из библиотеки сейчас в руке. Звуку и переходам на картинке делать нечего, а таблицу из файла надо ещё выбрать.
fn cargo(context: &Context, document: &Project) -> Option<Cargo> {
    if let Some(entry) = DragAndDrop::payload::<CreativeEntry>(context) {
        return match *entry {
            // Графику из файла кладут на кадр так же, как любой составной клип.
            CreativeEntry::Drawing(compound) => Some(Cargo::Picture(Material::Compound(compound))),
            CreativeEntry::Title
            | CreativeEntry::Subtitle
            | CreativeEntry::TitleStyle(_)
            | CreativeEntry::Chart(_)
            | CreativeEntry::Counter
            | CreativeEntry::Shape(_)
            | CreativeEntry::Particles(_)
            | CreativeEntry::World(_)
            | CreativeEntry::Template(_) => Some(Cargo::Text(*entry)),
            CreativeEntry::Lut(_)
            | CreativeEntry::Effect {
                target: EffectTarget::Picture,
                ..
            } => Some(Cargo::Effect(*entry)),
            CreativeEntry::Effect { .. }
            | CreativeEntry::Instrument(_)
            | CreativeEntry::LutFile
            | CreativeEntry::Transition(_) => None,
        };
    }
    let material = DragAndDrop::payload::<DraggedMaterial>(context)?.0;
    let has_picture = match material {
        Material::Media(media) => document
            .media_source(media)?
            .streams()
            .has(MediaKind::Video),
        Material::Compound(compound) => {
            document.compound(compound)?.streams().has(MediaKind::Video)
        }
    };
    has_picture.then_some(Cargo::Picture(material))
}

/// `Shift` меняет предметы на поверхности и наоборот, `Alt` — просто положить. Эффекту поверхность не цель: его маска
/// на неё не ложится.
fn aim_of(ui: &Ui, tool: &AimTool, cargo: Cargo) -> Aim {
    let modifiers = ui.input(hand_modifiers);
    if modifiers.alt {
        Aim::Nothing
    } else if matches!(cargo, Cargo::Effect(_)) {
        Aim::Things
    } else if modifiers.shift != tool.prefers_surfaces {
        Aim::Surface
    } else {
        Aim::Things
    }
}

fn paint(brush: &Brush<'_>, tool: &AimTool, hand: Hand) {
    let target = tool.target();
    if hand.aim == Aim::Things {
        let taken = match target {
            Some(Target::Face(face)) => Some(face),
            _ => None,
        };
        for face in tool.faces.iter().filter(|face| Some(*face) != taken) {
            let theme = &brush.config.theme;
            let color = theme.overlay_text.gamma_multiply(QUIET);
            let line = Stroke::new(QUIET_LINE, color);
            brush
                .painter
                .add(egui::Shape::closed_line(oval(brush, face), line));
        }
    }
    match target {
        None => {}
        Some(Target::Face(face)) => {
            let points = oval(brush, face);
            let fill = brush.config.theme.accent.gamma_multiply(GLOW);
            let shape = egui::Shape::convex_polygon(points.clone(), fill, Stroke::NONE);
            brush.painter.add(shape);
            let mut line = points;
            line.extend(line.first().copied());
            brush.contour(line);
        }
        Some(Target::Object(object)) => object_canvas::paint_object(brush, object),
        Some(Target::Surface(surface)) => {
            brush.glow(&surface.on_frame.0.map(|corner| brush.on_screen(corner)));
        }
    }
}

/// Овал, вписанный в рамку лица, на экране.
fn oval(brush: &Brush<'_>, face: &FoundFace) -> Vec<Pos2> {
    let [first, second, third, fourth] = face.on_frame.0;
    let middle = first.plus(third).times(0.5);
    let across = second.minus(first).times(0.5);
    let down = fourth.minus(first).times(0.5);
    let point = |number: usize| -> MaskVector {
        let angle = number as f32 / OVAL_POINTS as f32 * TAU;
        let place = middle.plus(across.times(angle.cos()));
        place.plus(down.times(angle.sin()))
    };
    let points = (0..OVAL_POINTS).map(|number| brush.on_screen(point(number)));
    points.collect()
}

fn label(tool: &AimTool, cargo: Cargo) -> Option<&'static str> {
    let is_effect = matches!(cargo, Cargo::Effect(_));
    Some(match tool.target()? {
        Target::Face(_) if is_effect => "Only this face",
        Target::Object(_) if is_effect => "Only this object",
        Target::Face(_) => "Follow face",
        Target::Object(_) => "Follow object",
        Target::Surface(_) => "Lay on surface",
    })
}

fn paint_label(brush: &Brush<'_>, pointer: Pos2, text: &str) {
    let theme = &brush.config.theme;
    let font = FontId::proportional(12.0);
    let color = theme.text_primary;
    let text = brush.painter.layout_no_wrap(text.to_owned(), font, color);
    let middle = pointer - Vec2::new(0.0, LABEL_LIFT);
    let place = Align2::CENTER_CENTER.anchor_size(middle, text.size());
    let plate: Rect = place.expand2(LABEL_MARGIN);
    brush
        .painter
        .rect_filled(plate, plate.height() / 2.0, theme.surface_raised);
    brush.painter.galley(place.min, text, color);
}

fn hint_for(tool: &AimTool, hand: Hand) -> String {
    let is_effect = matches!(hand.cargo, Cargo::Effect(_));
    let (main, phase, missing, other) = match hand.aim {
        Aim::Nothing if is_effect => return "Drop it on the whole clip".to_owned(),
        Aim::Things if is_effect => (EFFECT_HINT, tool.objects.phase, NO_OBJECTS, None),
        Aim::Nothing => return "Drop it here".to_owned(),
        Aim::Things => (HINT, tool.objects.phase, NO_OBJECTS, Some("a surface")),
        Aim::Surface => (
            ON_SURFACE,
            tool.surfaces.phase,
            NO_SURFACES,
            Some("a face or an object"),
        ),
    };
    let keys = other.map_or_else(
        || "Alt: the whole clip".to_owned(),
        |other| format!("Shift: {other} · Alt: just place it"),
    );
    match phase {
        SurfacePhase::Looking { share } => {
            format!("{main} · Studying the frame… {:.0}%", share * 100.0)
        }
        SurfacePhase::Off => format!("{missing} · {keys}"),
        SurfacePhase::Ready | SurfacePhase::Failed => format!("{main} · {keys}"),
    }
}
