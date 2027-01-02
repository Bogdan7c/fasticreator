//! Программа указывает человеку на что-то: окно это подсвечивает и подписывает, а выбирает и открывает сам человек, кнопкой Show.
use super::{
    super::{EditorApp, variant_reading::names_of, window_controller::SeatGone},
    named::{Ground, owner_among, wrong_kind},
};
use crate::{
    library::LibraryTab,
    model::{
        difference::DocumentObject,
        ids::ClipId,
        project::{Project, SequenceId, Track},
        time::{Time, TimeRange},
    },
    session::project::Asker,
    spoken::WordKey,
    state::{
        client_view::Seat,
        effect_choice::ChosenEffect,
        format_timecode_compact,
        key_desk::KeyframeSelection,
        player::TransportAction,
        pointing::{Note, NoteWish, Pointed},
        speech_selection::{SelectedWords, WordSpan},
        transcript::TranscriptStage,
    },
    ui::{
        inspector::{EffectListRequest, MaskRequest, PinRequest, TrackRequest},
        variants::{MAIN, name_of, words::quote},
    },
    workspace::PanelId,
};
use egui::Context;
use kernel::reasons;
use operations::{
    Names, fault_of_place, object_name, place_name, place_of, reasons as language,
    wire::{Around, Wire, keys::KnobRef, time::ClipMoment},
};
use protocol::{
    ObjectId, Place, Refusal, RefusalCode, Unit,
    window::{ChosenKey, FindControls, PointAt, PointTarget, TimeSpan},
};
use serde::Deserialize as _;

/// Длиннее подпись уже не подпись, а письмо: места ей в окне нет. Не настройка, а часть языка, как и сама просьба.
const LONGEST_WHY: usize = 200;
const WORDS_ARE_GONE: &str = "These words were cut or moved.";

impl EditorApp {
    pub(super) fn point_wanted(&mut self, point: &PointAt, by: &Asker) -> Result<(), Refusal> {
        let connector = self.door.connector_of(by.client);
        // Отключить коннектор могли, пока просьба ждала.
        let gone = || Refusal::new(RefusalCode::Forbidden).because(reasons::NOT_ADMITTED);
        let by_whom = connector.ok_or_else(gone)?;
        if point.place.is_none() {
            // Номера вещей в другой ветке те же, а вещи другие: просили не о том, что открыто теперь.
            self.check_place(by)?;
        }
        if point.at == PointTarget::Nothing {
            self.state.pointing.stop_pointing(&by_whom.id);
            return Ok(());
        }
        let why = why_told(point.why.as_deref())?;
        let ground = self.ground_at(point.place.as_ref().unwrap_or(&by.place))?;
        let what = self.pointed(&ground, &point.at)?;
        let title = self.title_of_pointed(&ground, &what);
        self.state.pointing.look_from(self.controller.seat());
        let number = self.state.pointing.next_number();
        self.state.pointing.add(Note {
            number,
            by: by_whom.id,
            name: by_whom.name,
            what,
            seat: ground.seat,
            title,
            why,
        });
        // Указали туда, где человек и так стоит: подпись не мелькнёт и на кадр.
        self.follow_pointing();
        Ok(())
    }

    /// Место, каким его увидит окно. Есть ли оно, выясняют сразу.
    fn ground_at(&self, place: &Place) -> Result<Ground, Refusal> {
        let no_variant = || {
            let refusal = Refusal::new(RefusalCode::NotFound).because(reasons::VARIANT_NOT_FOUND);
            refusal.in_field("place").with("variant", place.variant.0)
        };
        if !self.controller.has_variant(place.variant) {
            return Err(no_variant());
        }
        let wanted = place_of(place);
        let seat = Seat {
            variant: place.variant,
            place: wanted.map_err(|fault| Refusal::from(fault).in_field("place"))?,
        };
        let document = self.controller.read_from(seat).map_err(|gone| match gone {
            SeatGone::Variant => no_variant(),
            SeatGone::Place(gone) => Refusal::from(fault_of_place(gone)).in_field("place"),
        })?;
        Ok(Ground { seat, document })
    }

    fn pointed(&mut self, ground: &Ground, at: &PointTarget) -> Result<Pointed, Refusal> {
        Ok(match at {
            PointTarget::Object(name) => self.pointed_object(ground, name)?,
            PointTarget::Key(key) => Pointed::Key(self.key_named(ground, key)?),
            PointTarget::Words(span) => self.words_named(ground, span)?,
            PointTarget::Span(span) => {
                Pointed::Span(self.span_of(&ground.document, span, "at.span")?)
            }
            PointTarget::Control(wanted) => self.pointed_control(ground, wanted)?,
            PointTarget::Place => Pointed::Place,
            // Погасить уже погасили: сюда с этим не приходят.
            PointTarget::Nothing => return Err(Refusal::new(RefusalCode::Malformed)),
        })
    }

    fn pointed_object(&self, ground: &Ground, name: &ObjectId) -> Result<Pointed, Refusal> {
        const FIELD: &str = "at.object";
        if !can_be_pointed_at(name) {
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

    fn pointed_control(&self, ground: &Ground, wanted: &FindControls) -> Result<Pointed, Refusal> {
        const FIELD: &str = "at.control.object";
        let object = wanted.object.as_ref();
        let object = object
            .map(|name| self.named(ground, name, FIELD))
            .transpose()?;
        self.check_control(wanted)
            .map_err(|refusal| refusal.in_field("at.control.operation"))?;
        let clips = ground.document.tracks().iter().flat_map(Track::clips);
        Ok(Pointed::Control {
            wanted: wanted.clone(),
            object,
            owner: object.and_then(|object| owner_among(clips, object)),
        })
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
    fn hear_speech(&mut self) -> Result<(), Refusal> {
        self.read_transcript();
        if self.state.transcript.stage == TranscriptStage::Done {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::NotReady).because(reasons::SPEECH_NOT_HEARD))
    }

    /// Выбранные слова видно в расшифровке: она открывается, как её открыл бы человек.
    fn show_speech(&mut self) {
        if self.state.library.tab != LibraryTab::Subtitles {
            self.state.library.select_tab(LibraryTab::Subtitles);
        }
        self.workspace.show_panel(PanelId::Library);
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
            // Имя таблицы — слово из чужого файла: без кавычек оно слилось бы с подписью.
            Pointed::Object { object, .. } if what.table().is_some() => quote(&named(*object)),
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
            Pointed::Control { wanted, .. } => Self::title_of_control(wanted),
            Pointed::Place => self.title_of_place(ground),
        }
    }

    /// Чем это место отличается от того, где человек сейчас: только это и стоит назвать.
    fn title_of_place(&self, Ground { seat, document }: &Ground) -> String {
        let here = self.controller.seat();
        if here.variant != seat.variant {
            let mut variants = self.controller.variants().iter();
            let own = variants.find(|own| own.id == seat.variant);
            return format!("variant {}", quote(own.map_or(MAIN, name_of)));
        }
        let compound = match seat.place.sequence {
            SequenceId::Compound(compound) => document.compound(compound),
            SequenceId::Root => None,
        };
        let is_same_montage = here.sees_montage_of(*seat);
        if is_same_montage && here.place.look != seat.place.look {
            let look = document.worn_look();
            let look = look.or_else(|| compound?.looks().first());
            return quote(look.map_or("the first look", |look| look.name()));
        }
        if is_same_montage && here.place.format != seat.place.format {
            let main = || document.settings().material_frame().aspect_label();
            let format = document.worn_format();
            let name = format.map_or_else(main, |own| own.name().to_owned());
            return format!("the {name} format");
        }
        compound.map_or_else(|| "the main timeline".to_owned(), |own| quote(own.name()))
    }

    /// Раз в кадр: подсветка гаснет, когда коннектору закрыли вход, указывать больше не на что или человек пришёл туда сам.
    pub(in crate::app) fn follow_pointing(&mut self) {
        if self.state.pointing.is_empty() {
            return;
        }
        let here = self.controller.seat();
        let open = self.state.tables.open_table();
        let mut board = std::mem::take(&mut self.state.pointing);
        board.look_from(here);
        board.retain(|note| {
            let is_reached = match note.what.table() {
                Some(table) => note.seat.variant == here.variant && open == Some(table),
                None => note.what == Pointed::Place && note.seat == here && open.is_none(),
            };
            let document = self.controller.read_from(note.seat);
            !is_reached
                && self.door.lets_in(&note.by)
                && document.is_ok_and(|document| stands(&document, &note.what))
        });
        self.state.pointing = board;
    }

    /// Человек нажал на подпись. Дальше всё делает он, и дороги здесь те же, что у его щелчков.
    pub(in crate::app) fn follow_note_wish(&mut self, wish: NoteWish, context: &Context) {
        let Some(note) = self.state.pointing.shown().cloned() else {
            return;
        };
        if wish == NoteWish::Show {
            if !self.go_to(&note) {
                // Причину уже сказали, а подпись остаётся: закончив начатое, её нажмут ещё раз.
                return;
            }
            if let Pointed::Control {
                wanted,
                object,
                owner,
            } = &note.what
            {
                // О ком управление, того и выбирают: у невыбранного клипа в инспекторе ничего не стоит.
                if let Some(object) = *object {
                    self.state.select_nothing();
                    self.select_object(object, *owner);
                }
                return self.open_control(wanted, context);
            }
            self.select_pointed(&note.what);
        }
        self.state.pointing.close_shown();
    }

    /// Открывает место, где стоит указанное, и отвечает, вышло ли.
    fn go_to(&mut self, note: &Note) -> bool {
        let Seat { variant, place } = note.seat;
        if variant != self.controller.variant() && !self.show_variant(variant) {
            return false;
        }
        // Таблица стоит поверх любого монтажа: довольно её ветки.
        if note.what.table().is_some() {
            return true;
        }
        if place.sequence != self.controller.place().sequence {
            self.open_sequence(place.sequence);
        }
        // Вещь видна при любом виде и формате: менять их ради неё незачем.
        if note.what == Pointed::Place {
            let here = self.controller.place();
            if here.look != place.look {
                self.wear_look(place.look);
            }
            if here.format != place.format {
                self.wear_format(place.format);
            }
            return self.controller.seat() == note.seat;
        }
        self.controller.seat().sees_montage_of(note.seat)
    }

    fn select_pointed(&mut self, what: &Pointed) {
        if let Some(table) = what.table() {
            return self.open_table(table);
        }
        // Монтажа за таблицей не видно.
        if self.state.tables.open_table().is_some() {
            self.close_table();
        }
        // Показанное и есть последний выбор. Место выбрать нельзя, и того, что выбрали до него, Delete не касается.
        if *what == Pointed::Place {
            return self.state.forget_choice();
        }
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
                self.show_speech();
                // Пока подсветка ждала, слова могли вырезать.
                let is_heard = self.hear_speech().is_ok();
                let lines = &self.state.transcript.lines;
                if is_heard && SelectedWords::find(lines, *words).is_none() {
                    return self.state.notify(WORDS_ARE_GONE);
                }
                self.state.choose_words(*words);
                self.seek_to(Some(span.start()));
            }
            Pointed::Span(span) => {
                self.state.select_range(*span);
                self.seek_to(Some(span.start()));
            }
            Pointed::Control { .. } | Pointed::Place => {}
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
            DocumentObject::Zone { zone, .. } => self.state.choose_zone(clip, zone),
            DocumentObject::Force { force, .. } => self.state.choose_force(clip, force),
            DocumentObject::Tracked(object) => {
                self.follow_track_request(TrackRequest::Open(object));
            }
            _ => {}
        }
    }
}

/// Стоит ли ещё в монтаже то, на что указали. Время, слова и само место никуда не деваются.
fn stands(document: &Project, what: &Pointed) -> bool {
    match what {
        Pointed::Object { object, .. } => super::named::is_open(document, *object),
        Pointed::Key(key) => {
            let track = document.clip(key.clip);
            let track = track.and_then(|clip| clip.keyframe_track(key.parameter));
            track.is_some_and(|track| track.key_at(key.at).is_some())
        }
        Pointed::Control { object, .. } => {
            object.is_none_or(|object| super::named::is_open(document, object))
        }
        Pointed::Words(..) | Pointed::Span(_) | Pointed::Place => true,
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

/// Видно ли такое в окне: на дорожках, на линейке или вместо них.
const fn can_be_pointed_at(name: &ObjectId) -> bool {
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
            | ObjectId::Table(_)
    )
}
