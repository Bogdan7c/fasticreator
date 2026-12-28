//! Инструменты, паттерны и ноты, темп и лад проекта.
use super::operations;
use crate::wire::{
    ids::{ClipRef, InstrumentRef, PatternRef},
    knobs::KnobValues,
    music::{
        Hits, InstrumentSound, Meter, MusicKey, NewInstrument, NoteEdit, PatternMoment, Repeats,
        Tempo,
    },
};

operations! {
    /// Правки музыки.
    MusicOperation {
        /// Ставит инструмент клипом на звуковую дорожку: вместе с ним появляются он сам и его паттерн.
        "instrument.place" Place {
            new: Box<NewInstrument>,
        }
        refuses [
            HITS_REJECTED, INSTRUMENT_UNKNOWN, NOTE_REJECTED, PATTERN_LENGTH_WRONG, TRACK_LOCKED, TRACK_WRONG_KIND,
        ]
        creates [Instrument, Pattern, Note, Clip, Track]
        example { "new": {
            "sound": { "name": "bell" },
            "timeline": { "start": "10s", "end": "14s" },
            "place": { "track": "track:5" },
            "plays": { "notes": { "notes": [
                { "from": "0q", "to": "1q", "pitch": 60 },
                { "from": "3/2q", "to": "2q", "pitch": 67.5, "strength": 0.6 }
            ] } }
        } };

        /// Переименовывает инструмент проекта.
        "instrument.rename" Rename {
            instrument: InstrumentRef,
            name: String,
        }
        refuses [TRACK_LOCKED]
        example { "instrument": "instrument:1", "name": "Мягкий пад" };

        /// Ставит постоянные значения ручек инструмента: слышно во всех его клипах. Ключи и связи ставят ручке клипа —
        /// «instrument.level» — операциями `key.set` и `knob.lead`.
        "instrument.set" SetValues {
            instrument: InstrumentRef,
            values: KnobValues,
        }
        refuses [KNOB_UNKNOWN, KNOB_VALUE_WRONG, TRACK_LOCKED]
        example { "instrument": "instrument:1", "values": { "level": 60.0 } };

        /// Те же ноты играет другой инструмент. Значения ручек с теми же именами остаются.
        "instrument.set_sound" SetSound {
            instrument: InstrumentRef,
            sound: InstrumentSound,
        }
        refuses [INSTRUMENT_UNKNOWN, TRACK_LOCKED]
        example { "instrument": "instrument:1", "sound": { "name": "bass" } };

        /// Инструмент клипа отвечает на удары других клипов. Прежние ноты ждут: их вернёт `instrument.play_notes`.
        "instrument.play_hits" PlayHits {
            clip: ClipRef,
            hits: Hits,
        }
        refuses [CLIP_NOT_INSTRUMENT, HITS_REJECTED, TRACK_LOCKED]
        example { "clip": "clip:25", "hits": { "of": ["clip:15"] } };

        /// Инструмент клипа снова играет ноты.
        "instrument.play_notes" PlayNotes {
            clip: ClipRef,
        }
        refuses [CLIP_NOT_INSTRUMENT, TRACK_LOCKED]
        example { "clip": "clip:26" };

        /// Идёт ли паттерн клипа по кругу.
        "instrument.set_repeats" SetRepeats {
            clip: ClipRef,
            repeats: Repeats,
        }
        refuses [CLIP_NOT_INSTRUMENT, CLIP_PLAYS_HITS, TRACK_LOCKED]
        example { "clip": "clip:25", "repeats": "round" };

        /// Переименовывает паттерн.
        "pattern.rename" RenamePattern {
            pattern: PatternRef,
            name: String,
        }
        refuses [TRACK_LOCKED]
        example { "pattern": "pattern:1", "name": "Припев" };

        /// Меняет длину круга. Ноты за его концом остаются в паттерне и ждут.
        "pattern.set_length" SetPatternLength {
            pattern: PatternRef,
            length: PatternMoment,
        }
        refuses [PATTERN_LENGTH_WRONG, TRACK_LOCKED]
        example { "pattern": "pattern:1", "length": "4q" };

        /// Ставит, двигает, удлиняет, меняет и убирает ноты пачкой: либо проходят все правки, либо ни одна. Подрезка и
        /// разрез клипа нот не трогают, поэтому и правка видна во всех клипах, которые этот паттерн играют.
        "pattern.edit_notes" EditNotes {
            pattern: PatternRef,
            notes: Vec<NoteEdit>,
        }
        refuses [INSTRUMENT_NOT_FOUND, NOTE_NOT_FOUND, NOTE_REJECTED, TRACK_LOCKED]
        creates [Note]
        example { "pattern": "pattern:1", "notes": [
            { "add": { "note": { "from": "2q", "to": "3q", "pitch": 72 } } },
            { "change": { "note": "note:1", "change": { "pitch": 62, "to": "1/2q" } } }
        ] };

        /// Темп проекта. Ноты, поставленные в долях такта, едут вслед за ним, а клипы стоят.
        "music.set_tempo" SetTempo {
            /// Четвертей в минуту.
            tempo: Tempo,
        }
        refuses [MUSIC_WRONG]
        example { "tempo": 96 };

        /// Размер такта.
        "music.set_meter" SetMeter {
            meter: Meter,
        }
        example { "meter": { "beats": 3, "unit": 4 } };

        /// Тоника и лад проекта. Нот они не меняют: по ним сетка подсказывает, что поставить.
        "music.set_key" SetKey {
            key: MusicKey,
        }
        example { "key": { "tonic": "a", "scale": { "named": "minor" } } };
    }
}
