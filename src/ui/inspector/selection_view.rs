//! Read-only срез выделения для контекстного инспектора.
//!
//! Этот модуль намеренно не хранит состояние интерфейса и не меняет `Project`: он отвечает на
//! вопросы «что именно выбрано», «какие свойства допустимы» и строит готовые editor-команды.
//! Благодаря этому UI не читает внутренние поля модели и не может адресовать клип по позиции.

mod narrowed;

use crate::curve_shelf::CurveShelf;
use crate::editor::EditorCommand;
use crate::editor::style_edit::{EditMoment, commands_for_look, commands_for_reset};
use crate::engine::{drawn_points, visible_area};
use crate::model::clip_style::{ClipStyle, ObjectAlignment};
use crate::model::effects::EffectTarget;
use crate::model::ids::{ClipId, EffectId, MediaId};
use crate::model::keyframe::{Bend, StyleParameter};
use crate::model::knowledge::Knowledge;
use crate::model::knowledge::KnownProject;
use crate::model::mask::MaskVector;
use crate::model::media::MediaKind;
use crate::model::motion_blur::MotionBlur;
use crate::model::project::{
    Clip, ClipContent, ClipFades, ClipMotion, ClipPace, GapPolicy, LinkPolicy, MotionEdit, Project,
    Speed,
};
use crate::model::settings::FrameSize;
use crate::model::sound_care::VoiceCare;
use crate::model::speed_curve::{Focus, SpeedCurve, SpeedPreset, SpeedRendering};
use crate::model::steadiness::Steadiness;
use crate::model::time::Time;
use crate::state::motion_sound::MotionSound;
use crate::state::recording::RecordingDesk;
use crate::state::selection::ClipSelection;

/// Причина, почему секция свойств недоступна для редактирования.
pub const TRACK_LOCKED_REASON: &str = "Unlock every selected track before editing.";

/// Одно значение свойства либо честное смешанное состояние нескольких выбранных клипов.
///
/// `Mixed` не подменяется первым клипом: это не позволяет случайно перезаписать значение,
/// которое пользователь ещё не редактировал явно.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PropertyValue<T> {
    /// У всех выбранных объектов совпадает одно значение.
    Single(T),
    /// Хотя бы два выбранных объекта хранят разные значения.
    Mixed,
}

impl<T> PropertyValue<T> {
    /// Возвращает общее значение, если его действительно можно показать без догадки.
    pub(crate) fn single(&self) -> Option<&T> {
        match self {
            Self::Single(value) => Some(value),
            Self::Mixed => None,
        }
    }

    /// Сообщает, нужно ли контролу рисовать состояние `Mixed`.
    pub(crate) const fn is_mixed(&self) -> bool {
        matches!(self, Self::Mixed)
    }
}

/// Capabilities, общие для всех выбранных объектов.
///
/// Секция появляется только если её можно применить к каждому объекту набора. Это исключает,
/// например, показ crop аудиоклипу и не даёт multi-edit частично обработать выделение.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SelectionCapabilities {
    /// Любой визуальный объект: видеоклип (в том числе изображение в текущей модели) или текст.
    pub(crate) visual: bool,
    /// Видеопоток; текущая модель использует его и для импортированных изображений.
    pub(crate) video: bool,
    /// Аудиопоток.
    pub(crate) audio: bool,
    /// Собственный текст проекта.
    pub(crate) text: bool,
    /// Слой эффектов: своей картинки или звука нет.
    pub(crate) layer: bool,
}

/// Один выбранный клип вместе с тем, можно ли менять его дорожку.
#[derive(Debug, Clone, Copy)]
struct SelectionItem<'project> {
    /// Устойчивый адрес клипа, а не позиция в дорожке.
    id: ClipId,
    /// Read-only клип, принадлежащий документу.
    clip: &'project Clip,
    /// Замок дорожки проверяется повторно моделью при исполнении команды.
    track_locked: bool,
}

/// Read-only представление действующего выделения.
///
/// Набор собирается заново каждый кадр из `Project` и `ClipSelection`. Поэтому удаления,
/// undo/redo и смена проекта не оставляют здесь stale ссылок или самостоятельной копии модели.
#[derive(Debug, Clone)]
pub(crate) struct InspectorSelection<'project> {
    document: KnownProject<'project>,
    /// Документ до начатой протяжки. Правка, которая умножает прежнее значение, считается от
    /// него: иначе каждый кадр протяжки умножал бы уже умноженное.
    before_drag: &'project Project,
    /// Анимированные свойства показываются и правятся такими, какие они на курсоре.
    moment: EditMoment,
    /// Выбранные существующие клипы в порядке выделения.
    items: Vec<SelectionItem<'project>>,
    /// Capabilities — пересечение возможностей всех объектов, а не объединение.
    capabilities: SelectionCapabilities,
    /// Что делают соседи, когда правка меняет длину клипа.
    gap: GapPolicy,
    links: LinkPolicy,
    /// Клип, у которого точка вращения показана на кадре.
    pivot_subject: Option<ClipId>,
    /// Свои плавности для меню ключей.
    curves: Option<&'project CurveShelf>,
    /// Какой звук предложить ручке, которую поведёт он.
    sound: MotionSound,
    recording: Option<&'project RecordingDesk>,
    /// Клип и эффект, которым сужен разговор об эффектах: эффект только что положен на несколько клипов, а ручки открыты у
    /// одного из них.
    narrowed: Option<(ClipId, EffectId)>,
}

impl<'project> InspectorSelection<'project> {
    /// Собрать read-only срез по устойчивым идентификаторам из UI selection.
    pub(crate) fn from_project(
        known: KnownProject<'project>,
        selection: &ClipSelection,
        playhead: Time,
    ) -> Self {
        let project = known.project();
        let moment = EditMoment::new(project, playhead);
        let mut items = Vec::new();
        for clip_id in selection.clips() {
            let Some((clip, track_locked)) = project
                .tracks()
                .iter()
                .find_map(|track| track.clip(*clip_id).map(|clip| (clip, track.locked())))
            else {
                // Удалённый между кадрами клип не участвует в инспекторе и не получает команд.
                continue;
            };
            items.push(SelectionItem {
                id: *clip_id,
                clip,
                track_locked,
            });
        }
        Self::from_items(known, items, moment)
    }

    pub(crate) fn with_document_before_drag(mut self, before_drag: &'project Project) -> Self {
        self.before_drag = before_drag;
        self
    }

    /// Политики монтажа из панели таймлайна: правка длины здесь и там двигает соседей одинаково.
    pub(crate) fn with_policies(mut self, gap: GapPolicy, links: LinkPolicy) -> Self {
        self.gap = gap;
        self.links = links;
        self
    }

    /// Как проходить новые точки пути и у какого клипа точка вращения показана на кадре.
    pub(crate) fn with_path_tools(mut self, bend: Bend, pivot: Option<ClipId>) -> Self {
        self.moment = self.moment.bending(bend);
        self.pivot_subject = pivot;
        self
    }

    pub(crate) const fn with_curves(mut self, curves: &'project CurveShelf) -> Self {
        self.curves = Some(curves);
        self
    }

    pub(crate) fn with_sound(mut self, sound: &MotionSound) -> Self {
        self.sound = sound.clone();
        self
    }

    pub(crate) const fn with_recording(mut self, desk: &'project RecordingDesk) -> Self {
        self.recording = Some(desk);
        self
    }

    pub(crate) const fn recording(&self) -> Option<&'project RecordingDesk> {
        self.recording
    }

    pub(crate) const fn sound(&self) -> &MotionSound {
        &self.sound
    }

    pub(crate) const fn curves(&self) -> Option<&'project CurveShelf> {
        self.curves
    }

    /// Просили ли показать точку вращения единственного выбранного клипа на кадре.
    pub(crate) fn pivot_on_picture(&self) -> bool {
        let clip = self.single_clip().map(Clip::id);
        clip.is_some() && clip == self.pivot_subject
    }

    fn from_items(
        document: KnownProject<'project>,
        items: Vec<SelectionItem<'project>>,
        moment: EditMoment,
    ) -> Self {
        let capabilities = SelectionCapabilities {
            visual: all_items(&items, is_visual),
            video: all_items(&items, is_video),
            audio: all_items(&items, is_audio),
            text: all_items(&items, is_text),
            layer: all_items(&items, Clip::is_adjustment),
        };
        Self {
            document,
            before_drag: document.project(),
            items,
            capabilities,
            moment,
            gap: GapPolicy::Keep,
            links: LinkPolicy::PreserveLinks,
            pivot_subject: None,
            curves: None,
            sound: MotionSound::default(),
            recording: None,
            narrowed: None,
        }
    }

    /// Только картинка или только звук выделения: видео и его звук лежат на таймлайне
    /// связанной парой, а правятся на разных вкладках инспектора.
    /// Клипы, какими их зовёт язык.
    pub(super) fn named(&self) -> Vec<protocol::ObjectId> {
        let clips = self.items.iter().map(|item| item.clip.id().value());
        clips.map(protocol::ObjectId::Clip).collect()
    }

    pub(crate) fn part(&self, target: EffectTarget) -> Self {
        let items = self
            .items
            .iter()
            // Группа своей картинки не имеет, но место в кадре у неё есть.
            .filter(|item| {
                let clip = item.clip;
                clip.accepts_effects_on(target)
                    || target == EffectTarget::Picture && clip.is_group()
            });
        self.only(items.copied().collect())
    }

    /// Есть ли хотя бы один существующий выбранный клип.
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Число объектов, к которым применится команда.
    /// Как смазано движение в этом проекте.
    pub(crate) fn project_blur(&self) -> MotionBlur {
        self.document.settings().motion_blur()
    }

    pub(crate) fn clip_ids(&self) -> Vec<ClipId> {
        self.items.iter().map(|item| item.id).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// Отдаёт один выбранный клип для keyframe-редактора, не подменяя multi-edit догадкой.
    pub(crate) fn single_clip(&self) -> Option<&Clip> {
        (self.items.len() == 1).then(|| self.items[0].clip)
    }

    pub(crate) fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.items.iter().map(|item| item.clip)
    }

    pub(crate) const fn document(&self) -> &'project Project {
        self.document.project()
    }

    /// Что посчитано о документе: от этого зависит место клипа на экране.
    pub(crate) const fn knowledge(&self) -> &'project Knowledge {
        self.document.knowledge()
    }

    pub(crate) const fn known(&self) -> KnownProject<'project> {
        self.document
    }

    /// Файлы выбранных клипов без повторов. Пусто, если хоть у одного клипа своего файла нет.
    pub(crate) fn source_files(&self) -> Vec<MediaId> {
        let mut files = Vec::new();
        for clip in self.clips() {
            let Some(media) = clip.media_source() else {
                return Vec::new();
            };
            if !files.contains(&media) {
                files.push(media);
            }
        }
        files
    }

    /// Время, для которого показаны значения.
    pub(crate) const fn playhead(&self) -> Time {
        self.moment.at()
    }

    /// Кадр, на котором правка анимированной ручки ставит ключ.
    pub(crate) const fn moment(&self) -> EditMoment {
        self.moment
    }

    /// Общие способности текущего selection view.
    pub(crate) const fn capabilities(&self) -> SelectionCapabilities {
        self.capabilities
    }

    /// Стабильный ключ области egui.
    ///
    /// В него входит весь набор и порядок выделения. Смена выделения создаёт новый ID полей,
    /// значит старый draft/focus физически не может примениться к новому клипу.
    pub(crate) fn scope_key(&self) -> Vec<u64> {
        self.items.iter().map(|item| item.id.value()).collect()
    }

    /// Есть ли среди выбранного хоть что-то на открытой дорожке: добавлять есть куда.
    pub(crate) fn is_any_editable(&self) -> bool {
        self.items.iter().any(|item| !item.track_locked)
    }

    /// Все ли выбранные дорожки открыты для правок.
    pub(crate) fn is_editable(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|item| !item.track_locked)
    }

    /// Значение части `ClipStyle`, общее для selection либо отмеченное как mixed.
    pub(crate) fn style_value<T: Clone + PartialEq>(
        &self,
        read: impl Fn(&ClipStyle) -> T,
    ) -> PropertyValue<T> {
        let looks = self.items.iter().map(|item| self.look(item.clip));
        common_value(looks.map(|look| read(&look)))
    }

    /// Свойство самих клипов, общее для выделения либо смешанное.
    pub(crate) fn clip_value<T: Clone + PartialEq>(
        &self,
        read: impl Fn(&Clip) -> T,
    ) -> PropertyValue<T> {
        common_value(self.items.iter().map(|item| read(item.clip)))
    }

    /// Самый короткий выбранный клип.
    pub(crate) fn shortest_duration(&self) -> Time {
        let durations = self.items.iter().map(|item| item.clip.duration());
        durations.min().unwrap_or(Time::ZERO)
    }

    /// Снимает все движения картинки.
    pub(crate) fn remove_motions(&self) -> Option<EditorCommand> {
        let moving = self
            .items
            .iter()
            .filter(|item| !item.clip.motions().is_empty());
        let parts = moving.map(|item| EditorCommand::EditClipMotion {
            clip: item.id,
            edit: MotionEdit::Replace(Vec::new()),
        });
        pack_commands(parts.collect())
    }

    /// Меняет нарастание и затухание каждого клипа звука, не трогая остальное.
    pub(crate) fn change_fades(
        &self,
        change: impl Fn(ClipFades) -> ClipFades,
    ) -> Option<EditorCommand> {
        let sounds = self
            .items
            .iter()
            .filter(|item| item.clip.motion_subject().is_none());
        let parts = sounds.filter_map(|item| {
            let fades = change(item.clip.fades());
            (fades != item.clip.fades()).then_some(EditorCommand::SetClipFades {
                clip: item.id,
                fades,
            })
        });
        pack_commands(parts.collect())
    }

    /// Меняет заботу о голосе у клипов, которые берут звук из файла.
    pub(crate) fn change_voice_care(
        &self,
        change: impl Fn(VoiceCare) -> VoiceCare,
    ) -> Option<EditorCommand> {
        let speaking = self.items.iter().filter(|item| item.clip.has_own_voice());
        let parts = speaking.filter_map(|item| {
            let care = change(item.clip.voice_care());
            (care != item.clip.voice_care()).then_some(EditorCommand::SetClipVoiceCare {
                clip: item.id,
                care,
            })
        });
        pack_commands(parts.collect())
    }

    /// Меняет стабилизацию снятых клипов. Остальные клипы выделения остаются как есть.
    pub(crate) fn change_steadiness(
        &self,
        change: impl Fn(&Clip) -> Option<Steadiness>,
    ) -> Option<EditorCommand> {
        let filmed = self.items.iter().map(|item| item.clip);
        let filmed = filmed.filter(|clip| self.document.can_be_steadied(clip));
        let parts = filmed.filter_map(|clip| steadiness_command(clip, change(clip)));
        pack_commands(parts.collect())
    }

    /// Разворачивает клипы, у которых есть ход: стоп-кадры и текст остаются как есть.
    pub(crate) fn set_reversed(&self, reversed: bool) -> Option<EditorCommand> {
        let clips: Vec<ClipId> = self
            .items
            .iter()
            .filter(|item| item.clip.has_material())
            .filter(|item| match item.clip.motion() {
                ClipMotion::Forward => reversed,
                ClipMotion::Reverse => !reversed,
                ClipMotion::Hold => false,
            })
            .map(|item| item.id)
            .collect();
        (!clips.is_empty()).then_some(EditorCommand::SetClipsReversed {
            clips,
            reversed,
            // Инспектор правит ровно то, что выделено; связанный звук выделяется вместе с картинкой.
            links: LinkPolicy::IgnoreLinks,
        })
    }

    /// Скорость клипа в целом; у кривой это средняя.
    pub(crate) fn speed_multiplier(&self) -> PropertyValue<f32> {
        let shown = |item: &SelectionItem<'_>| {
            let leader = self.leader_of(self.document(), item.clip);
            shown_multiplier(leader)
        };
        common_value(self.items.iter().map(shown))
    }

    /// Собрать команду, меняющую ровно названную часть стиля у каждого выбранного клипа.
    ///
    /// Замена идёт через полную `ClipStyle` потому, что это текущая граница модели, но closure
    /// меняет только явно отредактированное поле. Для нескольких клипов используется `Group`,
    /// который контроллер применяет атомарно на staged копии документа.
    pub(crate) fn change_style(
        &self,
        mut change: impl FnMut(&mut ClipStyle),
    ) -> Option<EditorCommand> {
        let mut parts = Vec::new();
        for item in &self.items {
            let mut look = self.look(item.clip);
            change(&mut look);
            parts.extend(commands_for_look(item.clip, self.moment, &look));
        }
        pack_commands(parts)
    }

    /// Ставит каждый клип к краю кадра тем, что у него видно. Клип, у которого сейчас видеть нечего,
    /// остаётся на месте.
    pub(crate) fn align_to_frame(
        &self,
        alignment: ObjectAlignment,
        frame: FrameSize,
    ) -> Option<EditorCommand> {
        let parts = self.items.iter().flat_map(|item| {
            let mut look = self.look(item.clip);
            if let Some(area) = visible_area(
                self.document(),
                item.clip,
                self.playhead(),
                self.knowledge(),
            ) {
                let drawn = drawn_points(
                    self.document(),
                    item.clip,
                    self.playhead(),
                    self.knowledge(),
                );
                look.align_to_frame(alignment, frame, area, &drawn);
            }
            commands_for_look(item.clip, self.moment, &look)
        });
        pack_commands(parts.collect())
    }

    /// Возвращает клипы на места, где они появились.
    /// Место, куда клип возвращает сброс: своё обычное, а в виде графики — то, что в первом виде.
    pub(crate) fn home_of(&self, clip: &Clip) -> MaskVector {
        let base = self.document().clip_beneath(clip.id());
        base.map_or_else(
            || clip.home_place(),
            |base| MaskVector::new(base.style().pos_x, base.style().pos_y),
        )
    }

    pub(crate) fn send_home(&self) -> Option<EditorCommand> {
        let parts = self.items.iter().flat_map(|item| {
            let mut look = self.look(item.clip);
            let home = self.home_of(item.clip);
            (look.pos_x, look.pos_y) = (home.x, home.y);
            commands_for_look(item.clip, self.moment, &look)
        });
        pack_commands(parts.collect())
    }

    /// Сбрасывает часть вида вместе с её ключевыми кадрами.
    pub(crate) fn reset_style(
        &self,
        parameters: &[StyleParameter],
        reset: impl Fn(&Clip, &mut ClipStyle),
    ) -> Option<EditorCommand> {
        let parts = self.items.iter().flat_map(|item| {
            let mut initial = item.clip.style().clone();
            reset(item.clip, &mut initial);
            commands_for_reset(item.clip, parameters, &initial)
        });
        pack_commands(parts.collect())
    }

    /// Вид клипа на курсоре.
    pub(crate) fn style_of(&self, clip: &Clip) -> ClipStyle {
        self.look(clip)
    }

    fn look(&self, clip: &Clip) -> ClipStyle {
        clip.evaluated_style_at(self.playhead())
    }

    /// Одна скорость на весь клип; точки, если были, уходят.
    pub(crate) fn set_speed(&self, speed: Speed) -> Option<EditorCommand> {
        self.change_speed(|_| speed.into())
    }

    /// Клип в целом идёт со скоростью `multiplier`. Кривая при этом остаётся собой: быстрее
    /// или медленнее становятся все её участки сразу.
    pub(crate) fn set_overall_speed(&self, multiplier: f32) -> Option<EditorCommand> {
        self.change_speed(|clip| match clip.speed().constant() {
            Some(current) => Speed::from_multiplier(multiplier).unwrap_or(current).into(),
            // Рука вернулась к прежнему числу: возвращается и прежняя кривая.
            None if shown_multiplier(clip) == multiplier => clip.speed().clone(),
            None => {
                let times = f64::from(multiplier) / clip.average_speed();
                clip.speed().accelerated(times)
            }
        })
    }

    /// Готовая кривая на каждом клипе; главное в ней приходится на плейхед.
    pub(crate) fn apply_speed_preset(&self, preset: SpeedPreset) -> Option<EditorCommand> {
        let playhead = self.playhead();
        self.change_speed(|clip| {
            let material = clip.source_range();
            let focus = if clip.timeline().contains(playhead) {
                let passed = clip.source_time_at(playhead).ticks() - material.start().ticks();
                let share = passed as f64 / material.duration().ticks().max(1) as f64;
                Focus::At(match clip.motion() {
                    ClipMotion::Reverse => 1.0 - share,
                    ClipMotion::Forward | ClipMotion::Hold => share,
                })
            } else {
                Focus::Middle
            };
            preset.curve(material, clip.motion(), focus)
        })
    }

    /// Чья скорость задаёт ход клипа `clip`. Звук, который идёт со своей картинкой, берёт её
    /// кривую, даже если обрезан иначе: посчитанная от его собственных краёв увела бы слова
    /// от губ.
    fn leader_of<'clip>(&self, document: &'clip Project, clip: &'clip Clip) -> &'clip Clip {
        let picture = self
            .links
            .keeps_partners()
            .then(|| document.picture_of(clip));
        let selected = |picture: &&Clip| self.items.iter().any(|item| item.id == picture.id());
        picture.flatten().filter(selected).unwrap_or(clip)
    }

    /// Команда описывает всё выделение, даже если часть клипов уже такая: при протяжке она
    /// применяется к документу на начало жеста, где скорости ещё прежние.
    ///
    /// `change` получает клип, который задаёт ход, таким, каким он был до протяжки.
    fn change_speed(&self, change: impl Fn(&Clip) -> SpeedCurve) -> Option<EditorCommand> {
        // Время в стоп-кадре стоит: скорости у него нет.
        let moving = self
            .items
            .iter()
            .filter(|item| item.clip.motion() != ClipMotion::Hold);
        let wanted: Vec<_> = moving
            .map(|item| {
                let before = self.before_drag.clip(item.id).unwrap_or(item.clip);
                (item, change(self.leader_of(self.before_drag, before)))
            })
            .collect();
        if wanted
            .iter()
            .all(|(item, speed)| item.clip.speed() == speed)
        {
            return None;
        }
        let paces = wanted.into_iter().map(|(item, speed)| ClipPace {
            clip: item.id,
            speed,
        });
        Some(EditorCommand::SetClipSpeeds {
            paces: paces.collect(),
            gap: self.gap,
            links: self.links,
        })
    }

    /// Меняет, как показывать и озвучивать необычную скорость.
    pub(crate) fn change_speed_rendering(
        &self,
        change: impl Fn(&mut SpeedRendering),
    ) -> Option<EditorCommand> {
        let parts = self.items.iter().filter_map(|item| {
            let mut rendering = item.clip.speed_rendering();
            change(&mut rendering);
            (rendering != item.clip.speed_rendering()).then_some(
                EditorCommand::SetClipSpeedRendering {
                    clip: item.id,
                    rendering,
                },
            )
        });
        pack_commands(parts.collect())
    }
}

/// Проверить, что предикат верен для каждого элемента непустого selection.
fn all_items(items: &[SelectionItem<'_>], predicate: impl Fn(&Clip) -> bool) -> bool {
    !items.is_empty() && items.iter().all(|item| predicate(item.clip))
}

/// Видеопоток — визуальный объект; отдельного ImageKind в модели пока нет.
fn is_video(clip: &Clip) -> bool {
    clip.has_material()
        && clip.simulation().is_none()
        && !clip.is_matter()
        && clip.stream() == MediaKind::Video
}

/// Аудиопоток не получает видеосекции.
fn is_audio(clip: &Clip) -> bool {
    clip.has_material() && clip.stream() == MediaKind::Audio
}

/// Текст проекта не ссылается на медиафайл.
fn is_text(clip: &Clip) -> bool {
    matches!(clip.content(), ClipContent::Text { .. })
}

/// Визуальные свойства применимы к видеоматериалу, тексту и фигурам.
fn is_visual(clip: &Clip) -> bool {
    let is_drawn = clip.shape().is_some() || clip.simulation().is_some() || clip.is_matter();
    is_video(clip) || is_text(clip) || is_drawn || clip.is_group()
}

/// Свести набор по равенству, не подменяя mixed первым значением.
pub(super) fn common_value<T: Clone + PartialEq>(
    mut values: impl Iterator<Item = T>,
) -> PropertyValue<T> {
    let Some(first) = values.next() else {
        return PropertyValue::Mixed;
    };
    if values.all(|value| value == first) {
        PropertyValue::Single(first)
    } else {
        PropertyValue::Mixed
    }
}

/// Скорость клипа в целом с точностью поля инспектора.
fn shown_multiplier(clip: &Clip) -> f32 {
    (clip.average_speed() * 1000.0).round() as f32 / 1000.0
}

/// Вернуть одну команду для одного клипа или атомарную группу для нескольких.
/// `None` — у клипа уже так.
pub(super) fn steadiness_command(
    clip: &Clip,
    steadiness: Option<Steadiness>,
) -> Option<EditorCommand> {
    (steadiness != clip.steadiness().copied()).then(|| EditorCommand::SetClipSteadiness {
        clip: clip.id(),
        steadiness,
    })
}

pub(super) fn pack_commands(mut parts: Vec<EditorCommand>) -> Option<EditorCommand> {
    match parts.len() {
        0 => None,
        1 => parts.pop(),
        _ => Some(EditorCommand::Group(parts)),
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::EditorCommand;
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::state::UiState;
    use crate::test_support::DirectEdits;

    use super::*;

    #[test]
    fn audio_selection_exposes_only_audio_and_speed_capabilities() {
        let project = Fixture::load(FixtureId::MixedMedia).into_project();
        let audio = project.tracks()[3].clips()[0].id();
        let mut state = UiState::default();
        state.select_clip(audio);

        let nothing = Knowledge::default();
        let view = InspectorSelection::from_project(
            KnownProject::new(&project, &nothing),
            state.selection(),
            Time::ZERO,
        );

        assert_eq!(
            view.capabilities(),
            SelectionCapabilities {
                audio: true,
                ..SelectionCapabilities::default()
            }
        );
    }

    #[test]
    fn mixed_property_is_not_replaced_by_the_primary_clip_value() {
        let mut project = Fixture::load(FixtureId::ClipsWithGaps).into_project();
        let first = project.tracks()[1].clips()[0].id();
        let second = project.tracks()[1].clips()[1].id();
        let mut second_style = project.clip(second).unwrap().style().clone();
        second_style.opacity = 50.0;
        project
            .set_clip_style(second, second_style, &Knowledge::default())
            .expect("fixture video track is editable");
        let mut state = UiState::default();
        state.set_selection(&[first, second], false);

        let nothing = Knowledge::default();
        let view = InspectorSelection::from_project(
            KnownProject::new(&project, &nothing),
            state.selection(),
            Time::ZERO,
        );

        assert!(view.style_value(|style| style.opacity).is_mixed());
        assert_eq!(view.len(), 2);
    }

    #[test]
    fn multiple_style_edit_is_a_single_atomic_group() {
        let project = Fixture::load(FixtureId::ClipsWithGaps).into_project();
        let first = project.tracks()[1].clips()[0].id();
        let second = project.tracks()[1].clips()[1].id();
        let mut state = UiState::default();
        state.set_selection(&[first, second], false);
        let nothing = Knowledge::default();
        let view = InspectorSelection::from_project(
            KnownProject::new(&project, &nothing),
            state.selection(),
            Time::ZERO,
        );

        let command = view
            .change_style(|style| style.opacity = 50.0)
            .expect("different opacity produces a command");

        assert!(matches!(command, EditorCommand::Group(parts) if parts.len() == 2));
    }
}
