//! Время клипа в инспекторе: плавное появление, скорость и направление.

use super::rows::{
    Edits, Home, NumberEditor, NumberRowSpec, RIGHT_MARGIN, TypedRange, label_column, number_row,
    section_header,
};
use super::selection_view::{InspectorSelection, PropertyValue};
use super::speed_presets;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::media::{MediaKind, MediaSource};
use crate::model::project::{Clip, ClipFades, ClipMotion, Project, Speed};
use crate::model::speed_curve::{FrameFill, SPEED_RANGE, SoundPitch, SpeedRendering};
use crate::model::time::Time;
use crate::state::prepared::PreparedView;
use crate::widgets::chrome::SliderScale;
use crate::widgets::chrome::toggle_switch_with;
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed;
use crate::widgets::segmented::{self, segmented};
use egui::{Align, Layout, Ui, Vec2};

/// Скорость отображается и редактируется с точностью до сотых, поэтому `0.5x` не теряется.
const SPEED_STEP: f64 = 0.01;
const SPEED_DECIMALS: u8 = 2;
const FADE_STEP: f64 = 0.05;
const FADE_DECIMALS: u8 = 2;

/// Нарастание и затухание: у картинки это прозрачность, у звука — громкость.
pub(super) fn show_fades(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    if section_header(ui, config, "Fades", Some("Reset fades"), availability) {
        edits
            .commands
            .extend(selection.change_fades(|_| ClipFades::default()));
    }
    let longest = selection.shortest_duration().as_secs_f64() as f32;
    let mut row = |label, id_salt, read: fn(ClipFades) -> Time| {
        let spec = NumberRowSpec {
            label,
            id_salt,
            range: 0.0..=longest,
            typed: TypedRange::AsSlider,
            suffix: "s",
            decimals: FADE_DECIMALS,
            step: FADE_STEP,
            scale: SliderScale::Linear,
            home: Home::At(0.0),
        };
        let value = selection.clip_value(|clip| read(clip.fades()).as_secs_f64() as f32);
        let entered = number_row(ui, config, spec, value, availability, &mut edits.drag).value?;
        // Границы строки не пропускают ни отрицательных, ни бесконечных чисел.
        Time::try_from_secs_f64(f64::from(entered)).ok()
    };
    if let Some(length) = row("Fade in", "fade-in", ClipFades::fade_in) {
        let change = |fades: ClipFades| ClipFades::new(length, fades.fade_out());
        edits.commands.extend(selection.change_fades(change));
    }
    if let Some(length) = row("Fade out", "fade-out", ClipFades::fade_out) {
        let change = |fades: ClipFades| ClipFades::new(fades.fade_in(), length);
        edits.commands.extend(selection.change_fades(change));
    }
}

fn show_direction(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    const LABEL: &str = "Play backward";
    let reversed = selection.clip_value(|clip| clip.motion() == ClipMotion::Reverse);
    ui.horizontal(|row| {
        label_column(row, LABEL, config);
        let on = reversed == PropertyValue::Single(true);
        if toggle_switch_with(row, Selection::of(on), LABEL, availability, config).clicked() {
            edits.commands.extend(selection.set_reversed(!on));
        }
    });
}

/// Скорость хранится точно в `Speed`, UI преобразует только явно подтверждённый множитель.
///
/// Отдаёт правку ползунка отдельно: её считают от клипа, каким он был в начале протяжки.
pub(super) fn show_speed(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frames: FrameContext<'_>,
    availability: Availability,
    edits: &mut Edits,
) -> Option<EditorCommand> {
    if section_header(ui, config, "Speed", Some("Reset speed"), availability) {
        edits.commands.extend(selection.set_reversed(false));
        edits.commands.extend(selection.set_speed(Speed::NORMAL));
    }
    // Стоп-кадр длится сколько угодно: ни скорости, ни направления у него нет.
    if selection.clip_value(Clip::motion).single() == Some(&ClipMotion::Hold) {
        ui.colored_label(
            config.theme.text_secondary,
            "Still frame: trim the clip to change its length.",
        );
        return None;
    }
    deed::leading(ui, &["clip.set_reversed"], |ui| {
        show_direction(ui, config, selection, availability, edits)
    });
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Clip speed",
            id_salt: "speed",
            range: SPEED_RANGE,
            typed: TypedRange::AsSlider,
            suffix: "x",
            decimals: SPEED_DECIMALS,
            step: SPEED_STEP,
            scale: SliderScale::Logarithmic,
            home: Home::At(1.0),
        },
        selection.speed_multiplier(),
        availability,
        &mut edits.drag,
    );
    if let Some(preset) = speed_presets::show(ui, config, availability) {
        edits.commands.extend(selection.apply_speed_preset(preset));
    }
    deed::leading(ui, &["clip.set_speed_rendering"], |ui| {
        show_frames(ui, config, selection, frames, availability, edits)
    });
    show_pitch(ui, config, selection, availability, edits);
    let multiplier = row.value?;
    selection.set_overall_speed(match row.edited_with {
        NumberEditor::Slider => near_normal(multiplier),
        NumberEditor::Field => multiplier,
    })
}

/// Рядом с обычной скоростью ползунок к ней прилипает: иначе попасть в неё трудно. Число,
/// набранное руками, остаётся каким набрали.
fn near_normal(multiplier: f32) -> f32 {
    const PULL: f32 = 0.03;
    if (multiplier - 1.0).abs() < PULL {
        1.0
    } else {
        multiplier
    }
}

/// Что делать со звуком. У обычной скорости выбирать нечего.
fn show_pitch(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let has_sound = selection
        .clips()
        .any(|clip| clip.stream() == MediaKind::Audio);
    if !has_sound || !has_unusual_speed(selection) {
        return;
    }
    let pitch = selection.clip_value(|clip| clip.speed_rendering().pitch);
    let keeps = pitch.single() == Some(&SoundPitch::Keep);
    let is_clicked = ui
        .horizontal(|row| {
            const LABEL: &str = "Keep pitch";
            label_column(row, LABEL, config);
            toggle_switch_with(row, Selection::of(keeps), LABEL, availability, config)
                .on_hover_text(
                    "On: voices sound natural. Off: pitch follows speed, like a record player.",
                )
                .clicked()
        })
        .inner;
    if is_clicked {
        let pitch = if keeps {
            SoundPitch::FollowSpeed
        } else {
            SoundPitch::Keep
        };
        let change = |rendering: &mut SpeedRendering| rendering.pitch = pitch;
        edits
            .commands
            .extend(selection.change_speed_rendering(change));
    }
}

fn has_unusual_speed(selection: &InspectorSelection<'_>) -> bool {
    let is_normal = selection.clip_value(|clip| clip.speed().is_normal());
    is_normal.single() != Some(&true)
}

/// Что нужно знать о кадрах клипа.
#[derive(Clone, Copy)]
pub(super) struct FrameContext<'a> {
    pub(super) document: &'a Project,
    /// Как идёт рисование плавных кадров.
    pub(super) prepared: PreparedView,
}

impl FrameContext<'_> {
    /// Не хватает ли клипу своих кадров, чтобы заполнить кадры проекта: 30 в файле, 60 в проекте.
    fn lacks_frames(self, clip: &Clip) -> bool {
        // Частоты вроде 29,97 и 30 — одно и то же.
        const SAME_RATE: f64 = 0.99;
        let source = clip
            .media_source()
            .and_then(|id| self.document.media_source(id));
        let own = source.and_then(MediaSource::frame_rate);
        let wanted = self.document.settings().frame_rate().ratio().as_f64();
        own.is_some_and(|own| own.ratio().as_f64() < wanted * SAME_RATE)
    }
}

/// Чем заполнить моменты, на которые у файла нет кадра. Если такие не встречаются, выбирать нечего.
fn show_frames(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    context: FrameContext<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    // Составной клип рисуется заново на каждый кадр: повторять и смешивать в нём нечего.
    let mut pictures = selection
        .clips()
        .filter(|clip| clip.stream() == MediaKind::Video && clip.compound().is_none())
        .peekable();
    if pictures.peek().is_none() {
        return;
    }
    let is_unusual = has_unusual_speed(selection);
    if !is_unusual && !pictures.any(|clip| context.lacks_frames(clip)) {
        return;
    }
    let known = selection.clip_value(|clip| clip.speed_rendering().frames);
    let known = known.single().copied();
    let mut wanted = known;
    let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    let row = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Frames", config);
        let width = (row.available_width() - RIGHT_MARGIN).max(0.0);
        row.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
            if !availability.is_enabled() {
                place.disable();
            }
            let mut choices = vec![(Some(FrameFill::Repeat), "Repeat")];
            // На обычной скорости смешивать нечего: соседний кадр просто стоит дольше.
            if is_unusual || known == Some(FrameFill::Blend) {
                choices.push((Some(FrameFill::Blend), "Blend"));
            }
            choices.push((Some(FrameFill::Smooth), "Smooth"));
            segmented(place, &choices, &mut wanted, config);
        });
    });
    row.response.on_hover_text(
        "Repeat holds each frame. Blend mixes neighbors. Smooth draws the frames the camera missed.",
    );
    if let Some(frames) = wanted.filter(|_| wanted != known) {
        let change = |rendering: &mut SpeedRendering| rendering.frames = frames;
        edits
            .commands
            .extend(selection.change_speed_rendering(change));
    }
    if known == Some(FrameFill::Smooth) {
        show_prepared(ui, config, context.prepared);
    }
}

/// Как идёт рисование: пока оно не кончилось, соседние кадры смешиваются.
fn show_prepared(ui: &mut Ui, config: &AppConfig, prepared: PreparedView) {
    let text = match prepared {
        PreparedView::Settled => return,
        PreparedView::Working(share) => {
            format!("Drawing smooth frames… {:.0}%", (share * 100.0).floor())
        }
        PreparedView::OnExport => {
            "Background rendering is off, so smooth frames are drawn on export.".to_owned()
        }
        PreparedView::Failed => {
            "Smooth frames cannot be drawn for this file, so neighbors are mixed.".to_owned()
        }
        PreparedView::PartlyFailed => {
            "Some smooth frames could not be drawn, so neighbors are mixed there.".to_owned()
        }
    };
    ui.colored_label(config.theme.text_secondary, text);
}
