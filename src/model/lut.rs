//! Таблица цвета в проекте. Документ хранит саму таблицу, а не путь к файлу: проект переживает
//! и удаление файла, и переезд на другой компьютер.
use super::effects::{EffectParameter, EffectUnit};
use super::source_color::SourceColor;
use color::{LogInName, Lut, LutInput, Profile};
use std::sync::Arc;

/// Ключ ручки силы в проекте и в анимации.
pub const LUT_STRENGTH: &str = "strength";

/// Ручки таблицы: устроены так же, как у эффектов каталога, поэтому и анимируются так же.
static PARAMETERS: [EffectParameter; 1] = [EffectParameter {
    key: LUT_STRENGTH,
    label: "Strength",
    min: 0,
    max: 100,
    default: 100,
    unit: EffectUnit::Percent,
}];

/// Назначенная таблица и её настройка. Копия дешёвая: числа таблицы общие.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LutSettings {
    table: Arc<Lut>,
    input: LutInput,
    strength: i32,
}

impl LutSettings {
    pub fn new(table: Arc<Lut>, input: LutInput) -> Self {
        Self {
            table,
            input,
            strength: PARAMETERS[0].default,
        }
    }

    pub const fn table(&self) -> &Arc<Lut> {
        &self.table
    }

    pub const fn input(&self) -> LutInput {
        self.input
    }

    pub fn with_input(&self, input: LutInput) -> Self {
        Self {
            input,
            ..self.clone()
        }
    }

    pub(super) fn parameters() -> &'static [EffectParameter] {
        &PARAMETERS
    }

    pub const fn strength(&self) -> i32 {
        self.strength
    }

    /// Сила за пределом прижимается к нему.
    pub fn with_strength(&self, percent: i32) -> Self {
        let [parameter] = &PARAMETERS;
        Self {
            strength: percent.clamp(parameter.min, parameter.max),
            ..self.clone()
        }
    }

    /// Log, который клип с таким файлом отдаёт таблице дважды: и редактор его уже проявил, и
    /// таблица рассчитана проявлять сама. Возвращает вход, с которым ошибки нет.
    pub fn developed_twice(&self, source: SourceColor) -> Option<Profile> {
        match self.input {
            LutInput::Screen => log_input(&self.table, source),
            LutInput::Log(_) => None,
        }
    }
}

/// Какой вход нужен таблице на клипе с таким файлом. Непроявленный файл идёт в неё как есть:
/// его числа и есть Log.
pub fn fitting_input(table: &Lut, source: SourceColor) -> LutInput {
    log_input(table, source).map_or(LutInput::Screen, LutInput::Log)
}

fn log_input(table: &Lut, source: SourceColor) -> Option<Profile> {
    let shot = source.profile().filter(|profile| profile.is_log())?;
    Some(match table.expected_log()? {
        LogInName::Known(expected) => expected,
        // Какой именно Log, имя не говорит: вероятнее всего тот, которым снято.
        LogInName::Unnamed => shot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::lut_named;

    #[test]
    fn a_developing_table_takes_log_only_from_a_developed_clip() {
        let sony = lut_named("SLog3SGamut3.CineToLC-709");
        let action = lut_named("D-Log_M_to_Rec709");
        let look = lut_named("Teal and orange");
        let shot = |profile| SourceColor::Profile(profile);
        for (table, source, expected) in [
            (&sony, SourceColor::AsRecorded, LutInput::Screen),
            (&sony, shot(Profile::Rec709), LutInput::Screen),
            (
                &sony,
                shot(Profile::SLog3Cine),
                LutInput::Log(Profile::SLog3Cine),
            ),
            // Снято другой камерой: свет упакуется в тот Log, который ждёт таблица.
            (
                &sony,
                shot(Profile::VLog),
                LutInput::Log(Profile::SLog3Cine),
            ),
            (&action, shot(Profile::DLog), LutInput::Log(Profile::DLog)),
            (&look, shot(Profile::SLog3Cine), LutInput::Screen),
        ] {
            assert_eq!(fitting_input(table, source), expected, "{}", table.name());
        }
    }

    #[test]
    fn double_development_is_noticed_and_goes_away_with_the_right_input() {
        let settings = LutSettings::new(lut_named("VLog_to_V709"), LutInput::Screen);
        let shot = SourceColor::Profile(Profile::VLog);
        assert_eq!(settings.developed_twice(shot), Some(Profile::VLog));
        assert_eq!(settings.developed_twice(SourceColor::AsRecorded), None);
        let fixed = settings.with_input(LutInput::Log(Profile::VLog));
        assert_eq!(fixed.developed_twice(shot), None);
        assert_eq!(fixed.strength(), 100);
        assert_eq!(fixed.with_strength(900).strength(), 100);
    }
}
