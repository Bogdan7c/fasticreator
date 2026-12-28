//! Выбрать клипы, переход, маркер, ключи или слова речи.
use super::{
    super::EditorApp,
    named::{Ground, wrong_kind},
};
use crate::{
    library::LibraryTab,
    model::{difference::DocumentObject, ids::ClipId},
    spoken::WordKey,
    state::{key_desk::KeyframeSelection, speech_selection::WordSpan, transcript::TranscriptStage},
    workspace::PanelId,
};
use egui::Context;
use kernel::reasons;
use operations::{
    Names, reasons as language,
    wire::{Around, Wire, keys::KnobRef, time::ClipMoment},
};
use protocol::{
    ClientId, ObjectId, Refusal, RefusalCode,
    window::{ChosenKey, TimeSpan, WindowChoice},
};
use serde::Deserialize as _;

impl EditorApp {
    pub(super) fn choose_wanted(
        &mut self,
        choice: WindowChoice,
        by: ClientId,
        context: &Context,
    ) -> Result<(), Refusal> {
        let ground = self.open_ground();
        match choice {
            WindowChoice::Nothing => {
                self.with_the_hand_kept(by, |app| app.state.select_nothing());
            }
            WindowChoice::Clips(names) => {
                let clips = self.clips_named(&ground, &names)?;
                self.with_the_hand_kept(by, |app| {
                    app.state.select_nothing();
                    app.state.set_selection(&clips, false);
                });
            }
            WindowChoice::Transition(name) => {
                let found = self.named(&ground, &name, "choose.transition")?;
                let DocumentObject::Transition(transition) = found else {
                    return Err(wrong_kind(&name).in_field("choose.transition"));
                };
                self.with_the_hand_kept(by, |app| {
                    app.state.select_nothing();
                    app.state.select_transition(transition);
                });
            }
            WindowChoice::Marker(name) => {
                let found = self.named(&ground, &name, "choose.marker")?;
                let DocumentObject::Marker(marker) = found else {
                    return Err(wrong_kind(&name).in_field("choose.marker"));
                };
                self.with_the_hand_kept(by, |app| {
                    app.state.select_nothing();
                    app.state.select_marker(marker);
                });
            }
            WindowChoice::Keys(names) => {
                let (clip, keys) = self.keys_named(&ground, &names)?;
                self.with_the_hand_kept(by, |app| {
                    app.state.select_nothing();
                    app.state.select_keys(clip, keys);
                });
            }
            WindowChoice::Words(span) => {
                let words = self.words_named(&span)?;
                self.with_the_hand_kept(by, |app| {
                    app.state.select_nothing();
                    app.show_speech(context);
                    app.state.speech_selection.select(words);
                });
            }
        }
        Ok(())
    }

    fn clips_named(&self, ground: &Ground, names: &[ObjectId]) -> Result<Vec<ClipId>, Refusal> {
        if names.is_empty() {
            return Err(empty_list("choose.clips"));
        }
        let mut clips = Vec::with_capacity(names.len());
        let mut known = std::collections::HashSet::with_capacity(names.len());
        for (index, name) in names.iter().enumerate() {
            let clip = self.named_clip(ground, name, &format!("choose.clips[{index}]"))?;
            if known.insert(clip) {
                clips.push(clip);
            }
        }
        Ok(clips)
    }

    fn keys_named(
        &self,
        ground: &Ground,
        names: &[ChosenKey],
    ) -> Result<(ClipId, Vec<KeyframeSelection>), Refusal> {
        let Some(first) = names.first() else {
            return Err(empty_list("choose.keys"));
        };
        let clip = self.named_clip(ground, &first.clip, "choose.keys[0].clip")?;
        let created = Names::default();
        let around = Around::new(&ground.document, &created, self.controller.knowledge());
        let mut keys = Vec::with_capacity(names.len());
        for (index, name) in names.iter().enumerate() {
            let field = |field: &str| format!("choose.keys[{index}].{field}");
            if name.clip != first.clip {
                let refusal = Refusal::new(RefusalCode::NotAllowedHere);
                let refusal = refusal.because(reasons::WINDOW_SEVERAL_CLIPS);
                return Err(refusal.about(name.clip.clone()).in_field(field("clip")));
            }
            let knob = KnobRef::deserialize(&name.knob).map_err(|error| {
                let refusal = Refusal::new(RefusalCode::Malformed).because(language::KNOB_UNKNOWN);
                refusal
                    .in_field(field("knob"))
                    .with("why", error.to_string())
            })?;
            let parameter = knob.read(&around);
            let parameter =
                parameter.map_err(|fault| Refusal::from(fault).in_field(field("knob")))?;
            let at = ClipMoment(name.at.clone()).read(&around);
            let at = at.map_err(|fault| Refusal::from(fault).in_field(field("at")))?;
            let key = KeyframeSelection {
                clip,
                parameter,
                at,
            };
            if !self.has_key(&key) {
                let refusal = Refusal::new(RefusalCode::NotFound).because(language::KEY_NOT_FOUND);
                return Err(refusal.about(name.clip.clone()).in_field(field("at")));
            }
            keys.push(key);
        }
        Ok((clip, keys))
    }

    /// Слова, которые звучат в этом отрезке хотя бы частью. Вырезанные не звучат.
    fn words_named(&mut self, span: &TimeSpan) -> Result<WordSpan, Refusal> {
        let range = self.span_of(span, "choose.words")?;
        self.hear_speech()?;
        let lines = self.state.transcript.lines.iter();
        let words = lines.flat_map(|line| &line.words);
        let mut heard = words.filter(|word| {
            word.cut.is_none() && word.start < range.end() && word.end > range.start()
        });
        let silent = || Refusal::new(RefusalCode::NotFound).because(reasons::SPEECH_NO_WORDS);
        let first = heard.next().ok_or_else(silent)?;
        let last = heard.next_back().unwrap_or(first);
        Ok(WordSpan {
            anchor: WordKey::of(first),
            head: WordKey::of(last),
        })
    }

    /// Речь нынешнего монтажа, если она расслышана вся. Слушать её или качать модели чужая просьба не начинает: это решает
    /// человек.
    pub(super) fn hear_speech(&mut self) -> Result<(), Refusal> {
        self.read_transcript();
        if self.state.transcript.stage == TranscriptStage::Done {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::NotReady).because(reasons::SPEECH_NOT_HEARD))
    }

    /// Выбранные слова видно в расшифровке: она открывается, как её открыл бы человек.
    pub(super) fn show_speech(&mut self, context: &Context) {
        if self.state.library.tab != LibraryTab::Subtitles {
            self.state.library.select_tab(LibraryTab::Subtitles);
        }
        self.workspace.show_panel(PanelId::Library, context);
    }
}

fn empty_list(field: &str) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Malformed).because(language::VALUE_WRONG_LENGTH);
    refusal.in_field(field).with("least", 1)
}
