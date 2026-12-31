//! Звук, музыка и правки по речи.
use super::*;
use crate::app::{speech_edit_tests::click_word, transcript_tests};
use media_engine::{
    test_support::spoken,
    transcript::{SpeechProgress, Transcripts},
};
use model_store::Presence;
use serde_json::json;

pub(super) const ALL: &[&Intent] = &[&MUTE, &TEMPO, &CUT_WORD];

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

/// Музыка: темп проекта из сетки нот.
const TEMPO: Intent = Intent {
    name: "темп",
    covers: &["music.set_tempo"],
    start: || {
        let notes = json!([{ "from": "0q", "pitch": 60, "to": "1q" }]);
        let new = json!({
            "place": { "new_track": "bottom" },
            "plays": { "notes": { "notes": notes } },
            "sound": { "name": "bell" },
            "timeline": { "start": "0s", "end": "4s" },
        });
        Start::plain().prepared(&[("instrument.place", json!({ "new": new }))])
    },
    hand: |window, _| {
        click_chip(window, "Bell");
        type_number(window, "Tempo", "96");
    },
    program: |speaker, _| ask(speaker, "music.set_tempo", json!({ "tempo": 96 })),
    ends: DONE,
};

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
