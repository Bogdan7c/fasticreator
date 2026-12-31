//! Звук, музыка и правки по речи.
use super::*;
use crate::{
    app::{
        equivalence_tests::start::{TONE, id},
        speech_edit_tests::click_word,
        transcript_tests,
    },
    model::performance::Performance,
};
use media_engine::{
    test_support::spoken,
    transcript::{SpeechProgress, Transcripts},
};
use model_store::Presence;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[
    &MUTE,
    &BALANCE,
    &TEMPO,
    &METER,
    &PATTERN_NAME,
    &PATTERN_LENGTH,
    &INSTRUMENT_NAME,
    &CUT_WORD,
    &EVEN_VOICE,
    &SOLO,
];

/// Что звучит в тоне стенда по словам распознавателя: четыре слова по полсекунды с первой секунды.
const PHRASE: &str = "раз два три четыре";

/// Звук: выключить дорожку тона кнопкой в её шапке.
const MUTE: Intent = Intent {
    name: "выключить дорожку",
    covers: &["track.set_muted"],
    start: Start::plain,
    hand: |window, _| window.click("Mute / unmute track"),
    program: |speaker, start| {
        let input = json!({ "track": start.track_of(start.tone), "muted": true });
        ask(speaker, "track.set_muted", input)
    },
    ends: DONE,
};

/// Звук: слушать одну дорожку.
const SOLO: Intent = Intent {
    name: "слушать одну дорожку",
    covers: &["track.set_solo"],
    start: Start::plain,
    hand: |window, _| {
        // Звуковая дорожка в проекте одна, а подпись кнопки кончается её именем.
        window.harness.get_by_label_contains("Solo ").click();
        window.settle();
    },
    program: |speaker, start| {
        let input = json!({ "track": start.track_of(start.tone), "solo": true });
        ask(speaker, "track.set_solo", input)
    },
    ends: DONE,
};

/// Звук: уравнять громкость под подкаст. Это служба ядра: рука жмёт кнопку, программа заказывает работу и ждёт конца.
const BALANCE: Intent = Intent {
    name: "уравнять звук",
    covers: &["sound.balance"],
    start: Start::plain,
    hand: |window, _| {
        window.click("Balance sound");
        window.click("Podcast");
        wait_until(window, "расчёт кончился", |window| {
            window.app().state.balance_progress.is_none()
        });
    },
    program: |speaker, _| {
        speaker
            .work("sound.balance", json!({ "loudness": -16.0 }))
            .map(drop)
    },
    ends: DONE,
};

/// Музыка: темп проекта из сетки нот.
const TEMPO: Intent = Intent {
    name: "темп",
    covers: &["music.set_tempo"],
    start: with_bell,
    hand: |window, _| {
        click_chip(window, "Bell");
        type_number(window, "Tempo", "96");
    },
    program: |speaker, _| ask(speaker, "music.set_tempo", json!({ "tempo": 96 })),
    ends: DONE,
};

/// Музыка: размер такта, рядом с темпом.
const METER: Intent = Intent {
    name: "размер такта",
    covers: &["music.set_meter"],
    start: with_bell,
    hand: |window, _| {
        click_chip(window, "Bell");
        type_number(window, "Beats in a bar", "3");
    },
    program: |speaker, _| {
        let meter = json!({ "beats": 3, "unit": 4 });
        ask(speaker, "music.set_meter", json!({ "meter": meter }))
    },
    ends: DONE,
};

/// Музыка: имя узора из меню на самом имени.
const PATTERN_NAME: Intent = Intent {
    name: "имя узора",
    covers: &["pattern.rename"],
    start: with_bell,
    hand: |window, _| {
        click_chip(window, "Bell");
        rename(window, "Pattern name", "Verse");
    },
    program: |speaker, start| {
        let input = json!({ "pattern": pattern_of(start), "name": "Verse" });
        ask(speaker, "pattern.rename", input)
    },
    ends: DONE,
};

/// Музыка: длина узора из того же меню.
const PATTERN_LENGTH: Intent = Intent {
    name: "длина узора",
    covers: &["pattern.set_length"],
    start: with_bell,
    hand: |window, _| {
        click_chip(window, "Bell");
        open_menu(window, "Pattern name");
        type_number(window, "Pattern length", "3");
    },
    program: |speaker, start| {
        // Три такта по четыре четверти.
        let input = json!({ "pattern": pattern_of(start), "length": "12q" });
        ask(speaker, "pattern.set_length", input)
    },
    ends: DONE,
};

/// Музыка: имя инструмента из инспектора.
const INSTRUMENT_NAME: Intent = Intent {
    name: "имя инструмента",
    covers: &["instrument.rename"],
    start: with_bell,
    hand: |window, _| {
        click_chip(window, "Bell");
        rename(window, "Instrument name", "Chime");
    },
    program: |speaker, start| {
        let instrument = performance_of(start).instrument().value();
        let input = json!({ "instrument": format!("instrument:{instrument}"), "name": "Chime" });
        ask(speaker, "instrument.rename", input)
    },
    ends: DONE,
};

/// Проект стенда с колоколом, у которого есть своя нота.
fn with_bell() -> Start {
    let notes = json!([{ "from": "0q", "pitch": 60, "to": "1q" }]);
    let new = json!({
        "place": { "new_track": "bottom" },
        "plays": { "notes": { "notes": notes } },
        "sound": { "name": "bell" },
        "timeline": { "start": "0s", "end": "4s" },
    });
    Start::plain().prepared(&[("instrument.place", json!({ "new": new }))])
}

/// Что играет единственный клип с инструментом.
fn performance_of(start: &Start) -> &Performance {
    let mut clips = start
        .project
        .tracks()
        .iter()
        .flat_map(|track| track.clips());
    clips
        .find_map(|clip| clip.performance())
        .expect("клип с инструментом")
}

fn pattern_of(start: &Start) -> String {
    let (pattern, _) = performance_of(start).pattern().expect("узор");
    format!("pattern:{}", pattern.value())
}

/// Правый щелчок по имени: меню узора или инструмента.
fn open_menu(window: &mut Window, name: &str) {
    window.harness.get_by_label(name).click_secondary();
    window.settle();
}

/// Переименовать рукой: пункт меню, набор и Enter.
fn rename(window: &mut Window, name: &str, typed: &str) {
    open_menu(window, name);
    window.click("Rename");
    retype(window, typed);
    window.press(Modifiers::NONE, Key::Enter);
}

/// Правка по речи: щёлкнуть слово в тексте и убрать его из монтажа.
pub(super) const CUT_WORD: Intent = Intent {
    name: "вырезать слово",
    covers: &["timeline.remove_ranges"],
    // Слова ищут в дорожках голоса: тон стенда объявлен голосом.
    start: || {
        let start = Start::plain();
        let track = start.track_of(start.tone);
        start.prepared(&[("track.set_role", json!({ "track": track, "role": "voice" }))])
    },
    hand: |window, start| {
        let (speech, models) = (
            window.app().fake_speech.clone(),
            window.app().fake_models.clone(),
        );
        models.put(transcript_tests::BEST, Presence::Ready);
        models.put(transcript_tests::WORDS, Presence::Ready);
        click_leftmost(window, "Captions");
        window.click("Transcribe");
        let file = (start.tone_file.clone(), vec![spoken(PHRASE, 1.0, 2.0)]);
        speech.state().transcripts = Transcripts::from_iter([file]);
        speech.state().progress = Some(SpeechProgress::Ready);
        window.settle();
        click_word(window, PHRASE, "два", Modifiers::NONE);
        window.press(Modifiers::NONE, Key::Delete);
    },
    program: |speaker, _| {
        let ranges = json!([{ "start": "1.5s", "end": "2s" }]);
        let input = json!({ "ranges": ranges, "gap": "close" });
        ask(speaker, "timeline.remove_ranges", input)
    },
    ends: DONE,
};

/// Звук: голос клипа ровнее. Очистка от шума лежит рядом, той же командой, но чистый звук готовят потом, и сличать до него нечего.
const EVEN_VOICE: Intent = Intent {
    name: "ровный голос",
    covers: &["clip.set_voice_care"],
    start: Start::plain,
    hand: |window, _| {
        click_chip(window, TONE);
        type_number(window, "Even voice", "50");
    },
    program: |speaker, start| {
        let care = json!({ "evenness": 50.0, "cleaning": 0.0 });
        let input = json!({ "clip": id(start.tone), "care": care });
        ask(speaker, "clip.set_voice_care", input)
    },
    ends: DONE,
};

#[test]
fn a_track_is_heard_alone_by_every_way() {
    all_ways_agree(&SOLO);
}

#[test]
fn a_voice_is_evened_by_every_way() {
    all_ways_agree(&EVEN_VOICE);
}

#[test]
fn a_balance_is_the_same_by_every_way() {
    all_ways_agree(&BALANCE);
}

#[test]
fn a_meter_is_the_same_by_every_way() {
    all_ways_agree(&METER);
}

#[test]
fn a_pattern_name_is_the_same_by_every_way() {
    all_ways_agree(&PATTERN_NAME);
}

#[test]
fn a_pattern_length_is_the_same_by_every_way() {
    all_ways_agree(&PATTERN_LENGTH);
}

#[test]
fn an_instrument_name_is_the_same_by_every_way() {
    all_ways_agree(&INSTRUMENT_NAME);
}

#[test]
fn a_muted_track_is_the_same_by_every_way() {
    all_ways_agree(&MUTE);
}

#[test]
fn a_tempo_is_the_same_by_every_way() {
    all_ways_agree(&TEMPO);
}

#[test]
fn a_word_cut_out_is_the_same_by_every_way() {
    all_ways_agree(&CUT_WORD);
}
