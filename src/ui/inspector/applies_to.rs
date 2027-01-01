//! К чему относится правка: к этому клипу, к выделенным или ко всем клипам файла.
use super::{
    rows::{Edits, combo_row},
    selection_view::{InspectorSelection, pack_commands},
};
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::EditorCommand,
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement, ShareScope},
        effects::BuiltInEffect,
        ids::{ClipId, EffectId},
        project::{Clip, Project, ShareTarget},
    },
    state::effect_choice::is_correction,
    widgets::{control::Availability, menu::menu_marked_row},
};
use egui::Ui;

const TITLE: &str = "Applies to";
const ALONE: &str = "This clip";

/// С кем клип делит правку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sharing {
    Clips(usize),
    File,
}

impl Sharing {
    /// Подпись в строке списка.
    pub(super) fn label(self) -> String {
        match self {
            Self::Clips(count) => format!("{count} clips"),
            Self::File => "File".to_owned(),
        }
    }
}

/// Клипы, правки которых сейчас на экране. Список показан у первого выделенного.
#[derive(Clone)]
pub(super) struct EditedClips<'a> {
    document: &'a Project,
    pub(super) clip: &'a Clip,
    /// Остальные выделенные. Пусто — правят один клип.
    others: Vec<&'a Clip>,
}

/// Убирает правку `effect` клипа `clip` и её же с остальных выделенных. `None` — такой правки на клипе нет.
pub(crate) fn effect_removal(
    document: &Project,
    clip: ClipId,
    effect: EffectId,
    selected: &[ClipId],
) -> Option<EditorCommand> {
    let shared = document.clip(clip)?.effects().instance(effect)?.shared();
    let others = selected.iter().filter(|other| **other != clip);
    let copies = others.filter_map(|other| {
        let copy = document.clip(*other)?.effects().sharing(shared?.id)?;
        Some((*other, copy.id()))
    });
    let removals = std::iter::once((clip, effect))
        .chain(copies)
        .map(|(clip, effect)| EditorCommand::RemoveClipEffect { clip, effect });
    pack_commands(removals.collect())
}

impl<'a> EditedClips<'a> {
    /// `None` — ничего не выделено.
    pub(super) fn of(selection: &'a InspectorSelection<'_>) -> Option<Self> {
        let mut clips = selection.clips();
        Some(Self {
            document: selection.document(),
            clip: clips.next()?,
            others: clips.collect(),
        })
    }

    pub(super) fn is_single(&self) -> bool {
        self.others.is_empty()
    }

    pub(super) fn count(&self) -> usize {
        self.others.len() + 1
    }

    fn ids(&self) -> Vec<ClipId> {
        let clips = std::iter::once(&self.clip).chain(&self.others);
        clips.map(|clip| clip.id()).collect()
    }

    /// Лежит ли эта правка первого клипа на всех выделенных.
    pub(super) fn all_have(&self, instance: &EffectInstance) -> bool {
        self.others.iter().all(|other| {
            let shared = instance.shared();
            shared.is_some_and(|shared| other.effects().sharing(shared.id).is_some())
        })
    }

    /// Предлагать ли коррекцию: ни одной общей на всех ещё нет.
    pub(super) fn lack_correction(&self) -> bool {
        let mut effects = self.clip.effects().instances().iter();
        !effects.any(|it| is_correction(it) && self.all_have(it))
    }

    /// Новая правка: на одном клипе — на своё место, на нескольких — общая.
    pub(super) fn add(&self, kind: EffectKind, placement: EffectPlacement) -> EditorCommand {
        if self.is_single() {
            let clip = self.clip.id();
            return EditorCommand::AddClipEffect {
                clip,
                kind,
                placement,
            };
        }
        let clips = self.ids();
        EditorCommand::AddSharedEffect { clips, kind }
    }

    pub(super) fn add_correction(&self, placement: EffectPlacement) -> EditorCommand {
        self.add(EffectKind::from(BuiltInEffect::Correction), placement)
    }

    /// Кладёт правку первого клипа на остальные выделенные.
    pub(super) fn share_with_all(&self, instance: &EffectInstance) -> EditorCommand {
        EditorCommand::ShareClipEffect {
            clip: self.clip.id(),
            effect: instance.id(),
            target: ShareTarget::Clips(self.ids()),
        }
    }

    /// Убирает правку со всех выделенных клипов. У остальных клипов группы она остаётся.
    pub(super) fn remove(&self, instance: &EffectInstance) -> Option<EditorCommand> {
        effect_removal(self.document, self.clip.id(), instance.id(), &self.ids())
    }

    /// С кем клип делит правку. `None` — она у него своя.
    pub(super) fn sharing(&self, instance: &EffectInstance) -> Option<Sharing> {
        let shared = instance.shared()?;
        match shared.scope {
            // Правка файла ждёт и будущие клипы, поэтому сколько их сейчас, не важно.
            ShareScope::Source => Some(Sharing::File),
            // Группа из одного клипа — уже не группа.
            ShareScope::Clips => {
                let count = self.document.clips_sharing(shared.id);
                (count > 1).then_some(Sharing::Clips(count))
            }
        }
    }

    /// Правка всего файла возможна, когда выделены клипы одного файла.
    fn have_one_source(&self) -> bool {
        let source = self.clip.media_source();
        source.is_some() && self.others.iter().all(|it| it.media_source() == source)
    }
}

/// То же для ещё не положенной коррекции. Выбирать нечего, но строка стоит: иначе ручки прыгнули бы
/// под мышью, когда коррекция ляжет на клип.
pub(super) fn show_offered(ui: &mut Ui, config: &AppConfig, clips: &EditedClips<'_>) {
    let shown = if clips.is_single() {
        ALONE.to_owned()
    } else {
        Sharing::Clips(clips.count()).label()
    };
    deed::leading(ui, &["effect.add", "effect.add_shared"], |ui| {
        combo_row(
            ui,
            config,
            TITLE,
            &shown,
            Availability::disabled("Adjust the color first"),
            |_| {},
        )
    });
}

/// Строка «Applies to» под именем открытой правки.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    clips: &EditedClips<'_>,
    instance: &EffectInstance,
    availability: Availability,
    edits: &mut Edits,
) {
    let (clip, effect) = (clips.clip.id(), instance.id());
    let sharing = clips.sharing(instance);
    // Из правки файла можно снова сделать правку одних выделенных клипов.
    let group = match sharing {
        Some(Sharing::Clips(_)) => sharing.map(Sharing::label),
        _ => (!clips.is_single()).then(|| format!("{} selected clips", clips.count())),
    };
    let everywhere = "All clips of this file";
    let shown = match sharing {
        Some(Sharing::File) => everywhere,
        Some(Sharing::Clips(_)) => group.as_deref().unwrap_or(ALONE),
        None => ALONE,
    };
    let choices = [
        (clips.is_single().then_some(ALONE), Choice::Alone),
        (group.as_deref(), Choice::Group),
        (clips.have_one_source().then_some(everywhere), Choice::File),
    ];
    deed::leading(ui, &["effect.share", "effect.detach"], |ui| {
        combo_row(ui, config, TITLE, shown, availability, |menu| {
            for (label, choice) in choices {
                let Some(label) = label else { continue };
                let is_current = label == shown;
                if !menu_marked_row(menu, label, is_current, config).clicked() || is_current {
                    continue;
                }
                edits.commands.push(match choice {
                    Choice::Alone => EditorCommand::DetachClipEffect { clip, effect },
                    Choice::Group => clips.share_with_all(instance),
                    Choice::File => EditorCommand::ShareClipEffect {
                        clip,
                        effect,
                        target: ShareTarget::Source,
                    },
                });
            }
        })
    });
}

#[derive(Clone, Copy)]
enum Choice {
    Alone,
    Group,
    File,
}
