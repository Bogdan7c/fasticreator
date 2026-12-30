//! Титры, фигуры, эффекты и переходы из библиотеки: выбирает клип и отправляет команду документу.

use super::EditorApp;
use super::aim_effect::DroppedTable;
use super::file_dialogs::FilePurpose;
use super::shelf_desk::Awaited;
use crate::editor::{EditorAction, EditorCommand, PhysicsEdit};
use crate::effect_library::LutKey;
use crate::engine::visible_area;
use crate::library::{CreativeEntry, DEFAULT_TEXT_DURATION, DEFAULT_TRANSITION_DURATION};
use crate::library::{LibraryTab, Tied, WorldPiece};
use crate::model::creative::{EffectInstance, EffectPlacement};
use crate::model::creative::{EffectKind, Joint, Transition};
use crate::model::difference::DocumentObject;
use crate::model::effects::EffectTarget;
use crate::model::ids::EffectId;
use crate::model::ids::{ClipId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::lut::{LutSettings, fitting_input};
use crate::model::mask::MaskVector;
use crate::model::motion::{Edge, MotionKind};
use crate::model::physics::{Physics, PhysicsKnob, PhysicsRole, Pieces};
use crate::model::project::{Clip, ClipOpError, ClipSpec, Project, stream_of};
use crate::model::project::{LinkPolicy, Material, MotionEdit};
use crate::model::shape::{Shape, ShapeBuild, ShapeKind};
use crate::model::simulation::ParticlePreset;
use crate::model::source_color::SourceColor;
use crate::model::time::{Time, TimeRange, TimeSpan};
use crate::shelves::Deed;
use crate::title_styles::StylePlace;
use crate::ui::inspector::EffectListRequest;
use crate::ui::notices;
use crate::ui::timeline::{CreativeDrop, layer_range};
use color::Lut;
use effect_catalog::Effect;
use property::Id;
use std::sync::Arc;

/// Куда кладут эффект из библиотеки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectDestination {
    Clips(Vec<ClipId>),
    /// Отдельный слой; `pointed` — дорожка, на которую его отпустили.
    Layer {
        range: TimeRange,
        pointed: Option<TrackId>,
    },
}

impl EditorApp {
    /// Новый текст появляется под курсором.
    pub(super) fn create_title(&mut self) {
        self.create_text(CreativeEntry::Title, self.edit_point());
    }

    pub(super) fn create_subtitle(&mut self) {
        self.create_text(CreativeEntry::Subtitle, self.edit_point());
    }

    pub(super) fn create_styled_title(&mut self, style: StylePlace) {
        self.create_text(CreativeEntry::TitleStyle(style), self.edit_point());
    }

    /// Пока выделена графика, новая фигура ложится внутрь неё.
    pub(super) fn create_shape(&mut self, kind: ShapeKind) {
        self.enter_selected_graphic();
        // Путь ведут рукой: плитка пера даёт само перо, а не готовую линию.
        if kind.build() == ShapeBuild::Path {
            self.state.draw_tool.pick(kind);
            return;
        }
        self.create_text(CreativeEntry::Shape(kind), self.edit_point());
    }

    /// Частицы, как и фигура, ложатся внутрь выделенной графики.
    pub(super) fn create_particles(&mut self, preset: Id) {
        self.enter_selected_graphic();
        self.create_text(CreativeEntry::Particles(preset), self.edit_point());
    }

    /// Сила действует на то, что рядом с ней на дорожках, поэтому тоже ложится внутрь графики.
    pub(super) fn create_world_piece(&mut self, piece: WorldPiece) {
        self.enter_selected_graphic();
        if piece.connects() && self.tie_to_selected(piece) {
            return;
        }
        // С середины падения сила или земля появились бы посреди действия: они нужны всё время.
        let frame = self.controller.document().settings().frame_size();
        let content = self.controller.document().content_duration();
        let end = if content > Time::ZERO {
            content
        } else {
            DEFAULT_TEXT_DURATION
        };
        let whole = TimeRange::assume(Time::ZERO, end);
        let range = match piece {
            WorldPiece::Matter(_) => self.range_of_matter(whole),
            _ => whole,
        };
        self.insert_text(piece.spec(frame, range, None));
    }

    /// Вода начинает литься там, где стоит курсор, и льётся до конца монтажа, но не слишком долго: каждую её секунду надо
    /// посчитать. Длиннее её тянут за край.
    fn range_of_matter(&self, montage: TimeRange) -> TimeRange {
        let start = self.edit_point().max(Time::ZERO);
        let left = montage.end().ticks() - start.ticks();
        // У самого конца монтажа вода длится, как новый титр.
        let longest = self.workspace.settings().longest_new_matter();
        let length = left.max(DEFAULT_TEXT_DURATION.ticks());
        let length = length.min(longest.ticks());
        TimeRange::assume(start, Time::from_ticks(start.ticks() + length))
    }

    /// Привязывает связь к выделенному предмету. Предмет без физики её получает: привязывать неподвижное незачем.
    fn tie_to_selected(&mut self, piece: WorldPiece) -> bool {
        let document = self.controller.document();
        let selected = document.sole_subject(self.state.selection().clips());
        let Some(object) = selected.filter(|clip| clip.can_have_body() && !clip.is_open_line())
        else {
            return false;
        };
        let Some(tied) = tied_to(document, object, self.controller.knowledge()) else {
            return false;
        };
        let frame = document.settings().frame_size();
        let spec = piece.spec(frame, object.timeline(), Some(tied));
        let mut commands = Vec::new();
        if object.physics().is_none() {
            let mut physics = Physics::new(PhysicsRole::Solid);
            // Вывеска висит целой, а не рассыпается на буквы, как падающий титр.
            physics.set_constant(PhysicsKnob::Pieces.id(), &Pieces::Whole.value());
            commands.push(EditorCommand::EditPhysics {
                clip: object.id(),
                edit: PhysicsEdit::Add(Box::new(physics)),
            });
        }
        let spec = document.fitted_inside(spec);
        commands.push(EditorCommand::ConnectClip { spec });
        let command = match commands.len() {
            1 => commands.remove(0),
            _ => EditorCommand::Group(commands),
        };
        self.apply_actions(vec![EditorAction::Command(command)]);
        true
    }

    /// Ставит титр, фигуру, частицы или графику. Отдаёт поставленные клипы: при отказе их нет, а причина уже на экране.
    pub(super) fn create_text(&mut self, entry: CreativeEntry, at: Time) -> Vec<ClipId> {
        match entry {
            CreativeEntry::Chart(kind) => return self.create_chart(kind, at),
            CreativeEntry::Counter => return self.create_counter(at),
            CreativeEntry::Template(key) => return self.place_template(key, at),
            CreativeEntry::Instrument(kind) => {
                self.place_instrument(kind, at, None);
                return self.state.selection().clips().to_vec();
            }
            _ => {}
        }
        let start = at.max(Time::ZERO);
        let end = start.ticks().saturating_add(DEFAULT_TEXT_DURATION.ticks());
        let range = TimeRange::assume(start, Time::from_ticks(end));
        if let CreativeEntry::Particles(preset) = entry {
            let Some(preset) = ParticlePreset::find(preset) else {
                return Vec::new();
            };
            let document = self.controller.document();
            let simulation = preset.simulation(document.settings().frame_size());
            // Снег идёт над всем, что под ним, а искры — вспышка в одном месте.
            let range = if preset.is_aimed() {
                range
            } else {
                self.range_over_montage(start)
            };
            return self.insert_text(ClipSpec::simulation(preset.name(), simulation, range));
        }
        if let CreativeEntry::World(piece) = entry {
            let frame = self.controller.document().settings().frame_size();
            // Сила действует на весь монтаж, а воду кладут туда, куда показали.
            let range = match piece {
                WorldPiece::Matter(_) => range,
                _ => self.range_over_montage(start),
            };
            return self.insert_text(piece.spec(frame, range, None));
        }
        if let CreativeEntry::Shape(kind) = entry {
            let frame = self.controller.document().settings().frame_size();
            return self.insert_text(ClipSpec::shape(Shape::fitting(kind, frame), range));
        }
        if let CreativeEntry::Drawing(compound) = entry {
            let whole = self
                .controller
                .document()
                .whole_clip(Material::Compound(compound), start);
            return match whole {
                Ok(spec) => self.insert_text(spec),
                Err(error) => {
                    self.state.notify(notices::clip_error_text(error));
                    Vec::new()
                }
            };
        }
        let spec = match entry {
            CreativeEntry::Subtitle => ClipSpec::subtitle("Subtitle", "Subtitle", range),
            _ => ClipSpec::text("Title", "Title", range),
        };
        let frame = self.controller.document().settings().frame_size();
        let mut spec = spec.with_text_fitted_to(frame);
        if let CreativeEntry::TitleStyle(style) = entry
            && let Some(template) = self.state.title_styles.get(style)
        {
            spec = spec.with_text_template(template);
        }
        self.insert_text(spec)
    }

    /// Плитку отпустили на дорожках: те же правки, что и по щелчку, но место назвал указатель.
    pub(super) fn apply_creative_drop(&mut self, drop: CreativeDrop) {
        match drop {
            CreativeDrop::Text { entry, at } => {
                self.create_text(entry, at);
            }
            CreativeDrop::OnClip { entry, clip, at } => match entry {
                CreativeEntry::Effect { .. } | CreativeEntry::LutFile | CreativeEntry::Lut(_) => {
                    self.put_effect(entry, EffectDestination::Clips(vec![clip]));
                }
                CreativeEntry::Transition(id) => {
                    if let Some(effect) = self.library_effect(id) {
                        let joint = self.controller.document().joint_at(clip, at);
                        self.put_transition(joint, &effect);
                    }
                }
                CreativeEntry::Title
                | CreativeEntry::Subtitle
                | CreativeEntry::TitleStyle(_)
                | CreativeEntry::Shape(_)
                | CreativeEntry::Particles(_)
                | CreativeEntry::World(_)
                | CreativeEntry::Chart(_)
                | CreativeEntry::Counter
                | CreativeEntry::Instrument(_)
                | CreativeEntry::Drawing(_)
                | CreativeEntry::Template(_) => {
                    self.create_text(entry, at);
                }
            },
            CreativeDrop::Layer {
                entry,
                range,
                pointed,
            } => {
                self.put_effect(entry, EffectDestination::Layer { range, pointed });
            }
            CreativeDrop::Instrument { kind, at, pointed } => {
                self.place_instrument(kind, at, pointed);
            }
            CreativeDrop::Missed => self.state.notify("Drop it on a clip."),
        }
    }

    pub(super) fn insert_text(&mut self, spec: ClipSpec) -> Vec<ClipId> {
        let spec = self.controller.document().fitted_inside(spec);
        let done = self.carry_out(EditorCommand::ConnectClip { spec });
        done.map_or_else(Vec::new, |done| done.change().placed_clips())
    }

    /// Щелчок по плитке: эффект получает выделенный клип, а без выделения встаёт слоем.
    pub(super) fn add_library_effect(&mut self, id: Id) {
        let destination = self.selected_destination();
        self.put_library_effect(id, destination);
    }

    fn put_library_effect(&mut self, id: Id, destination: EffectDestination) -> Option<EffectId> {
        let effect = self.library_effect(id)?;
        self.add_effect_to(destination, EffectKind::from(&effect))
    }

    /// Эффект по имени плитки. О пропаже говорит сам: папку могли удалить, пока плитку несли.
    fn library_effect(&mut self, id: Id) -> Option<Arc<Effect>> {
        let effect = self.state.effects.effect(id).cloned();
        if effect.is_none() {
            self.state.notify(notices::EFFECT_IS_GONE);
        }
        effect
    }

    #[cfg(test)]
    pub(super) fn add_effect_to_selection(&mut self, kind: EffectKind) {
        let destination = self.selected_destination();
        self.add_effect_to(destination, kind);
    }

    /// Кладёт эффект слоем в текущий момент, даже если выделен клип.
    pub(super) fn add_layer_at_playhead(&mut self, entry: CreativeEntry) {
        let destination = self.layer_at_playhead();
        self.put_effect(entry, destination);
    }

    fn selected_destination(&self) -> EffectDestination {
        match self.state.selection().clips() {
            [] => self.layer_at_playhead(),
            clips => EffectDestination::Clips(clips.to_vec()),
        }
    }

    fn layer_at_playhead(&self) -> EffectDestination {
        EffectDestination::Layer {
            range: self.range_over_montage(self.edit_point()),
            pointed: None,
        }
    }

    /// Время того, что ложится поверх всего монтажа, начиная со `start`.
    fn range_over_montage(&self, start: Time) -> TimeRange {
        let document = self.controller.document();
        let project = TimeSpan::of_project(document.content_duration());
        let timeline = &self.state.timeline;
        layer_range(
            document,
            timeline.view(project, timeline.body_width()),
            start,
        )
    }

    /// Кладёт эффект плитки. Отдаёт его, если он сразу встал на клип: слой и таблица, которую ещё читают, — это `None`.
    pub(super) fn put_effect(
        &mut self,
        entry: CreativeEntry,
        destination: EffectDestination,
    ) -> Option<EffectId> {
        match entry {
            CreativeEntry::Effect { id, .. } => self.put_library_effect(id, destination),
            CreativeEntry::LutFile => {
                self.ask_for_file(FilePurpose::Lut(destination));
                None
            }
            CreativeEntry::Lut(key) => {
                self.put_library_lut(key, destination, None);
                None
            }
            CreativeEntry::Title
            | CreativeEntry::Subtitle
            | CreativeEntry::TitleStyle(_)
            | CreativeEntry::Chart(_)
            | CreativeEntry::Counter
            | CreativeEntry::Instrument(_)
            | CreativeEntry::Shape(_)
            | CreativeEntry::Particles(_)
            | CreativeEntry::World(_)
            | CreativeEntry::Drawing(_)
            | CreativeEntry::Template(_)
            | CreativeEntry::Transition(_) => None,
        }
    }

    fn add_effect_to(
        &mut self,
        destination: EffectDestination,
        kind: EffectKind,
    ) -> Option<EffectId> {
        match destination {
            EffectDestination::Clips(clips) => self.add_effect(&clips, kind),
            EffectDestination::Layer { range, pointed } => {
                self.add_layer(kind, range, pointed);
                None
            }
        }
    }

    fn add_layer(&mut self, effect: EffectKind, range: TimeRange, pointed: Option<TrackId>) {
        let stream = stream_of(effect.target().unwrap_or(EffectTarget::Picture));
        let place = self
            .controller
            .document()
            .layer_place(stream, range, pointed);
        match place {
            Ok(place) => {
                let command = EditorCommand::AddEffectLayer {
                    effect,
                    range,
                    place,
                };
                self.apply_actions(vec![EditorAction::Command(command)]);
            }
            Err(error) => self.state.notify(notices::clip_error_text(error)),
        }
    }

    /// Что просят у списка правок клипа.
    pub(super) fn follow_effect_list(&mut self, request: EffectListRequest) {
        match request {
            EffectListRequest::Choose { clip, effect } => {
                self.state.choose_effect(clip, effect);
            }
            EffectListRequest::AddCorrection { clip, add } => {
                self.open_added(add, clip);
            }
            EffectListRequest::AddFolder { clip, content } => {
                self.open_added(EditorCommand::AddEffectFolder { clip, content }, clip);
            }
            EffectListRequest::OpenLibrary => {
                self.state.library.select_tab(LibraryTab::Effects);
            }
        }
    }

    fn add_effect(&mut self, selected: &[ClipId], kind: EffectKind) -> Option<EffectId> {
        let target = kind.target().unwrap_or(EffectTarget::Picture);
        let Some(clip) = self.controller.document().effect_receiver(selected, target) else {
            self.state.notify(match (selected.is_empty(), target) {
                (true, _) => "Select a clip first.",
                (false, EffectTarget::Picture) => "This clip has no picture.",
                (false, EffectTarget::Sound) => "This clip has no sound.",
            });
            return None;
        };
        self.place_effect(clip, kind, EffectPlacement::Last)
    }

    /// Ставит эффект на клип и открывает его в инспекторе. `None` — клип его не принял.
    pub(super) fn place_effect(
        &mut self,
        clip: ClipId,
        kind: EffectKind,
        placement: EffectPlacement,
    ) -> Option<EffectId> {
        let add = EditorCommand::AddClipEffect {
            clip,
            kind,
            placement,
        };
        self.open_added(add, clip)
    }

    /// Выполняет команду и открывает эффект, который она добавила на `clip`.
    fn open_added(&mut self, command: EditorCommand, clip: ClipId) -> Option<EffectId> {
        let created: Vec<_> = self.changed_by(command)?.created().collect();
        let known = self.controller.document().clip(clip)?;
        let mut effects = known.effects().instances().iter().map(EffectInstance::id);
        let added = effects.find(|id| created.contains(&DocumentObject::Effect(*id)))?;
        if !self.answers_late() {
            self.state.reveal_effect(clip, added);
        }
        Some(added)
    }

    pub(super) fn add_lut_to_selection(&mut self) {
        let destination = self.selected_destination();
        self.ask_for_file(FilePurpose::Lut(destination));
    }

    /// Таблица из файла, который выбрал человек. Читает файл хозяин полок, а на полку он не ложится.
    pub(super) fn add_lut(&mut self, destination: EffectDestination, file: std::path::PathBuf) {
        self.ask_for_table(destination, file, None);
    }

    fn ask_for_table(
        &mut self,
        destination: EffectDestination,
        file: std::path::PathBuf,
        dropped: Option<DroppedTable>,
    ) {
        let awaited = Awaited::Table {
            destination,
            dropped,
            asked: self.turn_of_request(),
        };
        self.ask_shelf(Deed::ReadTable { file }, awaited);
    }

    /// Прочитанная таблица ложится туда, куда её просили. `None` — слой или клип, который её не принял.
    pub(super) fn put_table(
        &mut self,
        destination: EffectDestination,
        table: Arc<Lut>,
    ) -> Option<EffectId> {
        let source = match &destination {
            EffectDestination::Clips(clips) => self.color_of(clips),
            // Слой видит уже готовую картинку.
            EffectDestination::Layer { .. } => SourceColor::AsRecorded,
        };
        let input = fitting_input(&table, source);
        self.add_effect_to(destination, EffectKind::Lut(LutSettings::new(table, input)))
    }

    /// Таблица из папки пользователя: по щелчку она ложится туда же, куда и эффект.
    pub(super) fn add_library_lut(&mut self, key: LutKey) {
        let destination = self.selected_destination();
        self.put_library_lut(key, destination, None);
    }

    /// Таблицу ещё прочтут, и встанет она в одном из следующих кадров. `dropped` — её бросили на картинку, и ограничить её надо тем, что
    /// под рукой.
    pub(super) fn put_library_lut(
        &mut self,
        key: LutKey,
        destination: EffectDestination,
        dropped: Option<DroppedTable>,
    ) {
        let file = self.state.effects.luts().get(key);
        match file.map(|lut| lut.path().to_owned()) {
            Some(file) => self.ask_for_table(destination, file, dropped),
            None => self.state.notify(notices::LUT_IS_GONE),
        }
    }

    /// Чем снят тот из клипов, который получит эффект.
    pub(super) fn color_of(&self, clips: &[ClipId]) -> SourceColor {
        let document = self.controller.document();
        document
            .effect_receiver(clips, EffectTarget::Picture)
            .and_then(|clip| document.clip(clip)?.media_source())
            .and_then(|media| document.media_source(media))
            .map_or(SourceColor::AsRecorded, |source| source.color())
    }

    pub(super) fn add_library_transition(&mut self, id: Id) {
        let Some(effect) = self.library_effect(id) else {
            return;
        };
        let selected = self.state.selection().transition();
        let mut transitions = self.controller.document().transitions().iter();
        // Выделен сам переход: плитка меняет его вид, а не ищет другую склейку.
        if let Some(joined) = transitions.find(|item| Some(item.id()) == selected) {
            let command = switch_command(joined, &effect);
            self.apply_actions(vec![EditorAction::Command(command)]);
            return;
        }
        let selected = self.state.selection().clips();
        let document = self.controller.document();
        let joint = document.joint_for_selection(selected, self.state.player.playhead());
        self.put_transition(joint, &effect);
    }

    /// Ставит переход. Если он тут уже есть, меняется его вид. Связанный звук двух клипов
    /// сводится той же длительностью.
    fn put_transition(&mut self, joint: Result<Joint, ClipOpError>, effect: &Arc<Effect>) {
        let joint = match joint {
            Ok(joint) => joint,
            Err(error) => {
                self.state.notify(notices::clip_error_text(error));
                return;
            }
        };
        let edge = match joint {
            Joint::Entrance(clip) => Some((clip, Edge::In)),
            Joint::Exit(clip) => Some((clip, Edge::Out)),
            Joint::Cut { .. } => None,
        };
        if let Some((clip, edge)) = edge {
            self.put_on_edge(clip, edge, effect);
            return;
        }
        let document = self.controller.document();
        let command = match transition_command(document, joint, effect) {
            replace @ EditorCommand::SetTransitionKind { .. } => replace,
            add => {
                let sound = document
                    .linked_joint(joint)
                    .filter(|joint| existing_transition(document, *joint).is_none())
                    .map(|joint| transition_command(document, joint, effect));
                EditorCommand::Group(std::iter::once(add).chain(sound).collect())
            }
        };
        self.apply_actions(vec![EditorAction::Command(command)]);
        // Поставленный переход сразу выделен: его длина и вид — в инспекторе.
        let added = existing_transition(self.controller.document(), joint);
        if let Some(added) = added.map(Transition::id) {
            self.state.select_transition(added);
        }
    }
}

impl EditorApp {
    /// Переход на свободном краю — движение клипа. Стоящий там меняет вид и сохраняет длину.
    fn put_on_edge(&mut self, clip: ClipId, edge: Edge, effect: &Arc<Effect>) {
        let document = self.controller.document();
        let known = document.clip(clip).and_then(|clip| {
            let mut motions = clip.motions().as_slice().iter();
            motions.find_map(|motion| match motion.kind() {
                MotionKind::Join {
                    edge: own,
                    duration,
                    effect,
                } if *own == edge => Some((*duration, effect.clone())),
                _ => None,
            })
        });
        let usual = self.state.motion_length;
        let (duration, effect) = match known {
            Some((duration, known)) => (duration, known.switched_to(effect)),
            None => {
                let duration = usual.unwrap_or(DEFAULT_TRANSITION_DURATION);
                (duration, EffectKind::from(effect))
            }
        };
        let kind = MotionKind::Join {
            edge,
            duration,
            effect,
        };
        let edit = MotionEdit::Add(kind);
        let command = EditorCommand::EditClipMotion { clip, edit };
        self.apply_actions(vec![EditorAction::Command(command)]);
        // Клип выделен: длина и ручки перехода — в его разделе Animate.
        let links = LinkPolicy::of(self.state.timeline.linked_tracks);
        let pair = self.controller.document().with_partners(&[clip], links);
        self.state.set_selection(&pair, false);
    }
}

fn existing_transition(document: &Project, joint: Joint) -> Option<&Transition> {
    let mut transitions = document.transitions().iter();
    transitions.find(|item| item.joint() == joint)
}

/// Меняет вид стоящего перехода. Тот же самый сохраняет свои ручки.
fn switch_command(transition: &Transition, effect: &Arc<Effect>) -> EditorCommand {
    EditorCommand::SetTransitionKind {
        transition: transition.id(),
        kind: transition.kind().switched_to(effect),
    }
}

fn transition_command(document: &Project, joint: Joint, effect: &Arc<Effect>) -> EditorCommand {
    if let Some(transition) = existing_transition(document, joint) {
        return switch_command(transition, effect);
    }
    let longest = document.longest_transition(joint);
    EditorCommand::AddTransition {
        joint,
        duration: longest.map_or(DEFAULT_TRANSITION_DURATION, |longest| {
            longest.min(DEFAULT_TRANSITION_DURATION)
        }),
        kind: EffectKind::from(effect),
    }
}

/// За какое место предмета взяться сверху: там, где он стоит, когда его отпускают.
fn tied_to(document: &Project, object: &Clip, knowledge: &Knowledge) -> Option<Tied> {
    let start = object.start();
    let at = object
        .released_at()
        .map_or(start, |released| released.max(start));
    let area = visible_area(document, object, at, knowledge)?;
    let look = object.posed_look_at(at, &document.sights_of(object.id(), knowledge));
    let above = MaskVector::new(0.0, area.size.y / 2.0);
    let top = look.on_frame(area.center.minus(above));
    Some(Tied {
        grip: document.grip_at(object.id(), top, at, knowledge).ok()?,
        top,
        middle: look.on_frame(area.center),
    })
}
