//! Программа указывает человеку на что-то: окно это подсвечивает и подписывает, а выбирает и открывает сам человек, кнопкой Show.
use super::{
    super::{EditorApp, variant_reading::names_of},
    named::{Ground, owner_among, wrong_kind},
};
use crate::{
    library::LibraryTab,
    model::{
        difference::DocumentObject,
        ids::ClipId,
        project::{Project, Track},
        time::{Time, TimeRange},
    },
    session::project::Asker,
    spoken::WordKey,
    state::{
        effect_choice::ChosenEffect,
        format_timecode_compact,
        key_desk::KeyframeSelection,
        player::TransportAction,
        pointing::{Deed, FormerPlace, Note, NoteWish, Pointed},
        speech_selection::{SelectedWords, WordSpan},
        transcript::TranscriptStage,
    },
    ui::{
        inspector::{EffectListRequest, MaskRequest, PinRequest, TrackRequest},
        notices,
        variants::words::quote,
    },
    workspace::PanelId,
};
use egui::Context;
use kernel::reasons;
use operations::{
    Names, object_name, place_name, reasons as language,
    wire::{Around, Wire, keys::KnobRef, time::ClipMoment},
};
use protocol::{
    ClientId, ObjectId, Refusal, RefusalCode, Unit,
    window::{ChosenKey, PointAt, PointTarget, TimeSpan},
};
use serde::Deserialize as _;

/// Длиннее подпись уже не подпись, а письмо: места ей в окне нет. Не настройка, а часть языка, как и сама просьба.
const LONGEST_WHY: usize = 200;

impl EditorApp {
    pub(super) fn point_wanted(&mut self, point: &PointAt, by: &Asker) -> Result<(), Refusal> {
        if point.at == PointTarget::Nothing {
            self.state.pointing.stop_pointing(by.client);
            return Ok(());
        }
        let why = why_told(point.why.as_deref())?;
        let ground = self.ground_at(point.place.as_ref().unwrap_or(&by.place))?;
        let what = self.pointed(&ground, &point.at)?;
        let title = self.title_of_pointed(&ground, &what);
        self.state.pointing.look_from(self.controller.seat());
        self.state.pointing.add(Note {
            by: by.client,
            name: self.name_of_client(by.client),
            title,
            why,
            deed: Deed::PointsAt {
                what,
                seat: ground.seat,
            },
        });
        Ok(())
    }

    fn pointed(&mut self, ground: &Ground, at: &PointTarget) -> Result<Pointed, Refusal> {
        Ok(match at {
            PointTarget::Object(name) => self.pointed_object(ground, name)?,
            PointTarget::Key(key) => Pointed::Key(self.key_named(ground, key)?),
            PointTarget::Words(span) => self.words_named(ground, span)?,
            PointTarget::Span(span) => {
                Pointed::Span(self.span_of(&ground.document, span, "at.span")?)
            }
            // Погасить уже погасили: сюда с этим не приходят.
            PointTarget::Nothing => return Err(Refusal::new(RefusalCode::Malformed)),
        })
    }

    fn pointed_object(&self, ground: &Ground, name: &ObjectId) -> Result<Pointed, Refusal> {
        const FIELD: &str = "at.object";
        if !is_seen_on_the_timeline(name) {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::WINDOW_CANNOT_POINT);
            return Err(refusal.about(name.clone()).in_field(FIELD));
        }
        let object = self.named(ground, name, FIELD)?;
        let mut clips = ground.document.tracks().iter().flat_map(Track::clips);
        let owner = match object {
            // Предмет найден в файле: подсвечен первый клип, где этот файл стоит.
            DocumentObject::Tracked(id) => {
                let file = ground.document.tracked_objects().get(id);
                let file = file.map(|object| object.source());
                let on_it = clips.find(|clip| file.is_some() && clip.media_source() == file);
                on_it.map(|clip| clip.id())
            }
            // Переход и маркер стоят сами по себе.
            _ => owner_among(clips, object),
        };
        Ok(Pointed::Object { object, owner })
    }

    fn key_named(&self, ground: &Ground, name: &ChosenKey) -> Result<KeyframeSelection, Refusal> {
        let DocumentObject::Clip(clip) = self.named(ground, &name.clip, "at.key.clip")? else {
            return Err(wrong_kind(&name.clip).in_field("at.key.clip"));
        };
        let created = Names::default();
        let around = Around::new(&ground.document, &created, self.controller.knowledge());
        let knob = KnobRef::deserialize(&name.knob).map_err(|error| {
            let refusal = Refusal::new(RefusalCode::Malformed).because(language::KNOB_UNKNOWN);
            refusal
                .in_field("at.key.knob")
                .with("why", error.to_string())
        })?;
        let parameter = knob.read(&around);
        let parameter = parameter.map_err(|fault| Refusal::from(fault).in_field("at.key.knob"))?;
        let at = ClipMoment(name.at.clone()).read(&around);
        let at = at.map_err(|fault| Refusal::from(fault).in_field("at.key.at"))?;
        let key = KeyframeSelection {
            clip,
            parameter,
            at,
        };
        if stands(&ground.document, &Pointed::Key(key)) {
            return Ok(key);
        }
        let refusal = Refusal::new(RefusalCode::NotFound).because(language::KEY_NOT_FOUND);
        Err(refusal.about(name.clip.clone()).in_field("at.key.at"))
    }

    /// Слова, которые звучат в этом отрезке хотя бы частью. Вырезанные не звучат. Расшифровка у окна одна — у открытого монтажа.
    fn words_named(&mut self, ground: &Ground, span: &TimeSpan) -> Result<Pointed, Refusal> {
        const FIELD: &str = "at.words";
        let seat = self.controller.seat();
        if !seat.sees_montage_of(ground.seat) {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::WINDOW_OTHER_MONTAGE);
            let here = serde_json::to_value(place_name(seat.place, seat.variant));
            return Err(refusal
                .in_field("place")
                .with("place", here.unwrap_or_default()));
        }
        let range = self.span_of(&ground.document, span, FIELD)?;
        self.hear_speech()?;
        let lines = self.state.transcript.lines.iter();
        let words = lines.flat_map(|line| &line.words);
        let mut heard = words.filter(|word| {
            word.cut.is_none() && word.start < range.end() && word.end > range.start()
        });
        let silent = || Refusal::new(RefusalCode::NotFound).because(reasons::SPEECH_NO_WORDS);
        let first = heard.next().ok_or_else(silent)?;
        let last = heard.next_back().unwrap_or(first);
        let words = WordSpan {
            anchor: WordKey::of(first),
            head: WordKey::of(last),
        };
        let range = TimeRange::new(first.start, last.end).unwrap_or(range);
        Ok(Pointed::Words(words, range))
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
        self.reveal_panel(PanelId::Library, context);
    }

    /// Имя, которым владелец назвал программу: её собственным словам о себе верить незачем.
    pub(super) fn name_of_client(&self, client: ClientId) -> String {
        let known = self.door.name_of(client);
        known.unwrap_or_else(|| "A program".to_owned())
    }

    fn title_of_pointed(&self, ground: &Ground, what: &Pointed) -> String {
        let named = |object: DocumentObject| {
            let unit = Unit {
                object: object_name(object),
                place: place_name(ground.seat.place, ground.seat.variant),
                part: None,
            };
            let names = names_of(&[unit], [&ground.document, &ground.document]);
            names.into_iter().next().unwrap_or_default()
        };
        match what {
            Pointed::Object { object, .. } => named(*object),
            Pointed::Key(key) => format!("{} (keyframe)", named(DocumentObject::Clip(key.clip))),
            Pointed::Words(words, _) => {
                let found = SelectedWords::find(&self.state.transcript.lines, *words);
                found.map_or_else(|| "words".to_owned(), |found| quote(&found.text()))
            }
            Pointed::Span(span) => {
                let [from, to] = [span.start(), span.end()].map(format_timecode_compact);
                format!("{from} – {to}")
            }
        }
    }

    /// Раз в кадр: подсветка гаснет, когда программа ушла или указывать больше не на что, а подпись о месте — когда человек ушёл
    /// оттуда сам.
    pub(in crate::app) fn follow_pointing(&mut self) {
        if self.state.pointing.is_empty() {
            return;
        }
        let here = self.whole_place();
        let mut board = std::mem::take(&mut self.state.pointing);
        board.look_from(here.seat);
        board.retain(|note| match &note.deed {
            Deed::Opened { opened, .. } => *opened == here,
            Deed::PointsAt { what, seat } => {
                let document = self.controller.read_from(*seat);
                self.door.name_of(note.by).is_some()
                    && document.is_ok_and(|document| stands(&document, what))
            }
        });
        self.state.pointing = board;
    }

    /// Человек нажал на подпись. Дальше всё делает он, и дороги здесь те же, что у его щелчков.
    pub(in crate::app) fn follow_note_wish(&mut self, wish: NoteWish, context: &Context) {
        let Some(note) = self.state.pointing.shown().cloned() else {
            return;
        };
        let done = match (wish, note.deed) {
            (NoteWish::Show, Deed::PointsAt { what, seat }) => {
                let place = FormerPlace { seat, table: None };
                let done = self.go_to(place);
                if done.is_ok() {
                    self.select_pointed(&what, context);
                }
                done
            }
            (NoteWish::GoBack, Deed::Opened { former, .. }) => self.go_to(former),
            _ => Ok(()),
        };
        match done {
            Ok(()) => self.state.pointing.close_shown(),
            // Подпись остаётся: закончив начатое, её нажмут ещё раз.
            Err(refusal) => self.state.notify(notices::core_refusal_text(&refusal)),
        }
    }

    fn select_pointed(&mut self, what: &Pointed, context: &Context) {
        self.state.select_nothing();
        match what {
            Pointed::Object { object, owner } => self.select_object(*object, *owner),
            Pointed::Key(key) => {
                self.state.select_keys(key.clip, vec![*key]);
                let clip = self.controller.document().clip(key.clip);
                let at = clip.map(|clip| clip.key_on_timeline(key.at));
                self.seek_to(at);
            }
            Pointed::Words(words, span) => {
                self.show_speech(context);
                self.state.speech_selection.select(*words);
                self.seek_to(Some(span.start()));
            }
            Pointed::Span(span) => {
                self.state.select_range(*span);
                self.seek_to(Some(span.start()));
            }
        }
    }

    fn select_object(&mut self, object: DocumentObject, owner: Option<ClipId>) {
        let document = self.controller.document();
        match object {
            DocumentObject::Marker(marker) => {
                let mut markers = document.markers().iter();
                let at = markers.find(|own| own.id() == marker).map(|own| own.at());
                self.state.select_marker(marker);
                self.seek_to(at);
            }
            DocumentObject::Transition(transition) => {
                let mut transitions = document.transitions().iter();
                let own = transitions.find(|own| own.id() == transition);
                let cut = own.and_then(|own| document.clip(own.joint().outgoing()?));
                let at = cut.map(|clip| clip.end());
                self.state.select_transition(transition);
                self.seek_to(at);
            }
            _ => {
                if let Some(clip) = owner {
                    self.look_into(clip);
                    self.open_part(clip, object);
                }
            }
        }
    }

    /// Выбирает клип и ставит плейхед на него, если стоял он в стороне: указанное должно быть видно на кадре.
    fn look_into(&mut self, clip: ClipId) {
        self.state.select_clip(clip);
        let place = self.controller.document().clip(clip);
        let place = place.map(|clip| clip.timeline());
        let playhead = self.state.player.playhead();
        self.seek_to(
            place
                .filter(|place| !place.contains(playhead))
                .map(|place| place.start()),
        );
    }

    fn seek_to(&mut self, at: Option<Time>) {
        if let Some(at) = at {
            self.apply_transport_action(TransportAction::Seek(at));
        }
    }

    fn open_part(&mut self, clip: ClipId, object: DocumentObject) {
        match object {
            DocumentObject::Effect(effect) => {
                let effect = ChosenEffect::Placed(effect);
                self.follow_effect_list(EffectListRequest::Choose { clip, effect });
            }
            DocumentObject::Mask(mask) => self.follow_mask_request(MaskRequest::Open(mask)),
            DocumentObject::Pin { pin, .. } => {
                let pin = Some(pin);
                self.follow_pin_request(PinRequest::Choose { clip, pin });
            }
            DocumentObject::Zone { zone, .. } => self.state.zones.choose(clip, zone),
            DocumentObject::Force { force, .. } => self.state.particles.choose(clip, force),
            DocumentObject::Tracked(object) => {
                self.follow_track_request(TrackRequest::Open(object));
            }
            _ => {}
        }
    }
}

/// Стоит ли ещё в монтаже то, на что указали. Время и слова никуда не деваются.
fn stands(document: &Project, what: &Pointed) -> bool {
    match what {
        Pointed::Object { object, .. } => super::named::is_open(document, *object),
        Pointed::Key(key) => {
            let track = document.clip(key.clip);
            let track = track.and_then(|clip| clip.keyframe_track(key.parameter));
            track.is_some_and(|track| track.key_at(key.at).is_some())
        }
        Pointed::Words(..) | Pointed::Span(_) => true,
    }
}

/// Слова программы одной строкой: переносы и служебные знаки испортили бы подпись.
fn why_told(why: Option<&str>) -> Result<Option<String>, Refusal> {
    let Some(why) = why else { return Ok(None) };
    let visible = why
        .chars()
        .map(|sign| if sign.is_control() { ' ' } else { sign });
    let visible: String = visible.collect();
    let line = visible.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > LONGEST_WHY {
        let refusal = Refusal::new(RefusalCode::OutOfRange).because(language::VALUE_OUT_OF_RANGE);
        return Err(refusal.in_field("why").with("most", LONGEST_WHY));
    }
    Ok((!line.is_empty()).then_some(line))
}

/// Видно ли такое на дорожках или линейке: подсветить можно только это. Таблицу, вид и ветку открывают через `window.show`.
const fn is_seen_on_the_timeline(name: &ObjectId) -> bool {
    matches!(
        name,
        ObjectId::Clip(_)
            | ObjectId::Transition(_)
            | ObjectId::Marker(_)
            | ObjectId::Effect(_)
            | ObjectId::Mask(_)
            | ObjectId::Pin { .. }
            | ObjectId::Zone { .. }
            | ObjectId::Force { .. }
            | ObjectId::TrackedObject(_)
    )
}
