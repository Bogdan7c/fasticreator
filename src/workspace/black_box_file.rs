//! Как раздел `[black_box]` читается из файла и пишется в него.
//!
//! Читается поверх обычных значений: всего, чего в файле нет, — целого раздела, таблицы или одного числа в таблице
//! порога — берётся обычное. Пишутся только отличия от обычных: записанное число застывает, и новая сборка с лучшим
//! умолчанием его уже не поменяла бы.

use super::black_box::BlackBoxSettings;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::Error as _};
use toml::{Table, Value};

/// Раздел целиком, без вычитания обычного.
struct Whole<'a>(&'a BlackBoxSettings);

impl Serialize for Whole<'_> {
    fn serialize<To: Serializer>(&self, to: To) -> Result<To::Ok, To::Error> {
        BlackBoxSettings::serialize(self.0, to)
    }
}

fn whole(settings: &BlackBoxSettings) -> Result<Table, toml::ser::Error> {
    Table::try_from(Whole(settings))
}

impl Serialize for BlackBoxSettings {
    fn serialize<To: Serializer>(&self, to: To) -> Result<To::Ok, To::Error> {
        let mut written = whole(self).map_err(To::Error::custom)?;
        let usual = whole(&Self::default()).map_err(To::Error::custom)?;
        keep_differences(&mut written, &usual);
        written.serialize(to)
    }
}

impl<'de> Deserialize<'de> for BlackBoxSettings {
    fn deserialize<From: Deserializer<'de>>(from: From) -> Result<Self, From::Error> {
        let written = Table::deserialize(from)?;
        let mut settings = whole(&Self::default()).map_err(From::Error::custom)?;
        overlay(&mut settings, written);
        // Незнакомые ключи и чужие типы остаются на месте: о них скажет выведенный разбор.
        BlackBoxSettings::deserialize(Value::Table(settings)).map_err(From::Error::custom)
    }
}

/// Кладёт написанное в файле поверх обычного, таблицу в таблицу.
fn overlay(usual: &mut Table, written: Table) {
    for (key, value) in written {
        match (usual.get_mut(&key), value) {
            (Some(Value::Table(usual)), Value::Table(written)) => overlay(usual, written),
            (_, value) => {
                usual.insert(key, value);
            }
        }
    }
}

/// Оставляет то, что отличается от обычного; опустевшие таблицы убирает.
fn keep_differences(written: &mut Table, usual: &Table) {
    written.retain(|key, value| match (value, usual.get(key)) {
        (Value::Table(value), Some(Value::Table(usual))) => {
            keep_differences(value, usual);
            !value.is_empty()
        }
        (value, usual) => usual != Some(value),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{
        WorkspaceSettings,
        black_box::AUTOMATIC_RECORDS,
        store::{FORMAT_VERSION, read_text},
    };
    use std::time::Duration;

    fn file(section: &str) -> String {
        format!("version = {FORMAT_VERSION}\n{section}")
    }

    fn read(section: &str) -> WorkspaceSettings {
        read_text(&file(section)).unwrap().settings
    }

    #[test]
    fn a_half_written_threshold_keeps_the_rest_of_the_file_and_the_usual_numbers() {
        let settings = read(
            "[black_box]\nkeep_last_seconds = 90\n\
             [black_box.triggers.long_frame]\nover_ms = 250\n\
             [black_box.triggers.desynchronization]\nenabled = false\n\
             [black_box.triggers.error]\n",
        );
        let black_box = settings.black_box;
        let usual = BlackBoxSettings::default();
        assert_eq!(black_box.keep_last_seconds, 90);
        assert!(black_box.triggers.long_frame.enabled);
        assert_eq!(
            black_box.triggers.long_frame.over,
            Duration::from_millis(250)
        );
        assert!(!black_box.triggers.desynchronization.enabled);
        assert_eq!(
            black_box.triggers.desynchronization.over,
            usual.triggers.desynchronization.over
        );
        assert_eq!(black_box.triggers.error, usual.triggers.error);
    }

    #[test]
    fn a_partial_memory_table_keeps_the_editors_own_sizes() {
        let black_box = read("[black_box.memory]\nenabled = false\n").black_box;
        let usual = BlackBoxSettings::default();
        assert!(!black_box.memory.enabled);
        assert_eq!(black_box.memory.records_per_thread, AUTOMATIC_RECORDS);
        assert_eq!(black_box.memory.rings_bytes, usual.memory.rings_bytes);
    }

    #[test]
    fn only_what_differs_is_written_and_reads_back() {
        let mut settings = WorkspaceSettings::default();
        settings.black_box.disk.enabled = true;
        settings.black_box.disk.keep_for = None;
        settings.black_box.triggers.long_frame.over = Duration::from_millis(250);
        let text = toml::to_string_pretty(&settings).unwrap();
        let written: Table = toml::from_str(&text).unwrap();
        let expected: Table = toml::from_str(
            "[disk]\nenabled = true\nkeep_ms = \"never\"\n[triggers.long_frame]\nover_ms = 250\n",
        )
        .unwrap();
        assert_eq!(written["black_box"].as_table(), Some(&expected), "{text}");
        assert_eq!(
            toml::from_str::<WorkspaceSettings>(&text)
                .unwrap()
                .black_box,
            settings.black_box
        );
    }

    #[test]
    fn a_misspelled_key_is_still_refused() {
        let text = file("[black_box.triggers.long_frame]\nover = 250\n");
        assert!(toml::from_str::<WorkspaceSettings>(&text).is_err());
    }
}
