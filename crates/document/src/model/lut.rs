//! Таблица цвета в проекте. Документ хранит саму таблицу, а не путь к файлу: проект переживает
//! и удаление файла, и переезд на другой компьютер.
use super::source_color::SourceColor;
use color::{LogInName, Lut, LutInput, Profile};
use effect_catalog::{KnobValues, Settings, built_in};
use std::sync::Arc;

/// Назначенная таблица и её настройка. Копия дешёвая: числа таблицы общие.
#[derive(Debug, Clone, PartialEq)]
pub struct LutSettings {
    table: Arc<Lut>,
    input: LutInput,
    settings: Settings,
}

essence::essence! {
    struct LutSettings { table, input, settings }
}

impl LutSettings {
    pub fn new(table: Arc<Lut>, input: LutInput) -> Self {
        Self::restored(table, input, KnobValues::new())
    }

    pub fn restored(table: Arc<Lut>, input: LutInput, values: KnobValues) -> Self {
        Self {
            table,
            input,
            settings: Settings::restored(Arc::clone(built_in::lut()), values),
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

    /// Описание таблицы как эффекта и положение её ручек.
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    pub(super) fn with_settings(&self, settings: Settings) -> Self {
        Self {
            settings,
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

/// Вход, с которым таблица показана на образце в библиотеке. Образец проявлен, а таблице для Log
/// нужен Log; если её имя не говорит какой, подходит любой: кривые камер похожи.
pub fn sample_input(table: &Lut) -> LutInput {
    fitting_input(table, SourceColor::Profile(Profile::SLog3Cine))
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
    }
}
