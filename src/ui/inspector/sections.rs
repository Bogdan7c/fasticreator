//! Секции контекстного инспектора и контролы их свойств.
//!
//! Здесь живёт только представление и сбор `EditorAction`. Значения, capabilities и адресация
//! клипов приходят из `selection_view`, а единственной точкой мутации остаётся контроллер.

use super::blend::show_blend_mode;
use super::copies;
use super::instrument;
use super::masks::{MaskPanel, show_clip_masks};
use super::matter;
use super::motion_blur;
use super::particles;
use super::physics;
use super::pins;
use super::place::{axis_rows, pivot_row, position_row};
use super::template;
use super::tracks::{self, TrackPanel};
use super::zones;
use crate::model::frame_place::PlacePart;
use crate::model::project::Clip;
use crate::model::time::Time;
use crate::state::effect_choice::EffectChoice;
use crate::state::effect_tile::{EffectTile, TileKey};
use crate::state::library::TemplateTiles;
use crate::state::motion_sound::MotionSound;
use crate::state::title_tool::CaptionScope;
use crate::widgets::deed::{self, LeadsTo as _};
use egui::{Align, Button, Layout, Ui, Vec2};
use std::collections::HashMap;
use std::iter;
use std::path::PathBuf;

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::effect_library::EffectLibrary;
use crate::effect_presets::EffectPresets;
use crate::model::clip_style::{ClipStyle, ObjectAlignment};
use crate::model::effects::EffectTarget;
use crate::model::ids::EffectId;
use crate::model::keyframe::StyleParameter;
use crate::model::project::{ClipFades, Speed};
use crate::model::settings::FrameSize;
use crate::model::sound_care::VoiceCare;
use crate::model::sound_mix::Volume;
use crate::state::effect_note::{EffectNote, EffectSubject};
use crate::state::{prepared::PreparedView, steadiness::SteadyView};
use crate::theme::fonts;
use crate::widgets::chrome::SliderScale;
use crate::widgets::chrome::{IconButtonSpec, icon_button_with, toggle_switch_with};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;

use super::enhance;
use super::kept_physics;
use super::keys::keyframe_controls;
use super::lead;
use super::record::header_with_record;
use super::rows::{
    Edits, HeaderButton, Home, NumberRowSpec, TypedRange, label_column, number_row, section_header,
};
use super::selection_view::{InspectorSelection, PropertyValue, TRACK_LOCKED_REASON};
use super::tabs::{self, InspectorTab};
use super::timing;
use super::transitions::{self, TransitionContext};
use super::{
    InspectorOutcome, InspectorPage, animate, chart, compound, creative, family, follow, frame_fit,
    graphic, info, narrowed_row, outside, own_look, shape, source_color, steadiness, titles, voice,
};
use crate::state::enhance::EnhanceView;
use crate::state::kept_physics::KeptPhysicsView;
use crate::workspace::KeepCare;

pub(super) const SWITCH_INSET: f32 = 6.0;
/// Строка с именем выделенного клипа.
const NAME_HEIGHT: f32 = 16.0;

/// Что инспектору нужно знать об инструментах окна, кроме самих клипов.
pub(crate) struct ToolPanels<'a> {
    pub(crate) tiles: &'a HashMap<TileKey, EffectTile>,
    /// Длина новых появлений и уходов. `None` — у каждого своя.
    pub(crate) motion_length: Option<Time>,
    pub(crate) motion_sound: &'a MotionSound,
    pub(crate) masks: MaskPanel<'a>,
    pub(crate) tracks: TrackPanel<'a>,
    pub(crate) titles: titles::TitlePanel<'a>,
    /// Как идёт очистка голоса.
    pub(crate) cleaning: &'a voice::CleaningViews,
    /// Как идёт стабилизация.
    pub(crate) steady: &'a SteadyView,
    pub(crate) steady_edges: PreparedView,
    pub(crate) smooth_frames: PreparedView,
    pub(crate) enhance: EnhanceView,
    /// Что из физики монтажа посчитано впрок.
    pub(crate) kept_physics: &'a KeptPhysicsView,
    /// Какие файлы графики не читаются и почему.
    pub(crate) drawing_problems: &'a HashMap<PathBuf, String>,
    /// Свои шаблоны: графика знает, из какого пришла.
    pub(crate) templates: &'a TemplateTiles,
    /// Как съёмка в другом формате едет за предметом.
    pub(crate) keep: KeepCare,
    pub(crate) effects: &'a EffectLibrary,
    pub(crate) effect_notes: &'a HashMap<EffectSubject, Vec<EffectNote>>,
    pub(crate) effect_presets: &'a EffectPresets,
    pub(crate) effect_choice: &'a EffectChoice,
    /// Работает ли рука на кадре.
    pub(crate) color_hand: Selection,
}

impl<'a> ToolPanels<'a> {
    const fn effect_tools(&self) -> creative::EffectTools<'a> {
        creative::EffectTools {
            masks: self.masks,
            notes: self.effect_notes,
            library: self.effects,
            presets: self.effect_presets,
            choice: self.effect_choice,
            hand: self.color_hand,
        }
    }
}

/// Нарисовать контекстный инспектор поверх свежего selection view.
pub(crate) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    page: InspectorPage,
    selection: &InspectorSelection<'_>,
    context: TransitionContext<'_>,
    panels: ToolPanels<'_>,
    // Эффект, который только что добавили.
    added_effect: Option<EffectId>,
) -> InspectorOutcome {
    if let Some(transition) = context.selected_transition() {
        let tools = panels.effect_tools();
        let mut edits = Edits::default();
        tabs::scrolled(ui, page, None, |ui| {
            ui.push_id(("inspector-transition", transition.id().value()), |ui| {
                deed::leading(ui, &["transition.set_kind"], |ui| {
                    transitions::show_selected(ui, config, context, tools, transition, &mut edits)
                });
            });
        });
        return outcome(edits, None);
    }
    if selection.is_empty() && outside::is_open(context.document) {
        let mut edits = Edits::default();
        tabs::scrolled(ui, page, None, |ui| {
            deed::leading(ui, &["outside_list.rename"], |ui| {
                outside::show_list(ui, config, context.document, &mut edits)
            });
        });
        return outcome(edits, None);
    }
    if selection.is_empty() {
        tabs::pinned(ui, |ui| {
            ui.colored_label(
                config.theme.text_secondary,
                "Select a clip to edit its properties.",
            );
        });
        return InspectorOutcome::default();
    }
    let reveal = effect_to_reveal(ui, selection, added_effect);
    let (tab, reset_look) = tabs::pinned(ui, |ui| {
        let tab = reveal.map(|(target, _)| InspectorTab::of_effects(target));
        let tab = tabs::choose(ui, config, selection, tab);
        let reset = selection_summary(ui, config, selection);
        // Пока разговор об эффектах сужен до одного клипа, о замке судят по его дорожке.
        let narrowed = tab
            .target()
            .filter(|_| tab != InspectorTab::Video)
            .and_then(|target| selection.part(target).narrowed());
        lock_notice(ui, config, narrowed.as_ref().unwrap_or(selection));
        (tab, reset)
    });
    // Новый scope — ключ защиты от stale number/text draft после смены одного selection на другой.
    let scope = ("inspector-selection", selection.scope_key());
    tabs::scrolled(ui, page, Some(tab), |ui| {
        ui.push_id((scope, tab.label()), |ui| {
            let mut edits = Edits::default();
            edits.commands.extend(reset_look);
            let shown = ShownTab {
                config,
                selection,
                context,
                panels: &panels,
                availability: availability_of(selection),
                revealed: reveal.map(|(_, effect)| effect),
            };
            // Вместе с картинкой выделен и её звук, а вкладка правит что-то одно.
            let clips_with = |target| iter::once_with(move || selection.part(target).named());
            let picture = clips_with(EffectTarget::Picture).flatten();
            let sound = clips_with(EffectTarget::Sound).flatten();
            let place = ("inspector", Some(tab.label()));
            let speed = deed::in_panel(ui, place, |ui| match tab {
                InspectorTab::Video => deed::about(ui, picture, |ui| shown.video(ui, &mut edits)),
                InspectorTab::Color => {
                    deed::about(ui, picture, |ui| shown.color(ui, &mut edits));
                    None
                }
                InspectorTab::Audio => deed::about(ui, sound, |ui| shown.audio(ui, &mut edits)),
                InspectorTab::Info => {
                    info::show(ui, config, selection);
                    None
                }
            });
            outcome(edits, speed)
        })
        .inner
    })
}

/// Всё, из чего складывается содержимое вкладки.
struct ShownTab<'a> {
    config: &'a AppConfig,
    selection: &'a InspectorSelection<'a>,
    context: TransitionContext<'a>,
    panels: &'a ToolPanels<'a>,
    availability: Availability,
    /// Эффект, к которому нужно прокрутить список.
    revealed: Option<EffectId>,
}

impl ShownTab<'_> {
    /// Где картинка стоит, как видна и сколько длится.
    fn video(&self, ui: &mut Ui, edits: &mut Edits) -> Option<EditorCommand> {
        let part = self.selection.part(EffectTarget::Picture);
        let (config, availability) = (self.config, self.availability);
        self.compound(ui, edits);
        let document = self.context.document;
        deed::leading(ui, &["chart.set"], |ui| {
            chart::show(ui, config, &part, document, availability, edits)
        });
        deed::leading(ui, &["outside.set", "key.set"], |ui| {
            outside::show(ui, config, &part, availability, edits)
        });
        deed::leading(ui, &["outside_list.show", "outside_list.hide"], |ui| {
            outside::offer_picture(ui, config, &part, availability, edits)
        });
        deed::leading(ui, &["graphic.repaint", "key.set"], |ui| {
            graphic::colors(ui, config, &part, document, availability, edits)
        });
        let panel = self.panels.masks;
        deed::leading(ui, &["particles.set", "key.set"], |ui| {
            particles::show(ui, config, &part, panel, availability, edits)
        });
        deed::leading(ui, &["physics.set", "key.set"], |ui| {
            matter::show(ui, config, &part, availability, edits)
        });
        let kept = self.panels.kept_physics;
        let is_matter = part.clips().next().is_some() && part.clips().all(Clip::is_matter);
        if is_matter {
            kept_physics::show(ui, config, kept, availability, edits);
        }
        if part.clips().next().is_some() && part.clips().all(Clip::is_force) {
            // Силу не видно: ни движений, ни масок, ни скорости у неё нет. А у ветра и тяжести нет и места.
            deed::leading(ui, &["physics.set", "key.set"], |ui| {
                physics::show_force(ui, config, &part, availability, edits)
            });
            if part.clips().all(Clip::has_reach) {
                deed::leading(ui, &["clip.set_parent"], |ui| {
                    family::show(ui, config, &part, document, availability, edits)
                });
                let (frame, keep) = (self.panels.masks.frame, self.panels.keep);
                deed::leading(
                    ui,
                    &["clip.set_look", "key.set", "path.set_point", "knob.stop"],
                    |ui| show_transform(ui, config, &part, frame, keep, availability, edits),
                );
            }
            return None;
        }
        deed::leading(ui, &["tracking.follow"], |ui| {
            follow::show_clip_follow(ui, config, &part, self.panels.tracks, availability, edits)
        });
        let animate = |ui: &mut Ui, edits: &mut Edits| {
            let scope = self.panels.titles.tool.caption_scope();
            let panel = animate::AnimatePanel {
                is_for_all_captions: titles::edits_all_captions(&part, scope),
                masks: self.panels.masks,
                tools: self.panels.effect_tools(),
                tiles: self.panels.tiles,
                usual_length: self.panels.motion_length,
                sound: self.panels.motion_sound,
            };
            deed::leading(ui, &["motion.change", "key.set"], |ui| {
                animate::show(ui, config, &part, panel, availability, edits)
            });
            if !is_matter && part.clips().any(kept_physics::takes_part) {
                kept_physics::show(ui, config, kept, availability, edits);
            }
        };
        if part.capabilities().text {
            let (panel, frame) = (self.panels.titles, self.panels.masks.frame);
            deed::leading(ui, &["title.set", "key.set"], |ui| {
                titles::show_writing(ui, config, &part, panel, frame, availability, edits)
            });
            // Движение титра нужно чаще, чем его свечение и подложка: оно стоит до оформления.
            animate(ui, edits);
            deed::leading(ui, &["title.set", "key.set"], |ui| {
                titles::show_layers(ui, config, &part, panel, frame, availability, edits)
            });
        } else {
            let frame = self.panels.masks.frame;
            deed::leading(ui, &["shape.set", "key.set"], |ui| {
                shape::show(ui, config, &part, frame, availability, edits)
            });
            animate(ui, edits);
        }
        // Кому клип принадлежит — это о его месте в кадре, поэтому стоит рядом с ним.
        deed::leading(ui, &["clip.set_parent"], |ui| {
            family::show(ui, config, &part, document, availability, edits)
        });
        let (masks, keep) = (self.panels.masks, self.panels.keep);
        let scope = self.panels.titles.tool.caption_scope();
        show_picture(ui, config, &part, (masks, scope), keep, availability, edits);
        let problems = self.panels.drawing_problems;
        deed::leading(ui, &["drawing.refresh"], |ui| {
            graphic::file(ui, config, &part, document, problems, availability, edits)
        });
        let tracks = self.panels.tracks;
        let enhance = self.panels.enhance;
        deed::leading(ui, &["clip.set_look"], |ui| {
            enhance::show(
                ui,
                config,
                &part,
                tracks.document,
                enhance,
                availability,
                edits,
            )
        });
        let view = steadiness::StabilizeView {
            answer: self.panels.steady,
            edges: self.panels.steady_edges,
        };
        deed::leading(ui, &["clip.set_steadiness"], |ui| {
            steadiness::show(ui, config, &part, tracks, &view, availability, edits)
        });
        deed::leading(ui, &["tracking.remove"], |ui| {
            tracks::show(ui, config, &part, tracks, availability, edits)
        });
        self.timing(ui, &part, edits)
    }

    /// Правки цвета и эффекты: и те и другие меняют саму картинку.
    fn color(&self, ui: &mut Ui, edits: &mut Edits) {
        let part = self.selection.part(EffectTarget::Picture);
        ui.add_space(4.0);
        let files = iter::once_with(|| part.source_files()).flatten();
        let files = files.map(|own| protocol::ObjectId::Media(own.value()));
        deed::leading(ui, &["media.set_color"], |ui| {
            deed::about(ui, files, |ui| {
                source_color::show(ui, self.config, &part, self.availability, edits)
            })
        });
        self.effects(ui, &part, edits);
    }

    fn audio(&self, ui: &mut Ui, edits: &mut Edits) -> Option<EditorCommand> {
        let part = self.selection.part(EffectTarget::Sound);
        let (config, cleaning) = (self.config, self.panels.cleaning);
        self.compound(ui, edits);
        deed::leading(ui, &["instrument.set", "key.set"], |ui| {
            instrument::show(ui, config, self.selection, self.availability, edits)
        });
        deed::leading(ui, &["clip.set_look", "key.set", "knob.stop"], |ui| {
            show_audio(ui, config, &part, cleaning, self.availability, edits)
        });
        self.effects(ui, &part, edits);
        self.timing(ui, &part, edits)
    }

    fn compound(&self, ui: &mut Ui, edits: &mut Edits) {
        let document = self.context.document;
        let (config, selection) = (self.config, self.selection);
        deed::leading(ui, &["graphic.rename"], |ui| {
            compound::show(ui, config, selection, document, self.availability, edits)
        });
        let templates = self.panels.templates;
        let graphic = compound::shown(selection);
        let whom = graphic.map(|own| protocol::ObjectId::Compound(own.value()));
        deed::about(ui, whom, |ui| {
            template::show(
                ui,
                config,
                selection,
                document,
                templates,
                self.availability,
                edits,
            )
        });
    }

    fn effects(&self, ui: &mut Ui, part: &InspectorSelection<'_>, edits: &mut Edits) {
        let tools = self.panels.effect_tools();
        let (config, revealed) = (self.config, self.revealed);
        let narrowed = part.narrowed();
        if let Some(clip) = narrowed.as_ref().and_then(InspectorSelection::single_clip) {
            narrowed_row::show(ui, config, clip, part.len(), edits);
        }
        let availability = narrowed.as_ref().map_or(self.availability, availability_of);
        let part = narrowed.as_ref().unwrap_or(part);
        creative::show_effect_stack(ui, config, part, tools, revealed, availability, edits);
    }

    /// Переходы, нарастания и скорость.
    ///
    /// Скорость и общий сброс действуют на всё выделение: иначе звук разошёлся бы с видео.
    fn timing(
        &self,
        ui: &mut Ui,
        part: &InspectorSelection<'_>,
        edits: &mut Edits,
    ) -> Option<EditorCommand> {
        let (config, selection, availability) = (self.config, self.selection, self.availability);
        let tools = self.panels.effect_tools();
        deed::leading(ui, &["transition.set_kind"], |ui| {
            transitions::show_on_cuts(ui, config, part, self.context, tools, availability, edits)
        });
        // У картинки нарастание — движение Fade из раздела Animate.
        if part.clips().all(|clip| clip.motion_subject().is_none()) {
            deed::leading(ui, &["clip.set_fades"], |ui| {
                timing::show_fades(ui, config, part, availability, edits)
            });
        }
        // Скорость есть у материала, а у слоя и у фигуры его нет.
        let is_drawn = |clip: &Clip| {
            clip.shape().is_some() || clip.is_group() || clip.text_presentation().is_some()
        };
        // Один титр скорость имеет: с ней идут его слова.
        let has_no_material = selection.capabilities().layer
            || selection.clips().all(is_drawn)
                && !selection
                    .clips()
                    .all(|clip| clip.text_presentation().is_some());
        let speed = if has_no_material {
            None
        } else {
            let frames = timing::FrameContext {
                document: self.panels.tracks.document,
                prepared: self.panels.smooth_frames,
            };
            deed::leading(ui, &["clip.set_speeds"], |ui| {
                timing::show_speed(ui, config, selection, frames, availability, edits)
            })
        };
        show_global_reset(ui, selection, availability, edits);
        speed
    }
}

/// Команды кадра в границах жеста: протяжка ползунка — одна отмена.
///
/// Скорость двигает соседей и укорачивает переходы, поэтому каждый кадр считается от начала
/// протяжки: иначе ползунок, возвращённый на место, оставил бы монтаж другим.
fn outcome(edits: Edits, speed: Option<EditorCommand>) -> InspectorOutcome {
    let Edits {
        drag,
        commands,
        ready,
        select,
        seek,
        mask,
        touches_mask,
        notice,
        title,
        hand,
        pivot,
        pins,
        zone,
        force,
        particle_file,
        recording,
        track,
        effect,
        effect_list,
        spread,
        preset,
        preview,
        shows_effect_tiles,
        play,
        request,
        scope,
        in_sight,
    } = edits;
    let mut actions = Vec::new();
    if drag.started {
        actions.push(EditorAction::BeginGesture);
    }
    actions.extend(commands.into_iter().map(EditorAction::Command));
    actions.extend(speed.map(EditorAction::Preview));
    if drag.finished {
        actions.push(EditorAction::CommitGesture);
    }
    if drag.typing_finished {
        actions.push(EditorAction::FinishTyping);
    }
    actions.extend(ready);
    InspectorOutcome {
        actions,
        select,
        seek,
        mask,
        touches_mask,
        notice,
        title,
        hand,
        pivot,
        pins,
        zone,
        force,
        particle_file,
        recording,
        track,
        effect,
        effect_list,
        spread,
        preset,
        preview,
        shows_effect_tiles,
        play,
        request,
        scope,
        in_sight,
    }
}

/// Добавленный эффект и то, что он меняет, — один раз: дальше пользователь листает сам.
fn effect_to_reveal(
    ui: &Ui,
    selection: &InspectorSelection<'_>,
    added: Option<EffectId>,
) -> Option<(EffectTarget, EffectId)> {
    let added = added?;
    let id = egui::Id::new("inspector-revealed-effect");
    if ui.data(|data| data.get_temp::<EffectId>(id)) == Some(added) {
        return None;
    }
    let target = [EffectTarget::Picture, EffectTarget::Sound]
        .into_iter()
        .find(|target| {
            let part = selection.part(*target);
            let part = part.narrowed().unwrap_or(part);
            part.single_clip().is_some_and(|clip| {
                let effects = clip.effects().instances();
                effects.iter().any(|effect| effect.id() == added)
            })
        })?;
    ui.data_mut(|data| data.insert_temp(id, added));
    Some((target, added))
}

/// Свойства картинки: положение, прозрачность, а у видео ещё обрезка.
fn show_picture(
    ui: &mut Ui,
    config: &AppConfig,
    part: &InspectorSelection<'_>,
    (masks, scope): (MaskPanel<'_>, CaptionScope),
    keep: KeepCare,
    availability: Availability,
    edits: &mut Edits,
) {
    let capabilities = part.capabilities();
    // Вещество в чужой форме своего места не имеет, а размножать и гнуть разлитое по всему кадру нечего.
    let takes_form = part.clips().any(Clip::takes_form);
    let is_matter = part.clips().any(Clip::is_matter);
    // Вид у субтитров из речи общий, и правят его другим именем.
    let for_captions = titles::edits_all_captions(part, scope);
    let (place, look): (&[&str], &[&str]) = if for_captions {
        let place = &["captions.edit", "key.set", "path.set_point", "knob.stop"];
        (place, &["captions.edit", "key.set", "knob.stop"])
    } else if scope == CaptionScope::All && part.clips().any(Clip::is_caption) {
        // Выделены и субтитр, и обычный клип: одна ручка правит каждого его именем.
        let place = &[
            "clip.set_look",
            "captions.edit",
            "key.set",
            "path.set_point",
            "knob.stop",
        ];
        (
            place,
            &["clip.set_look", "captions.edit", "key.set", "knob.stop"],
        )
    } else {
        let place = &["clip.set_look", "key.set", "path.set_point", "knob.stop"];
        (place, &["clip.set_look", "key.set", "knob.stop"])
    };
    if !capabilities.layer && !takes_form {
        deed::leading(ui, place, |ui| {
            show_transform(ui, config, part, masks.frame, keep, availability, edits)
        });
    }
    if capabilities.text {
        deed::leading(ui, &["title.set_overflow"], |ui| {
            titles::show_room(ui, config, part, (masks.frame, scope), availability, edits)
        });
    }
    deed::leading(ui, look, |ui| {
        show_opacity(ui, config, part, availability, edits)
    });
    show_clip_masks(ui, config, part, masks, availability, edits);
    if !is_matter {
        deed::leading(ui, &["copies.set", "key.set"], |ui| {
            copies::show(ui, config, part, availability, edits)
        });
        deed::leading(ui, &["copies.set", "key.set"], |ui| {
            zones::show(ui, config, part, masks.zones, availability, edits)
        });
        deed::leading(ui, &["pin.set", "key.set"], |ui| {
            pins::show(ui, config, part, masks.pins, availability, edits)
        });
    }
    if capabilities.video {
        deed::leading(ui, look, |ui| {
            show_crop(ui, config, part, availability, edits)
        });
    }
}

/// Показать, относится ли панель к одному объекту или к атомарной multi-edit операции.
/// Имя выделенного. Отдаёт правку, которая возвращает клип к первому виду графики, если о ней попросили.
fn selection_summary(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
) -> Option<EditorCommand> {
    ui.add_space(8.0);
    // У пары «видео и его звук» имя общее, поэтому считаем только клипы одной природы.
    let part = selection.part(if selection.part(EffectTarget::Picture).is_empty() {
        EffectTarget::Sound
    } else {
        EffectTarget::Picture
    });
    let label = part.single_clip().map_or_else(
        || format!("{} clips selected", selection.len()),
        |clip| clip.title().to_owned(),
    );
    let name = egui::Label::new(fonts::strong(label, 13.0, config.theme.text_primary)).truncate();
    let line = Vec2::new(ui.available_width(), NAME_HEIGHT);
    let line = ui.allocate_ui_with_layout(line, Layout::right_to_left(Align::Center), |line| {
        let reset = deed::leading(line, &["look.forget"], |line| {
            own_look::summary(line, config, selection)
        });
        line.with_layout(Layout::left_to_right(Align::Center), |rest| rest.add(name));
        reset
    });
    line.inner
}

/// Почему ручки серые: под выделением есть запертая дорожка.
fn lock_notice(ui: &mut Ui, config: &AppConfig, selection: &InspectorSelection<'_>) {
    if !selection.is_editable() {
        ui.colored_label(config.theme.text_secondary, TRACK_LOCKED_REASON);
    }
}

fn availability_of(selection: &InspectorSelection<'_>) -> Availability {
    if selection.is_editable() {
        Availability::enabled()
    } else {
        Availability::disabled(TRACK_LOCKED_REASON)
    }
}

/// Секция transform: reset меняет только scale/position/rotation, без audio и speed.
fn show_transform(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    keep: KeepCare,
    availability: Availability,
    edits: &mut Edits,
) {
    let reset = reset_button("Reset Position & Size");
    if header_with_record(
        ui,
        config,
        selection,
        "Transform",
        reset,
        availability,
        edits,
    ) {
        // В другом формате обычное место — то, которое посчитал редактор.
        let parts = [PlacePart::Position, PlacePart::Size, PlacePart::Rotation];
        let reset = frame_fit::forget_place(selection, &parts).or_else(|| {
            selection.reset_style(
                &[
                    StyleParameter::PositionX,
                    StyleParameter::PositionY,
                    StyleParameter::Scale,
                    StyleParameter::ScaleY,
                    StyleParameter::Rotation,
                ],
                reset_transform,
            )
        });
        edits.commands.extend(reset);
    }

    deed::leading(ui, &["format.fit", "format.forget"], |ui| {
        frame_fit::show(ui, config, selection, keep, availability, edits)
    });
    let uniform = selection.style_value(|style| style.uniform_scale);
    let scale_label = if uniform.single() == Some(&true) {
        "Scale"
    } else {
        "Scale X"
    };
    let mut spec = clip_spec(StyleParameter::Scale);
    spec.label = scale_label;
    show_clip_number(
        ui,
        config,
        selection,
        StyleParameter::Scale,
        spec,
        availability,
        edits,
    );

    match uniform {
        PropertyValue::Single(on) => {
            ui.horizontal(|row| {
                label_column(row, "Uniform scale", config);
                // Дорожки ползунков начинаются чуть правее своей рамки: тумблер стоит с ними в ряд.
                row.add_space(SWITCH_INSET);
                if toggle_switch_with(
                    row,
                    Selection::of(on),
                    "Uniform scale",
                    availability,
                    config,
                )
                .clicked()
                {
                    push_style_command(selection, edits, |style| {
                        style.set_uniform_scale(!on);
                    });
                }
            });
            if !on {
                let spec = clip_spec(StyleParameter::ScaleY);
                let parameter = StyleParameter::ScaleY;
                show_clip_number(ui, config, selection, parameter, spec, availability, edits);
            }
        }
        PropertyValue::Mixed => {
            // Не изображаем включённый или выключенный тумблер там, где модель хранит оба.
            ui.colored_label(
                config.theme.text_secondary,
                "Uniform scale: Mixed — select one mode before editing Scale Y.",
            );
        }
    }

    let is_apart = selection.style_value(|style| style.separate_axes);
    if is_apart.single() == Some(&true) {
        axis_rows(ui, config, selection, frame, availability, edits);
    } else {
        position_row(ui, config, selection, availability, edits);
    }
    let (parameter, spec) = (
        StyleParameter::Rotation,
        clip_spec(StyleParameter::Rotation),
    );
    show_clip_number(ui, config, selection, parameter, spec, availability, edits);
    deed::leading(ui, &["clip.set_pivot"], |ui| {
        pivot_row(ui, config, selection, availability, edits)
    });
    deed::leading(ui, &["clip.set_blur"], |ui| {
        motion_blur::show(ui, config, selection, availability, edits)
    });
    show_alignment(ui, config, selection, frame, availability, edits);
}

/// Выравнивание остаётся частью transform: меняются только позиционные bounds объекта.
fn show_alignment(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    frame: FrameSize,
    availability: Availability,
    edits: &mut Edits,
) {
    ui.horizontal_wrapped(|row| {
        label_column(row, "Align", config);
        for (icon, label, alignment) in [
            (IconKind::AlignLeft, "Align left", ObjectAlignment::Left),
            (
                IconKind::AlignCenter,
                "Align center",
                ObjectAlignment::Center,
            ),
            (IconKind::AlignRight, "Align right", ObjectAlignment::Right),
            (IconKind::AlignTop, "Align top", ObjectAlignment::Top),
            (
                IconKind::AlignMiddle,
                "Align middle",
                ObjectAlignment::Middle,
            ),
            (
                IconKind::AlignBottom,
                "Align bottom",
                ObjectAlignment::Bottom,
            ),
        ] {
            if icon_button_with(
                row,
                IconButtonSpec {
                    size: 22.0,
                    kind: icon,
                    color: config.theme.text_secondary,
                    selection: Selection::Normal,
                    tooltip: label,
                },
                availability,
                config,
            )
            .clicked()
            {
                edits
                    .commands
                    .extend(selection.align_to_frame(alignment, frame));
            }
        }
    });
}

const fn reset_button(label: &str) -> HeaderButton<'_> {
    HeaderButton {
        icon: IconKind::Reset,
        label,
    }
}

/// Строка числа клипа по его описанию.
pub(super) fn clip_spec(parameter: StyleParameter) -> NumberRowSpec<'static> {
    let home = Home::At(parameter.read(&ClipStyle::default()));
    NumberRowSpec::of(parameter.described(), home)
}

/// Число клипа вместе с ключами.
pub(super) fn show_clip_number(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: StyleParameter,
    mut spec: NumberRowSpec<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    // Сброс в виде возвращает к первому виду, а не к заводскому.
    if let Some(base) = own_look::beneath_knob(selection, parameter) {
        spec.home = Home::At(parameter.read(base.style()));
    }
    let shown = selection.style_value(|style| parameter.read(style));
    let free = lead::availability(selection, parameter.into(), availability);
    let row = number_row(ui, config, spec, shown, free, &mut edits.drag);
    if let Some(value) = row.value {
        push_style_command(selection, edits, |style| parameter.write(style, value));
    }
    let slot = row.key_slot;
    keyframe_controls(ui, config, selection, parameter, slot, availability, edits);
}

/// Crop доступен только видео/image: аудио- и text-клипам эта геометрия бессмысленна.
fn show_crop(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let edges = [
        StyleParameter::CropLeft,
        StyleParameter::CropRight,
        StyleParameter::CropTop,
        StyleParameter::CropBottom,
    ];
    if section_header(ui, config, "Crop", Some("Reset Crop"), availability) {
        edits
            .commands
            .extend(selection.reset_style(&edges, |_, style| {
                style.set_crop(ClipStyle::default().crop());
            }));
    }
    for edge in edges {
        show_clip_number(
            ui,
            config,
            selection,
            edge,
            clip_spec(edge),
            availability,
            edits,
        );
    }
}

/// Непрозрачность — часть clip style, но не заменяет и не показывает audio monitor volume.
fn show_opacity(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    // У слоя непрозрачность — сила эффекта: картинка под ним остаётся на месте.
    let (label, reset) = if selection.capabilities().layer {
        ("Strength", "Reset Strength & Blend mode")
    } else {
        ("Opacity", "Reset Opacity & Blend mode")
    };
    // У слоя нет места и размера, и запись живёт при его силе.
    let reset = reset_button(reset);
    let is_reset = if selection.capabilities().layer {
        header_with_record(ui, config, selection, label, reset, availability, edits)
    } else {
        section_header(ui, config, label, Some(reset.label), availability)
    };
    if is_reset {
        edits.commands.extend(
            selection.reset_style(&[StyleParameter::Opacity], |_, style| {
                let default = ClipStyle::default();
                style.opacity = default.opacity;
                style.blend = default.blend;
            }),
        );
    }
    let mut spec = clip_spec(StyleParameter::Opacity);
    spec.label = label;
    let parameter = StyleParameter::Opacity;
    show_clip_number(ui, config, selection, parameter, spec, availability, edits);
    // Группа ничего не рисует, и смешивать у неё нечего.
    if !selection.clips().all(Clip::is_group) {
        show_blend_mode(ui, config, selection, availability, edits);
    }
}

/// Звуковая секция показывается только audio clips и явно называет уровень клипа.
fn show_audio(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    cleaning: &voice::CleaningViews,
    availability: Availability,
    edits: &mut Edits,
) {
    let reset = reset_button("Reset clip sound");
    if header_with_record(ui, config, selection, "Audio", reset, availability, edits) {
        let volume = selection.reset_style(&[StyleParameter::Volume], |_, style| {
            style.volume = ClipStyle::default().volume;
        });
        let voice = selection.change_voice_care(|_| VoiceCare::default());
        let parts: Vec<_> = volume.into_iter().chain(voice).collect();
        if !parts.is_empty() {
            // Один сброс — одна запись истории.
            edits.commands.push(EditorCommand::Group(parts));
        }
    }
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Clip volume",
            id_salt: "clip-volume",
            range: Volume::SILENT.db() as f32..=Volume::LOUDEST.db() as f32,
            typed: TypedRange::AsSlider,
            suffix: " dB",
            decimals: 1,
            step: 0.1,
            scale: SliderScale::Volume,
            home: Home::At(Volume::from_percent(ClipStyle::default().volume).db() as f32),
        },
        selection.style_value(|style| Volume::from_percent(style.volume).db() as f32),
        availability,
        &mut edits.drag,
    );
    if let Some(value) = row.value {
        let volume = Volume::from_db(f64::from(value));
        push_style_command(selection, edits, |style| style.volume = volume.percent());
    }
    keyframe_controls(
        ui,
        config,
        selection,
        StyleParameter::Volume,
        row.key_slot,
        availability,
        edits,
    );
    deed::leading(ui, &["clip.set_voice_care"], |ui| {
        voice::show(ui, config, selection, cleaning, availability, edits)
    });
}

/// Глобальный reset остаётся отдельным, явно названным действием.
fn show_global_reset(
    ui: &mut Ui,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    ui.add_space(16.0);
    // Кнопка не бирюзовая: этим цветом выделены главные действия, а сброс стирает работу.
    let reset = Button::new("Reset all clip properties");
    if ui
        .add_enabled(availability.is_enabled(), reset)
        .leads_to(&[
            "clip.set_look",
            "knob.stop",
            "clip.set_reversed",
            "clip.set_speeds",
            "clip.set_fades",
            "motion.remove",
            "clip.set_voice_care",
            "clip.set_steadiness",
        ])
        .clicked()
    {
        // Группа применяется целиком: вид, скорость и нарастания не расходятся.
        // Место в другом формате своё, и общий сброс его не касается: его возвращает «Reset» у имени клипа.
        let is_placed_by_format = selection.document().worn_format().is_some();
        let mut shared = StyleParameter::ALL.to_vec();
        shared.retain(|knob| !is_placed_by_format || PlacePart::of(*knob).is_none());
        let parts: Vec<EditorCommand> = [
            selection.reset_style(&shared, |clip, current| {
                *current = usual_style(clip, is_placed_by_format);
            }),
            selection.set_reversed(false),
            selection.set_speed(Speed::NORMAL),
            selection.change_fades(|_| ClipFades::default()),
            selection.remove_motions(),
            selection.change_voice_care(|_| VoiceCare::default()),
            selection.change_steadiness(|_| None),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !parts.is_empty() {
            edits.commands.push(EditorCommand::Group(parts));
        }
    }
}

/// Добавить непустую command selection view в буфер действий панели.
fn push_style_command(
    selection: &InspectorSelection<'_>,
    edits: &mut Edits,
    change: impl FnMut(&mut ClipStyle),
) {
    if let Some(command) = selection.change_style(change) {
        edits.commands.push(command);
    }
}

/// Обычный вид клипа. `keeps_place` — место, размер и обрезка остаются как есть.
fn usual_style(clip: &Clip, keeps_place: bool) -> ClipStyle {
    let mut style = ClipStyle::default();
    let home = clip.home_place();
    (style.pos_x, style.pos_y) = (home.x, home.y);
    if keeps_place {
        let own = clip.style();
        style = own.clone();
        style.opacity = ClipStyle::default().opacity;
        style.volume = ClipStyle::default().volume;
        style.blend = ClipStyle::default().blend;
    }
    style
}

/// Reset transform не касается crop, opacity, audio, коррекции и скорости.
fn reset_transform(clip: &Clip, style: &mut ClipStyle) {
    let default = ClipStyle::default();
    style.set_uniform_scale(default.uniform_scale);
    style.set_scale_axes(default.scale_x(), default.scale_y());
    let home = clip.home_place();
    (style.pos_x, style.pos_y) = (home.x, home.y);
    style.rotation = default.rotation;
    style.pivot = default.pivot;
    style.separate_axes = default.separate_axes;
}
