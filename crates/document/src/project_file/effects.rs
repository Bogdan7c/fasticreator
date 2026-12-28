//! Эффекты в файле проекта и их копии.
//!
//! Проект носит копию каждого своего эффекта картинки: правка в папке, новая версия программы
//! или пропажа эффекта не меняют готовый монтаж. Копия записана один раз, сколько бы клипов её
//! ни использовали; эффекты ссылаются на неё по отпечатку.
use super::{
    error::LoadError,
    keyframes::{knob_animation_file, knob_animation_of},
    knobs::{knob_id_of, knob_values_file, knob_values_of},
    luts::{LutShelf, input_file, lut_id, lut_of},
    masks::{masks_file, masks_of},
    schema::{
        EffectCopyFile, EffectFile, EffectFolderFile, EffectKindFile, FolderOrderFile,
        ShareScopeFile, SharedEffectFile,
    },
};
use crate::model::effect_name::EffectName;
use crate::model::{
    creative::{
        EffectFolder, EffectInstance, EffectKind, EffectStack, FolderOrder, ShareScope,
        SharedEffect, UnknownEffect,
    },
    effects::BuiltInEffect,
    ids::{EffectId, FolderId, ShareId},
    mask::MaskOwner,
    project::Project,
    sound_nodes::known_effect,
    time::Time,
};
use effect_catalog::{Effect, EffectFiles, KnobValues, Role, Settings};
use property::Id;
use std::{collections::BTreeMap, sync::Arc};

/// Под этим именем хранится то наше, что здесь не прочиталось. Осталось от прежнего имени программы:
/// это слово формата, человек его не видит, а записанные файлы его уже носят.
pub(super) const CATALOG_PROVIDER: &str = "fasticut";

/// Копия эффекта из проекта.
enum Copy {
    Ready(Arc<Effect>),
    /// Описание не разобралось: например, его написали для более новой программы.
    Unreadable(Arc<EffectFiles>),
}

/// Прочитанные копии по их именам в файле.
pub(super) type CopyShelf = BTreeMap<String, Copied>;

/// Копия на полке. Как она прочиталась, знает только этот модуль.
pub(super) struct Copied(Copy);

/// Всё, на что эффекты проекта ссылаются по отпечатку.
pub(super) struct Shelf {
    pub(super) luts: LutShelf,
    pub(super) copies: CopyShelf,
}

/// Файлы, которые этот эффект просит хранить в проекте.
fn files_of(kind: &EffectKind) -> Option<EffectFiles> {
    match kind {
        // Звуковой эффект считает сама программа, рисовать по его описанию нечего.
        EffectKind::Catalog(settings) if settings.effect().passes().is_empty() => None,
        EffectKind::Catalog(settings) => Some(settings.effect().files().clone()),
        EffectKind::Lut(_) => None,
        EffectKind::Unknown(effect) => effect.copy.as_deref().cloned(),
    }
}

fn copy_id(kind: &EffectKind) -> Option<String> {
    files_of(kind).map(|files| files.fingerprint().to_string())
}

/// Копии всех эффектов и переходов проекта, включая составные клипы.
pub(super) fn copy_files(project: &Project) -> Vec<EffectCopyFile> {
    copy_files_of(project.effect_kinds_everywhere())
}

pub(super) fn copy_files_of<'a>(
    kinds: impl Iterator<Item = &'a EffectKind>,
) -> Vec<EffectCopyFile> {
    let used: BTreeMap<String, EffectFiles> = kinds
        .filter_map(files_of)
        .map(|files| (files.fingerprint().to_string(), files))
        .collect();
    let file = |(id, files): (String, EffectFiles)| EffectCopyFile {
        id,
        description: files.description,
        shaders: files
            .shaders
            .into_iter()
            .map(|(name, text)| (name, text.as_ref().to_owned()))
            .collect(),
    };
    used.into_iter().map(file).collect()
}

/// Негодная копия не мешает открыть проект: выпадет только её эффект.
pub(super) fn copies_of(files: Vec<EffectCopyFile>) -> CopyShelf {
    let read = |file: EffectCopyFile| {
        let shaders = file.shaders.iter();
        let shaders = shaders.map(|(name, text)| (name.as_str(), text.as_str()));
        let files = EffectFiles::new(&file.description, shaders);
        let copy = match Effect::from_files(files.clone()) {
            Ok(effect) => Copy::Ready(same_built_in(&effect).unwrap_or_else(|| Arc::new(effect))),
            Err(_) => Copy::Unreadable(Arc::new(files)),
        };
        (file.id, Copied(copy))
    };
    files.into_iter().map(read).collect()
}

/// Эффект программы, если копия ничем от него не отличается: второй в памяти не нужен.
fn same_built_in(copy: &Effect) -> Option<Arc<Effect>> {
    known_effect(copy.id())
        .filter(|effect| effect.fingerprint() == copy.fingerprint())
        .cloned()
}

/// Копия из проекта, а если проект её не хранит — эффект программы с тем же именем. Эффект не
/// для этого места (`role`) остаётся неизвестным: переход на клип не положить.
fn catalog_effect(
    key: &str,
    values: KnobValues,
    role: Role,
    copy: Option<&String>,
    copies: &CopyShelf,
) -> EffectKind {
    let unknown = |copy| {
        EffectKind::Unknown(UnknownEffect {
            provider_id: CATALOG_PROVIDER.to_owned(),
            kind_id: key.to_owned(),
            values: values.clone(),
            copy,
        })
    };
    let ready = |effect: &Arc<Effect>| {
        EffectKind::Catalog(Settings::restored(Arc::clone(effect), values.clone()))
    };
    match copy.and_then(|id| copies.get(id)) {
        Some(Copied(Copy::Ready(effect))) if effect.role() == role => ready(effect),
        Some(Copied(Copy::Ready(effect))) => unknown(Some(Arc::new(effect.files().clone()))),
        Some(Copied(Copy::Unreadable(files))) => unknown(Some(Arc::clone(files))),
        None => match Id::new(key).and_then(known_effect) {
            Some(effect) if effect.role() == role => ready(effect),
            Some(_) | None => unknown(None),
        },
    }
}

/// Каким неизвестный эффект откроется из файла. Наш, который эта программа уже знает, станет обычным, а код чужого
/// файл не хранит.
pub fn as_opened(effect: UnknownEffect) -> EffectKind {
    if effect.provider_id != CATALOG_PROVIDER {
        return EffectKind::Unknown(UnknownEffect {
            copy: None,
            ..effect
        });
    }
    let known = match &effect.copy {
        Some(files) => Effect::from_files(files.as_ref().clone())
            .ok()
            .map(Arc::new),
        None => Id::new(&effect.kind_id).and_then(known_effect).cloned(),
    };
    match known {
        Some(known) => EffectKind::Catalog(Settings::restored(known, effect.values)),
        None => EffectKind::Unknown(effect),
    }
}

/// Эффект старого файла, у которого хранилась только сила.
fn with_strength(effect: BuiltInEffect, percent: u8) -> Result<EffectKind, LoadError> {
    let kind = EffectKind::from(effect);
    let strength = kind.with_value(knob_id_of("strength")?, &f32::from(percent).into());
    Ok(strength.unwrap_or(kind))
}

pub(super) fn effects_of(
    files: &[EffectFile],
    folders: &[EffectFolderFile],
    shelf: &Shelf,
) -> Result<EffectStack, LoadError> {
    let instances = files
        .iter()
        .map(|file| effect_of(file, shelf))
        .collect::<Result<_, _>>()?;
    let folders = folders.iter().map(folder_of);
    let folders = folders.collect::<Option<Vec<_>>>();
    folders
        .and_then(|folders| EffectStack::restored(instances, folders))
        .ok_or(LoadError::BrokenEffectFolder)
}

fn shared_of(file: SharedEffectFile) -> SharedEffect {
    SharedEffect {
        id: ShareId::from(file.id),
        scope: match file.scope {
            ShareScopeFile::Clips => ShareScope::Clips,
            ShareScopeFile::Source => ShareScope::Source,
        },
    }
}

fn shared_file(shared: SharedEffect) -> SharedEffectFile {
    SharedEffectFile {
        id: shared.id.into(),
        scope: match shared.scope {
            ShareScope::Clips => ShareScopeFile::Clips,
            ShareScope::Source => ShareScopeFile::Source,
        },
    }
}

fn folder_of(file: &EffectFolderFile) -> Option<EffectFolder> {
    Some(EffectFolder {
        id: FolderId::from(file.id),
        name: EffectName::new(&file.name)?,
        enabled: file.enabled,
        order: match file.order {
            FolderOrderFile::InOrder => FolderOrder::InOrder,
            FolderOrderFile::SideBySide => FolderOrder::SideBySide,
        },
    })
}

pub(super) fn folder_file(folder: &EffectFolder) -> EffectFolderFile {
    EffectFolderFile {
        id: folder.id.into(),
        name: folder.name.as_str().to_owned(),
        enabled: folder.enabled,
        order: match folder.order {
            FolderOrder::InOrder => FolderOrderFile::InOrder,
            FolderOrder::SideBySide => FolderOrderFile::SideBySide,
        },
    }
}

/// Эффект для места `role`: для клипа или для склейки.
pub(super) fn effect_kind_of(
    file: &EffectKindFile,
    role: Role,
    shelf: &Shelf,
) -> Result<EffectKind, LoadError> {
    Ok(match file {
        EffectKindFile::BuiltIn {
            effect,
            values,
            copy,
        } => catalog_effect(
            effect,
            knob_values_of(values)?,
            role,
            copy.as_ref(),
            &shelf.copies,
        ),
        EffectKindFile::Lut {
            table,
            input,
            values,
        } => EffectKind::Lut(lut_of(&shelf.luts, table, input, values)?),
        EffectKindFile::TestTint { strength_percent } => {
            with_strength(BuiltInEffect::Tint, *strength_percent)?
        }
        EffectKindFile::TestMonochrome => EffectKind::from(BuiltInEffect::Monochrome),
        EffectKindFile::TestVignette { strength_percent } => {
            with_strength(BuiltInEffect::Vignette, *strength_percent)?
        }
        // Программа могла научиться читать то, чего не понимала раньше.
        EffectKindFile::Unknown {
            provider_id,
            kind_id,
            values,
            copy,
        } if provider_id == CATALOG_PROVIDER => catalog_effect(
            kind_id,
            knob_values_of(values)?,
            role,
            copy.as_ref(),
            &shelf.copies,
        ),
        EffectKindFile::Unknown {
            provider_id,
            kind_id,
            values,
            copy: _,
        } => EffectKind::Unknown(UnknownEffect {
            provider_id: provider_id.clone(),
            kind_id: kind_id.clone(),
            values: knob_values_of(values)?,
            copy: None,
        }),
    })
}

fn effect_of(file: &EffectFile, shelf: &Shelf) -> Result<EffectInstance, LoadError> {
    let id = EffectId::from(file.id);
    Ok(EffectInstance::restored(
        id,
        effect_kind_of(&file.kind, Role::Clip, shelf)?,
        file.enabled,
        knob_animation_of(&file.animation)?,
        masks_of(&file.masks, MaskOwner::Effect(id))?,
    )
    .started_before(Time::from_ticks(file.head_start_ticks))
    // Пустое имя из правленого руками файла значит то же, что и никакое.
    .inside(file.folder.map(FolderId::from))
    .sharing(file.shared.map(shared_of))
    .named(file.name.as_deref().and_then(EffectName::new)))
}

pub(super) fn effect_kind_file(kind: &EffectKind) -> EffectKindFile {
    let copy = copy_id(kind);
    match kind {
        EffectKind::Catalog(settings) => EffectKindFile::BuiltIn {
            effect: settings.effect().id().as_str().to_owned(),
            values: knob_values_file(settings.values()),
            copy,
        },
        EffectKind::Lut(settings) => EffectKindFile::Lut {
            table: lut_id(settings.table()),
            input: input_file(settings.input()),
            values: knob_values_file(settings.settings().values()),
        },
        EffectKind::Unknown(effect) => EffectKindFile::Unknown {
            provider_id: effect.provider_id.clone(),
            kind_id: effect.kind_id.clone(),
            values: knob_values_file(&effect.values),
            copy,
        },
    }
}

pub(super) fn effect_file(instance: &EffectInstance) -> EffectFile {
    EffectFile {
        id: instance.id().into(),
        kind: effect_kind_file(instance.kind()),
        enabled: instance.enabled(),
        name: instance.name().map(|name| name.as_str().to_owned()),
        folder: instance.folder().map(|folder| folder.into()),
        shared: instance.shared().map(shared_file),
        animation: knob_animation_file(instance.keyframes()),
        masks: masks_file(instance.masks()),
        head_start_ticks: instance.head_start().ticks(),
    }
}
