//! Библиотека и настройки: файлы, таблицы, форматы кадра, сам проект.
use super::operations;
use crate::wire::{
    graphics::MediaRemovalPolicy,
    ids::{ClipRef, FormatRef, MediaRef, TableRef},
    is_default,
    media::{FrameSize, MediaFile, SourceColor, SpeechFix},
    project::{FrameFit, PlacePart, SafeZone, Settings},
    tables::{DecimalMark, NewTable, Sheet, TableFile},
    time::Span,
};

operations! {
    /// Правки библиотеки и настроек.
    LibraryOperation {
        /// Меняет названные настройки проекта: кадр, частоту, звук, смаз.
        "project.set" SetProject {
            settings: Settings,
        }
        refuses [AUDIO_FORMAT_ZERO, FRAME_RATE_ZERO, FRAME_SIZE_ZERO]

        example { "settings": { "frame_size": { "width": 1080, "height": 1920 }, "frame_rate": "30000/1001" } };

        /// Кладёт файл в библиотеку. Файл уже разобран: команда верит описанию.
        "media.add" AddMedia {
            file: MediaFile,
        }
        refuses [
            MEDIA_FRAME_WITHOUT_PICTURE, MEDIA_HAS_NO_LENGTH, MEDIA_NAME_EMPTY, MEDIA_PATH_EMPTY,
            FRAME_RATE_ZERO, FRAME_SIZE_ZERO,
        ]

        creates [Media]
        example { "file": {
            "name": "beach.mp4", "path": "/project/beach.mp4", "has_video": true, "has_audio": true,
            "duration": "12.5s", "frame_size": { "width": 1920, "height": 1080 }, "frame_rate": "25"
        } };

        /// Убирает файл из библиотеки.
        "media.remove" RemoveMedia {
            media: MediaRef,
            #[serde(default, skip_serializing_if = "is_default")]
            policy: MediaRemovalPolicy,
        }
        refuses [MEDIA_IN_USE, MEDIA_NOT_FOUND]
        example { "media": "media:4" };

        /// Говорит, где файл лежит теперь.
        "media.relink" RelinkMedia {
            media: MediaRef,
            #[schemars(extend("x-rights" = ["read_files"]))]
            path: String,
        }
        refuses [MEDIA_NOT_FOUND, MEDIA_PATH_EMPTY]
        example { "media": "media:1", "path": "/project/moved.mp4" };

        /// Назначает файлам профиль цвета. Изменятся все их клипы.
        "media.set_color" SetMediaColor {
            media: Vec<MediaRef>,
            color: SourceColor,
        }
        refuses [MEDIA_HAS_NO_PICTURE, MEDIA_NOT_FOUND]
        example { "media": ["media:1"], "color": "s_log3" };

        /// Записывает, что на самом деле сказано в этом месте файла.
        "media.fix_speech" FixSpeech {
            media: MediaRef,
            fix: SpeechFix,
            /// Где это звучит в открытом монтаже.
            heard: Span,
        }
        refuses [MEDIA_NOT_FOUND, RANGE_EMPTY, SPEECH_FIX_EMPTY, TIME_NEGATIVE]
        example {
            "media": "media:1",
            "fix": { "start": "1s", "end": "1.5s", "text": "привет" },
            "heard": { "start": "1s", "end": "1.5s" }
        };

        /// Заводит таблицу.
        "table.add" AddTable {
            table: NewTable,
        }
        creates [Table]
        example { "table": { "name": "Гости", "sheet": { "columns": ["Имя"], "rows": [["Анна"], ["Борис"]] } } };

        /// Убирает таблицу. Диаграммы по ней остаются, какими были.
        "table.remove" RemoveTable {
            table: TableRef,
        }
        refuses [TABLE_NOT_FOUND]
        example { "table": "table:1" };

        /// Переименовывает таблицу.
        "table.rename" RenameTable {
            table: TableRef,
            name: String,
        }
        refuses [TABLE_NOT_FOUND]
        example { "table": "table:1", "name": "Итоги" };

        /// Меняет все ячейки сразу: изменился файл или вставили другую таблицу.
        "table.refill" RefillTable {
            table: TableRef,
            sheet: Sheet,
        }
        refuses [TABLE_NOT_FOUND]
        example { "table": "table:1", "sheet": { "columns": ["Месяц", "Продажи"], "rows": [["Март", "7"]] } };

        /// Берёт другой файл, перестаёт за ним следить или забывает о нём.
        "table.set_file" SetTableFile {
            table: TableRef,
            file: Option<TableFile>,
        }
        refuses [TABLE_NOT_FOUND]
        example { "table": "table:1", "file": { "path": "/project/sales.csv", "is_followed": false } };

        /// Чем отделена дробная часть там, где этого не видно по самим числам. `null` — догадается программа.
        "table.set_decimal_mark" SetTableMark {
            table: TableRef,
            mark: Option<DecimalMark>,
        }
        refuses [TABLE_NOT_FOUND]
        example { "table": "table:1", "mark": "comma" };

        /// Пишет в ячейку.
        "table.write_cell" WriteCell {
            table: TableRef,
            /// С нуля.
            row: usize,
            /// С нуля.
            column: usize,
            text: String,
        }
        refuses [TABLE_CELL_NOT_FOUND, TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "row": 0, "column": 1, "text": "42" };

        /// Ставит вместо таблицы другую целиком, вместе с именами колонок.
        "table.replace_cells" ReplaceCells {
            table: TableRef,
            sheet: Sheet,
        }
        refuses [TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "sheet": { "columns": ["Месяц", "Продажи"], "rows": [["Май", "9"]] } };

        /// Вставляет кусок другой таблицы, начиная с этой ячейки.
        "table.paste_cells" PasteCells {
            table: TableRef,
            /// С нуля.
            row: usize,
            /// С нуля.
            column: usize,
            cells: Vec<Vec<String>>,
        }
        refuses [TABLE_FOLLOWS_FILE, TABLE_FULL, TABLE_NOT_FOUND]

        example { "table": "table:1", "row": 0, "column": 0, "cells": [["Июнь", "11"]] };

        /// Вставляет пустую строку перед строкой с этим номером, с нуля.
        "table.insert_row" InsertRow {
            table: TableRef,
            row: usize,
        }
        refuses [TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "row": 1 };

        /// Убирает строку с этим номером, с нуля.
        "table.remove_row" RemoveRow {
            table: TableRef,
            row: usize,
        }
        refuses [TABLE_CELL_NOT_FOUND, TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "row": 1 };

        /// Добавляет колонку.
        "table.add_column" AddColumn {
            table: TableRef,
            name: String,
        }
        refuses [TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "name": "Рост" };

        /// Переименовывает колонку с этим номером, с нуля.
        "table.rename_column" RenameColumn {
            table: TableRef,
            column: usize,
            name: String,
        }
        refuses [TABLE_CELL_NOT_FOUND, TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "column": 1, "name": "Выручка" };

        /// Убирает колонку с этим номером, с нуля.
        "table.remove_column" RemoveColumn {
            table: TableRef,
            column: usize,
        }
        refuses [TABLE_CELL_NOT_FOUND, TABLE_FOLLOWS_FILE, TABLE_NOT_FOUND]

        example { "table": "table:1", "column": 1 };

        /// Заводит формат кадра: тот же монтаж для другой площадки.
        "format.add" AddFormat {
            size: FrameSize,
            name: String,
        }
        refuses [FRAME_SIZE_ZERO]
        creates [Format]
        example { "size": { "width": 1080, "height": 1350 }, "name": "Лента" };

        /// Переименовывает формат.
        "format.rename" RenameFormat {
            format: FormatRef,
            name: String,
        }
        refuses [FORMAT_NOT_FOUND]
        example { "format": "format:format-1", "name": "Истории" };

        /// Убирает формат вместе с тем, как в нём стояли клипы.
        "format.remove" RemoveFormat {
            format: FormatRef,
        }
        refuses [FORMAT_NOT_FOUND]
        example { "format": "format:format-1" };

        /// Отмечает места у краёв, которые закроет сама площадка. `null` вместо зоны — убрать.
        "format.set_zone" SetFormatZone {
            /// Не назван — основной кадр.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            format: Option<FormatRef>,
            zone: Option<SafeZone>,
        }
        refuses [FORMAT_NOT_FOUND]
        example { "format": "format:format-1", "zone": {
            "name": "Истории", "left": 0.05, "top": 0.14, "right": 0.05, "bottom": 0.2
        } };

        /// Как клипы встают в кадр формата. Место, поправленное руками, при этом забывается.
        "format.fit" FitFormat {
            format: FormatRef,
            clips: Vec<ClipRef>,
            fit: FrameFit,
        }
        refuses [CLIP_NOT_FOUND, FORMAT_NOT_FOUND, TRACK_LOCKED]
        example { "format": "format:format-1", "clips": ["clip:1"], "fit": "whole" };

        /// Клипы снова стоят там, где их поставила программа.
        "format.forget" ForgetFormat {
            format: FormatRef,
            clips: Vec<ClipRef>,
            /// Что забыть. Пусто — всё.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            parts: Vec<PlacePart>,
        }
        refuses [CLIP_NOT_FOUND, FORMAT_NOT_FOUND, TRACK_LOCKED]
        example { "format": "format:format-1", "clips": ["clip:1"], "parts": ["position"] };
    }
}
