//! Коррекция, открытая в панели, глазами просмотра: рука на кадре двигает её же ручки.
use super::{
    applies_to::EditedClips,
    creative::chosen_of,
    knob_owner::KnobOwner,
    selection_view::InspectorSelection,
    tabs::{self, InspectorTab},
    tool_pages,
    wheels::scope_kind,
};
use crate::{
    editor::{
        EditorCommand,
        color_grip::{ColorGrip, ColorTool, NoGrip},
    },
    engine::ToolInput,
    model::{
        creative::EffectKind,
        effects::{BuiltInEffect, EffectTarget},
        ids::ClipId,
        project::{ClipContent, Project},
    },
    state::{UiState, effect_choice::ChosenEffect},
    workspace::scopes::ScopeKind,
};
use effect_catalog::{KnobKind, KnobValues};
use egui::Context;

/// Правка, вкладка и клипы, с которыми сейчас работает панель.
pub(in crate::ui) struct OpenCorrection<'a> {
    context: &'a Context,
    document: &'a Project,
    clip: ClipId,
    owner: KnobOwner<'a>,
    tool: ColorTool,
}

/// Отдаёт `act` открытую коррекцию. `None` — открыто что-то другое или на вкладке нечего вести
/// по цвету.
pub(in crate::ui) fn with_open_correction<R>(
    context: &Context,
    state: &UiState,
    document: &Project,
    act: impl FnOnce(&OpenCorrection<'_>) -> R,
) -> Option<R> {
    let at = document.shown_time(state.player.playhead());
    let whole = InspectorSelection::from_project(document, state.selection(), at);
    if tabs::shown(context, &whole) != InspectorTab::Color {
        return None;
    }
    let selection = whole.part(EffectTarget::Picture);
    let clips = EditedClips::of(&selection)?;
    let offered = EffectKind::from(BuiltInEffect::Correction);
    let owner = match chosen_of(&state.effect_choice, &clips)? {
        ChosenEffect::Offered => KnobOwner::Offered {
            clips: &clips,
            kind: &offered,
        },
        ChosenEffect::Placed(effect) => KnobOwner::Clip {
            selection: &selection,
            clip: clips.clip,
            instance: clips.clip.effects().instance(effect)?,
        },
    };
    if !owner.kind().is(BuiltInEffect::Correction) {
        return None;
    }
    let shown = tool_pages::shown_page(context, owner);
    let open_curve = |curves: &[&_]| tool_pages::chosen(context, curves).map(|knob| knob.id());
    let tool = ColorTool::among(&shown, open_curve)?;
    Some(act(&OpenCorrection {
        context,
        document,
        clip: clips.clip.id(),
        owner,
        tool,
    }))
}

impl OpenCorrection<'_> {
    pub(in crate::ui) const fn clip(&self) -> ClipId {
        self.clip
    }

    /// Берётся за цвет, каким его видит открытый инструмент.
    pub(in crate::ui) fn take(&self, signal: [f32; 3]) -> Result<ColorGrip, NoGrip> {
        let settings = self.owner.kind().settings().ok_or(NoGrip::MissingKnobs)?;
        let value_of = |id| self.owner.value(id);
        ColorGrip::take(self.tool, signal, settings.effect(), &value_of)
    }

    /// Правка, после которой ручки стоят как в `values`. `None` — они уже так стоят.
    pub(in crate::ui) fn wear(&self, values: &KnobValues) -> Option<EditorCommand> {
        self.owner.wear(values)
    }

    /// Открывает в панели диапазон, за который взялась рука.
    pub(in crate::ui) fn show(&self, grip: &ColorGrip) {
        let knobs = self.owner.kind().knobs().iter();
        let ranges: Vec<_> = knobs
            .filter(|knob| matches!(knob.kind(), KnobKind::Range(_)))
            .collect();
        if ranges.iter().any(|knob| knob.id() == grip.main_knob()) {
            tool_pages::choose(self.context, &ranges, grip.main_knob());
        }
    }

    /// Прибор, на котором видно работу руки.
    pub(in crate::ui) fn scope(&self, grip: &ColorGrip) -> Option<ScopeKind> {
        let mut knobs = self.owner.kind().knobs().iter();
        let knob = knobs.find(|knob| knob.id() == grip.main_knob())?;
        // Вверх рука ведёт яркость зоны, а она видна на волне.
        let is_wheel = matches!(knob.kind(), KnobKind::Wheel(_));
        let own = knob.scope().map(scope_kind);
        own.or(is_wheel.then_some(ScopeKind::Waveform))
    }

    /// Каким показать кадр, чтобы увидеть его глазами инструмента.
    pub(in crate::ui) fn input(&self) -> Option<ToolInput> {
        let effect = self.owner.kind().settings()?.effect();
        let instance = match self.owner {
            KnobOwner::Clip { instance, .. } => Some(instance.id()),
            KnobOwner::Cut(_) | KnobOwner::Offered { .. } => None,
        };
        // Верхняя дорожка в списке первая.
        let tracks = self.document.tracks().iter();
        let above = tracks.take_while(|track| track.clip(self.clip).is_none());
        let layers_above = above
            .flat_map(|track| track.clips())
            .filter(|clip| matches!(clip.content(), ClipContent::Adjustment))
            .map(|clip| clip.id())
            .collect();
        Some(ToolInput {
            clip: self.clip,
            effect: instance,
            not_yet_applied: self.tool.not_yet_applied(effect),
            layers_above,
        })
    }
}
