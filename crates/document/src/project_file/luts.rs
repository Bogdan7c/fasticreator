//! Таблицы цвета в файле проекта. Таблица записана один раз, сколько бы клипов её ни
//! использовали; эффекты ссылаются на неё по отпечатку.
use super::schema::{LutFile, LutStageFile};
use super::{
    error::LoadError,
    knobs::{KnobValuesFile, knob_values_of},
};
use crate::model::creative::{EffectInstance, EffectKind};
use crate::model::lut::LutSettings;
use crate::model::project::Project;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use color::{Domain, Lut, LutInput, Profile, RawStage, Stage};
use std::{collections::BTreeMap, sync::Arc};

/// Прочитанные таблицы по их именам в файле.
pub(super) type LutShelf = BTreeMap<String, Arc<Lut>>;

/// Вход таблицы, которому картинка нужна такой, как на экране.
const SCREEN_INPUT: &str = "screen";

/// Имя таблицы в файле проекта.
pub(super) fn lut_id(lut: &Lut) -> String {
    format!("{:016x}", lut.print())
}

/// Все таблицы проекта, включая составные клипы.
pub(super) fn lut_files(project: &Project) -> Vec<LutFile> {
    let clips = project.clips_everywhere();
    let effects = clips.flat_map(|clip| clip.effects().instances());
    lut_files_of(effects.map(EffectInstance::kind))
}

pub(super) fn lut_files_of<'a>(kinds: impl Iterator<Item = &'a EffectKind>) -> Vec<LutFile> {
    let used: LutShelf = kinds
        .filter_map(|kind| match kind {
            EffectKind::Lut(settings) => Some((lut_id(settings.table()), settings.table().clone())),
            EffectKind::Catalog(_) | EffectKind::Unknown(_) => None,
        })
        .collect();
    let file = |(id, lut): (String, Arc<Lut>)| LutFile {
        id,
        name: lut.name().to_owned(),
        curve: lut.curve().map(stage_file),
        cube: lut.cube().map(stage_file),
    };
    used.into_iter().map(file).collect()
}

pub(super) fn luts_of(files: Vec<LutFile>) -> Result<LutShelf, LoadError> {
    let read = |file: LutFile| {
        let broken = || LoadError::BrokenLut {
            name: file.name.clone(),
        };
        let stage = |stage: Option<LutStageFile>| {
            stage
                .map(|stage| stage_of(&stage).ok_or_else(broken))
                .transpose()
        };
        let (curve, cube) = (stage(file.curve)?, stage(file.cube)?);
        let lut = Lut::new(file.name.clone(), curve, cube).map_err(|_| broken())?;
        Ok((file.id, Arc::new(lut)))
    };
    files.into_iter().map(read).collect()
}

pub(super) fn input_file(input: LutInput) -> String {
    match input {
        LutInput::Screen => SCREEN_INPUT,
        LutInput::Log(profile) => profile.key(),
    }
    .to_owned()
}

/// Эффект с таблицей из [`LutShelf`].
pub(super) fn lut_of(
    shelf: &LutShelf,
    table: &str,
    input: &str,
    values: &KnobValuesFile,
) -> Result<LutSettings, LoadError> {
    let lut = shelf.get(table).ok_or_else(|| LoadError::BrokenLut {
        name: table.to_owned(),
    })?;
    let input = if input == SCREEN_INPUT {
        LutInput::Screen
    } else {
        let profile = Profile::from_key(input);
        LutInput::Log(profile.ok_or_else(|| LoadError::UnknownColorProfile {
            key: input.to_owned(),
        })?)
    };
    Ok(LutSettings::restored(
        lut.clone(),
        input,
        knob_values_of(values)?,
    ))
}

fn stage_file(stage: &Stage) -> LutStageFile {
    let numbers = stage.colors().iter().flatten();
    let bytes: Vec<u8> = numbers.flat_map(|number| number.to_le_bytes()).collect();
    LutStageFile {
        side: stage.side(),
        low: stage.domain().low,
        high: stage.domain().high,
        colors: STANDARD.encode(bytes),
    }
}

/// `None`: запись испорчена. Остальное проверит сама таблица.
fn stage_of(file: &LutStageFile) -> Option<RawStage> {
    const NUMBER: usize = size_of::<f32>();
    let bytes = STANDARD.decode(&file.colors).ok()?;
    let (colors, rest) = bytes.as_chunks::<{ 3 * NUMBER }>();
    if !rest.is_empty() {
        return None;
    }
    let color = |bytes: &[u8; 3 * NUMBER]| {
        std::array::from_fn(|channel| {
            let number = std::array::from_fn(|byte| bytes[channel * NUMBER + byte]);
            f32::from_le_bytes(number)
        })
    };
    Some(RawStage {
        side: file.side,
        domain: Domain {
            low: file.low,
            high: file.high,
        },
        colors: colors.iter().map(color).collect(),
    })
}
