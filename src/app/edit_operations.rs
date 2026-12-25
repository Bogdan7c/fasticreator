//! Исполнение монтажных запросов: какие клипы они касаются и что происходит с курсором.
//!
//! Последствия правки считает документ. Здесь выбираются цели — выделение либо клип под
//! курсором — и режимы таймлайна переводятся в политики документа.

use super::EditorApp;
use crate::editor::speed_edit;
use crate::editor::style_edit::{EditMoment, commands_for_look};
use crate::editor::transition_edit::remove_transition;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::creative::EffectKind;
use crate::model::creative::EffectPlacement;
use crate::model::effects::{BuiltInEffect, EffectTarget};
use crate::model::ids::ClipId;
use crate::model::project::{
    Clip, ClipClipboard, ClipEdge, ClipMotion, ClipOpError, FineTrimKind, GapPolicy, LinkPolicy,
    Material, SourceEdit,
};
use crate::model::time::Time;
use crate::state::key_desk::KeyframeSelection;
use crate::state::player::TransportAction;
use crate::state::timeline::TimelineTool;
use crate::ui::editor_request::EditPoint;
use crate::ui::notices::clip_error_text;

const NO_CLIP_HERE: &str = "Select a clip or move the playhead over one.";
const SPEED_POINT_EXISTS: &str = "There is already a speed point or an edge here.";
const NO_PICTURE_HERE: &str = "Move the playhead over a video clip.";
const NOTHING_TO_REVERSE: &str = "Only video and audio clips can play backward.";
const ONE_CLIP_TO_NUDGE: &str = "Select one clip to nudge it.";
const CROP_OUT_OF_SIGHT: &str = "Move the playhead over the clip to crop it.";
const TOO_CLOSE_TO_THE_EDGE: &str = "The playhead is already at the edge of the clip.";
const HIDDEN_TRACK: &str = "This track is hidden. Show it to edit the picture.";
const NOT_A_PICTURE: &str = "Select a video or text clip first.";

impl EditorApp {
    /// Удаляет выделенное: переход, клипы, маркер или отрезок времени.
    /// Удаляет самое мелкое из выделенного: ключ, переход, маркер, отрезок и только потом клипы.
    pub(super) fn delete_selection(&mut self, gap: GapPolicy) {
        let keys = self.selected_keyframes();
        if !keys.is_empty() {
            self.state.timeline.keys.clear_selection();
            let parts = keys
                .into_iter()
                .map(|key| EditorCommand::DeleteClipKeyframe {
                    clip: key.clip,
                    parameter: key.parameter,
                    at: key.at,
                });
            self.apply_command(EditorCommand::Group(parts.collect()));
            return;
        }
        if let Some(transition) = self.state.selection().transition() {
            let document = self.controller.document();
            self.apply_command(remove_transition(document, transition, self.link_policy()));
            return;
        }
        if self.state.selection().clips().is_empty()
            && let Some(marker) = self.state.marker.selected()
        {
            self.apply_command(EditorCommand::DeleteMarker { marker });
            return;
        }
        if self.state.selection().clips().is_empty()
            && let Some(range) = self.selected_range()
        {
            self.remove_range(range, gap, Vec::new());
            return;
        }
        self.apply_command(EditorCommand::DeleteClips {
            clips: self.state.selection().clips().to_vec(),
            gap,
            links: self.link_policy(),
        });
    }

    /// Ключи, выделенные в раскрытой панели. После отмены или смены выделения адрес может указывать
    /// в пустоту или на чужой клип: такой ключ выделенным не считается.
    pub(super) fn selected_keyframes(&self) -> Vec<KeyframeSelection> {
        let desk = &self.state.timeline.keys;
        let document = self.controller.document();
        let clip = document.sole_subject(self.state.selection().clips());
        let Some(clip) = clip.filter(|_| desk.is_open()) else {
            return Vec::new();
        };
        let is_there = |key: &&KeyframeSelection| {
            let track = clip.keyframe_track(key.parameter);
            clip.id() == key.clip && track.is_some_and(|track| track.key_at(key.at).is_some())
        };
        desk.selected().iter().filter(is_there).copied().collect()
    }

    pub(super) fn split_at_playhead(&mut self) {
        let clips = self.clips_at_playhead();
        self.split(clips);
    }

    pub(super) fn split_all_at_playhead(&mut self) {
        let clips = self.crossing_playhead().map(Clip::id).collect();
        self.split(clips);
    }

    fn split(&mut self, mut clips: Vec<ClipId>) {
        if clips.is_empty() {
            self.state.notify(NO_CLIP_HERE);
            return;
        }
        let at = self.edit_point();
        let document = self.controller.document();
        let frame = document.settings().frame_rate().frame_duration();
        // После плавной смены скорости края клипов стоят между кадрами: разрез рядом с краем
        // оставил бы обрезок короче кадра, которого не увидеть и не схватить.
        clips.retain(|clip| {
            let clip = document.clip(*clip);
            clip.is_some_and(|clip| {
                let before = at.ticks() - clip.start().ticks();
                let after = clip.end().ticks() - at.ticks();
                before.min(after) >= frame.ticks()
            })
        });
        if clips.is_empty() {
            self.state.notify(TOO_CLOSE_TO_THE_EDGE);
            return;
        }
        self.apply_command(EditorCommand::SplitClips {
            clips,
            at,
            links: self.link_policy(),
        });
    }

    pub(super) fn trim_to_playhead(&mut self, edge: ClipEdge) {
        let clips = self.clips_at_playhead();
        let Some(first) = clips.first().copied() else {
            self.state.notify(NO_CLIP_HERE);
            return;
        };
        let at = self.edit_point();
        self.apply_command(EditorCommand::TrimClipsTo {
            clips,
            edge,
            at,
            gap: self.gap_policy(),
            links: self.link_policy(),
        });
        // Клип подъехал на место отрезанного: курсор едет с ним, и кадр под ним прежний.
        let start = self.controller.document().clip(first).map(Clip::start);
        if let Some(start) = start.filter(|start| edge == ClipEdge::Start && *start < at) {
            self.apply_transport_action(TransportAction::Seek(start));
        }
    }

    pub(super) fn place_selected_source(&mut self, edit: SourceEdit) {
        match self.state.library.selected_material() {
            Some(material) => self.place_material(material, edit),
            None => self.state.notify("Select a clip in the library first."),
        }
    }

    /// Ставит копии и отдаёт конец последней; `None` — вставка отклонена, причина уже показана.
    pub(super) fn paste_fragment(&mut self, fragment: ClipClipboard, at: Time) -> Option<Time> {
        let before = self.controller.revision();
        self.apply_command(EditorCommand::PasteClipFragment {
            fragment,
            at,
            links: self.link_policy(),
        });
        if self.controller.revision() == before {
            return None;
        }
        let pasted = self.state.selection().clips();
        let ends = pasted
            .iter()
            .filter_map(|clip| self.controller.document().clip(*clip));
        ends.map(Clip::end).max()
    }

    /// После вставки курсор встаёт в её конец: следующий материал ляжет встык.
    pub(super) fn place_material(&mut self, material: Material, edit: SourceEdit) {
        let before = self.controller.revision();
        self.apply_command(EditorCommand::PlaceSource {
            material,
            edit,
            at: self.edit_point(),
            links: self.link_policy(),
        });
        if self.controller.revision() == before {
            return;
        }
        let placed = self.state.selection().clips().first().copied();
        let end = placed.and_then(|clip| self.controller.document().clip(clip).map(Clip::end));
        if let Some(end) = end {
            self.apply_transport_action(TransportAction::Seek(end));
        }
    }

    pub(super) fn paste_attributes(&mut self) {
        if let Some(fragment) = self.clipboard.clone() {
            self.apply_command(EditorCommand::PasteClipAttributes {
                fragment,
                clips: self.state.selection().clips().to_vec(),
            });
        }
    }

    pub(super) fn paste_effects(&mut self) {
        if let Some(fragment) = self.clipboard.clone() {
            self.apply_command(EditorCommand::PasteClipEffects {
                fragment,
                clips: self.state.selection().clips().to_vec(),
            });
        }
    }

    pub(super) fn link_selection(&mut self) {
        self.apply_command(EditorCommand::LinkClips {
            clips: self.state.selection().clips().to_vec(),
        });
    }

    /// Звук перестаёт ходить за картинкой и остаётся выделенным: дальше обычно правят его.
    pub(super) fn detach_audio(&mut self) {
        let document = self.controller.document();
        let mut pair: Vec<ClipId> = Vec::new();
        for clip in self.state.selection().clips() {
            pair.push(*clip);
            pair.extend(document.linked_partners(*clip));
        }
        pair.sort();
        pair.dedup();
        pair.retain(|clip| document.has_link(*clip));
        if pair.is_empty() {
            self.state.notify("This clip has no linked audio.");
            return;
        }
        let sounds: Vec<ClipId> = pair
            .iter()
            .copied()
            .filter(|clip| {
                document
                    .clip(*clip)
                    .is_some_and(|clip| clip.accepts_effects_on(EffectTarget::Sound))
            })
            .collect();
        self.apply_command(EditorCommand::UnlinkClips { clips: pair });
        if !sounds.is_empty() {
            self.state.set_selection(&sounds, false);
        }
    }

    pub(super) fn select_clip_at_playhead(&mut self) {
        let clip = self.shown_clips().map(Clip::id).next();
        let linked = self.state.timeline.linked_tracks;
        match clip {
            Some(clip) => crate::ui::timeline::gesture::select_with_links(
                &mut self.state,
                self.controller.document(),
                clip,
                linked,
            ),
            None => self.state.notify(NO_CLIP_HERE),
        }
    }

    pub(super) fn go_to_edit(&mut self, target: EditPoint) {
        let playhead = self.state.player.playhead();
        let edits = self
            .controller
            .document()
            .tracks()
            .iter()
            .flat_map(|track| track.clips())
            .flat_map(|clip| [clip.start(), clip.end()]);
        let found = match target {
            EditPoint::Previous => edits.filter(|at| *at < playhead).max(),
            EditPoint::Next => edits.filter(|at| *at > playhead).min(),
        };
        if let Some(at) = found {
            self.apply_transport_action(TransportAction::Seek(at));
        }
    }

    /// Пока включён хоть один выделенный клип, выключаются все: так набор не «мигает» вразнобой.
    pub(super) fn toggle_clips_enabled(&mut self) {
        let clips = self.state.selection().clips().to_vec();
        let any_enabled = self.selected_clips().any(Clip::enabled);
        self.apply_command(EditorCommand::SetClipsEnabled {
            clips,
            enabled: !any_enabled,
            links: self.link_policy(),
        });
    }

    pub(super) fn reverse_selection(&mut self) {
        let turning: Vec<&Clip> = self
            .selected_clips()
            .filter(|clip| clip.has_material() && clip.motion() != ClipMotion::Hold)
            .collect();
        if turning.is_empty() {
            self.state.notify(NOTHING_TO_REVERSE);
            return;
        }
        let reversed = turning
            .iter()
            .any(|clip| clip.motion() == ClipMotion::Forward);
        let clips = turning.into_iter().map(Clip::id).collect();
        self.apply_command(EditorCommand::SetClipsReversed {
            clips,
            reversed,
            links: self.link_policy(),
        });
    }

    /// Точка скорости под курсором у выделенных клипов, а без них — у верхнего. Линия скорости
    /// открывается сама: без неё новую точку не увидеть.
    pub(super) fn add_speed_point(&mut self) {
        let at = self.edit_point();
        let document = self.controller.document();
        let frame = document.settings().frame_rate().frame_duration();
        let links = self.link_policy();
        let mut wanted: Vec<&Clip> = Vec::new();
        for clip in self.shown_clips().filter(|clip| clip.changes_speed()) {
            // Звук идёт за своей картинкой: второй точки в том же месте ему не нужно.
            let paced = speed_edit::paced_together(document, clip, links);
            if !wanted.iter().any(|other| paced.contains(&other.id())) {
                wanted.push(clip);
            }
        }
        let selected = |clip: &&Clip| self.state.is_clip_selected(clip.id());
        if wanted.iter().any(selected) {
            wanted.retain(selected);
        } else {
            wanted.truncate(1);
        }
        if wanted.is_empty() {
            self.state.notify(NO_CLIP_HERE);
            return;
        }
        let commands: Vec<EditorCommand> = wanted
            .into_iter()
            .filter_map(|clip| {
                let curve = speed_edit::with_point_shown_at(clip, at, frame)?;
                let gap = self.gap_policy();
                Some(speed_edit::set_speed(document, clip, &curve, gap, links))
            })
            .collect();
        self.state.timeline.speed_line.show();
        if commands.is_empty() {
            self.state.notify(SPEED_POINT_EXISTS);
            return;
        }
        self.apply_command(EditorCommand::Group(commands));
    }

    /// Стоп-кадр берётся у клипа под курсором: выделенного, а если таких нет — верхнего.
    pub(super) fn freeze_frame(&mut self) {
        let document = self.controller.document();
        let at = self.edit_point();
        // На склейке курсор стоит на первом кадре правого клипа: он и виден на экране.
        let pictures: Vec<ClipId> = document
            .tracks()
            .iter()
            .filter(|track| !track.locked())
            .flat_map(|track| track.clips())
            .filter(|clip| clip.timeline().contains(at) && clip.has_material())
            .filter(|clip| clip.accepts_effects_on(EffectTarget::Picture))
            .map(Clip::id)
            .collect();
        let selected = pictures
            .iter()
            .find(|clip| self.state.is_clip_selected(**clip));
        let Some(clip) = selected.or(pictures.first()).copied() else {
            self.state.notify(NO_PICTURE_HERE);
            return;
        };
        let rate = document.settings().frame_rate();
        // Целое число кадров: иначе всё, что правее, сошло бы с сетки.
        let wanted = self.config.media.freeze_duration.as_secs_f64();
        let frame = rate.frame_duration();
        let frames = (wanted / frame.as_secs_f64()).round().max(1.0) as i64;
        let duration = Time::from_ticks(frame.ticks().saturating_mul(frames));
        self.apply_command(EditorCommand::FreezeFrame {
            clip,
            at,
            duration,
            links: self.link_policy(),
        });
    }

    /// Двигает клип на кадры: с инструментом подрезки едет материал внутри него.
    pub(super) fn nudge_selection(&mut self, frames: i32) {
        let document = self.controller.document();
        let selected = self.state.selection().clips();
        let Some(clip) = selected.last().copied() else {
            self.state.notify(ONE_CLIP_TO_NUDGE);
            return;
        };
        let partners = document.linked_partners(clip);
        if selected
            .iter()
            .any(|other| *other != clip && !partners.contains(other))
        {
            self.state.notify(ONE_CLIP_TO_NUDGE);
            return;
        }
        let kind = match self.state.timeline.tool {
            TimelineTool::Trim => FineTrimKind::Slip { clip },
            TimelineTool::Select | TimelineTool::Split => FineTrimKind::Slide { clip },
        };
        let frame = document.settings().frame_rate().frame_duration();
        let wanted = Time::from_ticks(frame.ticks().saturating_mul(i64::from(frames)));
        let planned = document
            .plan_fine_trim(kind, self.link_policy())
            .and_then(|trim| {
                let by = document.fine_trim_room(&trim)?.clamp(wanted);
                if by == Time::ZERO {
                    return Err(ClipOpError::NoRoomToTrim);
                }
                Ok(EditorCommand::FineTrim { trim, by })
            });
        match planned {
            Ok(command) => self.apply_command(command),
            Err(error) => self.state.notify(clip_error_text(error)),
        }
    }

    fn selected_clips(&self) -> impl Iterator<Item = &Clip> {
        let document = self.controller.document();
        self.state
            .selection()
            .clips()
            .iter()
            .filter_map(|clip| document.clip(*clip))
    }

    /// Повторное нажатие возвращает картинку: отражение — эффект, и его видно в инспекторе.
    pub(super) fn mirror_selection(&mut self) {
        let flip = EffectKind::from(BuiltInEffect::FlipHorizontal);
        self.edit_pictures(|clip| {
            let applied = clip
                .effects()
                .instances()
                .iter()
                .find(|effect| *effect.kind() == flip);
            match applied {
                Some(effect) => EditorCommand::RemoveClipEffect {
                    clip: clip.id(),
                    effect: effect.id(),
                },
                None => EditorCommand::AddClipEffect {
                    clip: clip.id(),
                    kind: flip.clone(),
                    placement: EffectPlacement::Last,
                },
            }
        });
    }

    pub(super) fn rotate_selection(&mut self) {
        let document = self.controller.document();
        let playhead = document.shown_time(self.state.player.playhead());
        let moment = EditMoment::new(document, playhead);
        self.edit_pictures(|clip| {
            let mut style = clip.evaluated_style_at(playhead);
            // Инспектор показывает угол от -180 до 180.
            style.rotation = (style.rotation + 90.0 + 180.0).rem_euclid(360.0) - 180.0;
            EditorCommand::Group(commands_for_look(clip, moment, &style))
        });
    }

    fn edit_pictures(&mut self, edit: impl Fn(&Clip) -> EditorCommand) {
        let document = self.controller.document();
        let commands: Vec<EditorCommand> = self
            .state
            .selection()
            .clips()
            .iter()
            .filter_map(|clip| document.clip(*clip))
            .filter(|clip| clip.accepts_effects_on(EffectTarget::Picture) && !clip.is_adjustment())
            .map(edit)
            .collect();
        if commands.is_empty() {
            self.state.notify(NOT_A_PICTURE);
            return;
        }
        self.apply_command(EditorCommand::Group(commands));
    }

    /// Почему клипа нет в просмотре; `None` — он там. В самом конце монтажа виден последний кадр.
    pub(super) fn out_of_sight(
        &self,
        clip: ClipId,
        beside_playhead: &'static str,
    ) -> Option<&'static str> {
        let document = self.controller.document();
        let mut tracks = document.tracks().iter();
        let track = tracks.find(|track| track.clip(clip).is_some())?;
        if !track.visible() {
            return Some(HIDDEN_TRACK);
        }
        let at = document.shown_time(self.state.player.playhead());
        let is_shown = track.clip(clip)?.timeline().contains(at);
        (!is_shown).then_some(beside_playhead)
    }

    pub(super) fn crop_selection(&mut self) {
        let subject = self
            .controller
            .document()
            .sole_subject(self.state.selection().clips())
            .filter(|clip| clip.has_material())
            .filter(|clip| clip.accepts_effects_on(EffectTarget::Picture))
            .map(Clip::id);
        match subject {
            Some(clip) => {
                if let Some(reason) = self.out_of_sight(clip, CROP_OUT_OF_SIGHT) {
                    self.state.notify(reason);
                    return;
                }
                self.state.mask_tool.close();
                self.state.pin_tool.close();
                self.state.color_hand.put_away();
                self.state.track_tool.close();
                self.state.canvas.enter_crop_mode(clip);
                // Обрезка — один жест до Apply: иначе ни Cancel, ни Escape её не вернут.
                self.apply_actions(vec![EditorAction::BeginGesture]);
            }
            None => self.state.notify("Select one video clip to crop."),
        }
    }

    pub(super) fn gap_policy(&self) -> GapPolicy {
        GapPolicy::of_magnet(self.state.timeline.main_magnet)
    }

    pub(super) fn link_policy(&self) -> LinkPolicy {
        LinkPolicy::of(self.state.timeline.linked_tracks)
    }

    pub(super) fn apply_command(&mut self, command: EditorCommand) {
        self.apply_actions(vec![EditorAction::Command(command)]);
    }

    /// Выделенные клипы под курсором; если таких нет — верхний клип под ним.
    pub(super) fn clips_at_playhead(&self) -> Vec<ClipId> {
        let crossing: Vec<ClipId> = self.crossing_playhead().map(Clip::id).collect();
        let selected: Vec<ClipId> = crossing
            .iter()
            .copied()
            .filter(|clip| self.state.is_clip_selected(*clip))
            .collect();
        if selected.is_empty() {
            crossing.into_iter().take(1).collect()
        } else {
            selected
        }
    }

    /// Клипы незапертых дорожек, которые можно разрезать под курсором, сверху вниз.
    fn crossing_playhead(&self) -> impl Iterator<Item = &Clip> {
        let at = self.edit_point();
        self.shown_clips().filter(move |clip| clip.start() < at)
    }

    /// Клипы незапертых дорожек, чей кадр сейчас под курсором, сверху вниз. На склейке это
    /// правый клип: его и видно на экране.
    pub(super) fn shown_clips(&self) -> impl Iterator<Item = &Clip> {
        let at = self.edit_point();
        self.controller
            .document()
            .tracks()
            .iter()
            .filter(|track| !track.locked())
            .flat_map(|track| track.clips())
            .filter(move |clip| clip.timeline().contains(at))
    }

    /// Место правки под курсором.
    pub(super) fn edit_point(&self) -> Time {
        let playhead = self.state.player.playhead();
        self.controller.document().edit_point(playhead)
    }
}
