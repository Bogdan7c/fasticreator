//! Раздел «Animate»: как клип появляется, что делает на экране и как уходит.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `menu` | Плитки готовых движений под кнопкой «+» |
//! | `tile_art` | Картинка плитки: то же движение в миниатюре |
//! | `audition` | Какой миг движения показать под мышью |
//! | `knobs` | Ручки открытого движения |
//! | `sound` | Ручки движения под звук и то, что клип слышит |
//!
//! Пока движений нет, от раздела виден один заголовок с кнопкой. Открыто всегда одно движение.
mod audition;
mod knobs;
mod menu;
mod sound;
mod tile_art;

use super::{
    creative::{EffectTools, small_button},
    masks::MaskPanel,
    physics,
    rows::{Edits, HeaderButton, TALL_ROW_HEIGHT, section_header_with},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        motion::{ClipMotions, Motion, MotionKind, MotionPlace, Subject},
        project::{Clip, MotionEdit},
        time::Time,
    },
    state::{
        effect_tile::{EffectTile, TileKey},
        motion_sound::MotionSound,
    },
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        icons::IconKind,
    },
};
use egui::{Align, Id, Layout, Ui, Vec2};
use std::collections::HashMap;

/// Что разделу нужно, кроме самих клипов.
#[derive(Clone, Copy)]
pub(super) struct AnimatePanel<'a> {
    /// Чем показывают предмет на съёмке: без него у препятствия нет края.
    pub(super) masks: MaskPanel<'a>,
    pub(super) tools: EffectTools<'a>,
    pub(super) tiles: &'a HashMap<TileKey, EffectTile>,
    /// Длина новых появлений и уходов. `None` — у каждого своя.
    pub(super) usual_length: Option<Time>,
    /// Какой звук предложить новому движению.
    pub(super) sound: &'a MotionSound,
    /// Движение одного субтитра из речи достаётся всем.
    pub(super) is_for_all_captions: bool,
}

/// Всё, что нужно каждой строке раздела.
struct MotionRows<'a, 'project> {
    config: &'a AppConfig,
    selection: &'a InspectorSelection<'project>,
    panel: AnimatePanel<'a>,
    availability: Availability,
    edits: &'a mut Edits,
}

/// Место движения в списке. У нескольких клипов с одинаковыми движениями места совпадают, а
/// номера — нет.
type Index = usize;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    panel: AnimatePanel<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(subject) = selection.clips().find_map(Clip::motion_subject) else {
        return;
    };
    let mut rows = MotionRows {
        config,
        selection,
        panel,
        availability,
        edits,
    };
    let button = HeaderButton {
        icon: IconKind::Plus,
        label: "Add animation",
    };
    // Добавить можно, пока открыт хоть один клип: запертые пропустят и назовут. Ручки уже стоящих движений по-прежнему
    // требуют, чтобы были открыты все.
    let adding = if selection.is_any_editable() {
        Availability::enabled()
    } else {
        availability
    };
    let names = rows.led(&["motion.add"]);
    deed::leading(ui, names, |ui| {
        let button = section_header_with(ui, config, "Animate", Some(button), adding);
        if let Some(button) = button {
            menu::show(&button, &mut rows, subject);
        }
    });
    let Some(motions) = rows.common() else {
        ui.colored_label(config.theme.text_secondary, "These clips move differently.");
        return;
    };
    let motions = motions.clone();
    for place in MotionPlace::ALL {
        let all = motions.as_slice().iter().enumerate();
        let there: Vec<_> = all.filter(|(_, one)| one.place() == place).collect();
        if there.is_empty() {
            continue;
        }
        ui.add_space(2.0);
        ui.colored_label(config.theme.text_secondary, place.label());
        for (index, motion) in there {
            ui.push_id(("motion", index), |ui| {
                // У каждого выделенного клипа движение своё, а строка правит их все.
                let whom: Vec<_> = rows.same_at(index).collect();
                deed::about(ui, whom, |ui| {
                    rows.motion(ui, subject, &motions, index, motion)
                });
            });
        }
    }
    let masks = rows.panel.masks;
    physics::show_card(ui, config, selection, masks, availability, rows.edits);
}

/// Открытое движение помнит само окно: в проекте ему делать нечего.
fn open_id() -> Id {
    Id::new("animate-open-motion")
}

fn opened(ui: &Ui) -> Option<Index> {
    ui.data(|kept| kept.get_temp::<Option<Index>>(open_id()))
        .flatten()
}

fn open(ui: &Ui, index: Option<Index>) {
    ui.data_mut(|kept| kept.insert_temp(open_id(), index));
}

impl MotionRows<'_, '_> {
    /// Имя языка, которым правят движение: у субтитров из речи оно общее.
    const fn led(&self, own: &'static [&'static str]) -> &'static [&'static str] {
        if self.panel.is_for_all_captions {
            &["captions.edit"]
        } else {
            own
        }
    }

    /// Движения, одинаковые у всех выделенных клипов. `None` — у клипов они разные.
    fn common(&self) -> Option<&ClipMotions> {
        let mut clips = self.selection.clips();
        let first = clips.next()?.motions();
        clips
            .all(|clip| clip.motions().same_as(first))
            .then_some(first)
    }

    /// Движения на месте `index`, какими их зовёт язык.
    fn same_at(&self, index: Index) -> impl Iterator<Item = protocol::ObjectId> {
        let motions = self.selection.clips();
        let motions = motions.filter_map(move |clip| clip.motions().as_slice().get(index));
        motions.map(|own| protocol::ObjectId::Motion(own.id().value()))
    }

    /// Правит движение на месте `index` у каждого клипа.
    fn edit(&mut self, index: Index, edit: impl Fn(&Motion) -> MotionEdit) {
        let commands = self.selection.clips().filter_map(|clip| {
            let motion = clip.motions().as_slice().get(index)?;
            Some(EditorCommand::EditClipMotion {
                clip: clip.id(),
                edit: edit(motion),
            })
        });
        self.edits
            .commands
            .extend(pack_commands(commands.collect()));
    }

    /// Меняет ручки движения; повтор прежнего правкой не считается.
    fn change(&mut self, index: Index, change: impl Fn(&mut MotionKind)) {
        let commands = self.selection.clips().filter_map(|clip| {
            let motion = clip.motions().as_slice().get(index)?;
            let mut kind = motion.kind().clone();
            change(&mut kind);
            (kind != *motion.kind()).then(|| EditorCommand::EditClipMotion {
                clip: clip.id(),
                edit: MotionEdit::Change {
                    motion: motion.id(),
                    kind,
                },
            })
        });
        self.edits
            .commands
            .extend(pack_commands(commands.collect()));
    }

    fn motion(
        &mut self,
        ui: &mut Ui,
        subject: Subject,
        motions: &ClipMotions,
        index: Index,
        motion: &Motion,
    ) {
        let is_open = opened(ui) == Some(index);
        let name = motion.kind().label(subject).to_owned();
        let size = Vec2::new(ui.available_width(), TALL_ROW_HEIGHT);
        let (config, availability) = (self.config, self.availability);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
            let state = Selection::of(motion.is_on());
            let hint = format!("{name} animation");
            if deed::leading(row, self.led(&["motion.set_enabled"]), |row| {
                toggle_switch_with(row, state, &hint, availability, config)
            })
            .clicked()
            {
                let is_on = !motion.is_on();
                self.edit(index, |motion| MotionEdit::Switch {
                    motion: motion.id(),
                    is_on,
                });
            }
            let hint = if is_open {
                "Close"
            } else {
                "Tune this animation"
            };
            if row
                .selectable_label(is_open, &name)
                .on_hover_text(hint)
                .clicked()
            {
                open(row, (!is_open).then_some(index));
            }
            row.with_layout(Layout::right_to_left(Align::Center), |end| {
                end.add_space(4.0);
                if deed::leading(end, self.led(&["motion.remove"]), |end| {
                    small_button(
                        end,
                        IconKind::Trash,
                        "Remove animation",
                        availability,
                        config,
                    )
                }) {
                    self.edit(index, |motion| MotionEdit::Remove(motion.id()));
                    open(end, None);
                }
                let play = "Play this animation";
                let single = self.selection.single_clip();
                if let Some(clip) = single
                    && deed::leading(end, &["player.play"], |end| {
                        small_button(end, IconKind::Play, play, Availability::enabled(), config)
                    })
                {
                    self.edits.play = Some(audition::sample(motion, clip));
                }
                // Короткому клипу появление и уход достаются ужатыми: видно, сколько на деле.
                let length = self.selection.shortest_duration();
                let length = motions.fitted_length(motion, length);
                // У открытого движения длина и так видна в ручке, если клип её не ужал.
                let is_told = is_open && length == motion.kind().length();
                if let Some(length) = length.filter(|_| !is_told) {
                    let text = format!("{:.2}s", length.as_secs_f64());
                    end.colored_label(config.theme.text_secondary, text);
                }
            });
        });
        if is_open {
            knobs::show(ui, self, subject, index, motion);
            ui.add_space(6.0);
        }
    }
}
