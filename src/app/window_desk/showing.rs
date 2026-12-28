//! Показать место и открыть в нём предмет.
use super::{
    super::{
        EditorApp,
        edit_operations::OutOfSight,
        window_controller::{NotShown, SeatGone},
    },
    named::{Ground, owner_among},
};
use crate::{
    model::{
        copies::ZoneNumber,
        difference::DocumentObject,
        ids::{ClipId, EffectId, MaskId, ObjectId as TrackedId, TableId},
        pins::PinNumber,
        project::SequenceId,
        simulation::ForceNumber,
        time::Time,
    },
    session::window::busy_with,
    state::{client_view::Seat, effect_choice::ChosenEffect},
    ui::inspector::{EffectListRequest, MaskRequest, PinRequest, TrackRequest},
};
use kernel::reasons;
use operations::{fault_of_place, place_of, reasons as language};
use protocol::{
    ClientId, Place, Refusal, RefusalCode,
    window::{ShowInside, WindowBusy, WindowShow},
};

/// Что открыть, когда место уже показано.
enum Inside {
    Nothing,
    Effect(ClipId, EffectId),
    Mask(ClipId, MaskId),
    Pin(ClipId, PinNumber),
    Zone(ClipId, ZoneNumber),
    Force(ClipId, ForceNumber),
    Tracked(TrackedId),
    Table(TableId),
    /// Клип-графика: внутрь входят через него, как двойным щелчком.
    Compound(ClipId),
}

impl EditorApp {
    pub(super) fn show_wanted(&mut self, show: &WindowShow, by: ClientId) -> Result<(), Refusal> {
        let ground = match &show.place {
            Some(place) => self.ground_at(place)?,
            None => self.open_ground(),
        };
        let inside = show.inside.as_ref();
        let inside = inside.map(|inside| self.inside_of(&ground, inside));
        let inside = inside.transpose()?;
        self.with_the_hand_kept(by, |app| {
            app.go_to_seat(ground.seat)?;
            if let Some(inside) = inside {
                app.open_inside(inside);
            }
            Ok(())
        })
    }

    /// Место, каким его увидит окно. Есть ли оно, выясняют здесь, пока ничего ещё не сдвинулось.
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

    fn inside_of(&self, ground: &Ground, inside: &ShowInside) -> Result<Inside, Refusal> {
        const FIELD: &str = "inside.object";
        let name = match inside {
            ShowInside::Object(name) => name,
            ShowInside::Nothing => return Ok(Inside::Nothing),
        };
        let object = self.named(ground, name, FIELD)?;
        let clips = ground.document.tracks().iter();
        let clips = clips.flat_map(|track| track.clips());
        let owner = owner_among(clips, object);
        Ok(match (object, owner) {
            (DocumentObject::Table(table), _) => Inside::Table(table),
            (DocumentObject::Tracked(object), _) => Inside::Tracked(object),
            (DocumentObject::Effect(effect), Some(clip)) => Inside::Effect(clip, effect),
            (DocumentObject::Mask(mask), Some(clip)) => Inside::Mask(clip, mask),
            (DocumentObject::Zone { zone, .. }, Some(clip)) => Inside::Zone(clip, zone),
            (DocumentObject::Force { force, .. }, Some(clip)) => Inside::Force(clip, force),
            (DocumentObject::Pin { pin, .. }, Some(clip)) => {
                // Прикалывать вслепую нельзя: место выбирают по картинке.
                let playhead = self.playhead_at(ground.seat);
                if let Some(why) = OutOfSight::of(&ground.document, clip, playhead) {
                    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
                    let refusal = refusal.because(reasons::WINDOW_CLIP_OUT_OF_SIGHT);
                    return Err(refusal.about(name.clone()).with("why", why.name()));
                }
                Inside::Pin(clip, pin)
            }
            (DocumentObject::Clip(_), Some(clip)) => {
                let opened = ground.document.clip(clip);
                if opened.is_none_or(|clip| clip.compound().is_none()) {
                    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
                    let refusal = refusal.because(language::CLIP_NOT_COMPOUND);
                    return Err(refusal.about(name.clone()).in_field(FIELD));
                }
                Inside::Compound(clip)
            }
            _ => {
                let refusal = Refusal::new(RefusalCode::NotAllowedHere);
                let refusal = refusal.because(reasons::WINDOW_CANNOT_OPEN);
                return Err(refusal.about(name.clone()).in_field(FIELD));
            }
        })
    }

    /// Где окажется плейхед, когда окно туда перейдёт: у каждого монтажа окно помнит своё место.
    fn playhead_at(&self, seat: Seat) -> Time {
        if self.controller.place().sequence == seat.place.sequence {
            return self.state.player.playhead();
        }
        let known = self.controller.view().trail().place(seat.place.sequence);
        known.map_or(Time::ZERO, |known| known.playhead)
    }

    fn go_to_seat(&mut self, seat: Seat) -> Result<(), Refusal> {
        if seat.variant != self.controller.variant() {
            self.try_show_variant(seat.variant)
                .map_err(|why| match why {
                    NotShown::GestureOpen => busy_with(WindowBusy::Gesture),
                    NotShown::Refused(refusal) => *refusal,
                })?;
        }
        if seat.place.sequence != self.controller.place().sequence {
            match seat.place.sequence {
                SequenceId::Root => self.open_sequence(SequenceId::Root),
                SequenceId::Compound(compound) => self.open_library_compound(compound),
            }
        }
        let here = self.controller.place();
        if here.look != seat.place.look {
            self.wear_look(seat.place.look);
        }
        if here.format != seat.place.format {
            self.wear_format(seat.place.format);
        }
        Ok(())
    }

    fn open_inside(&mut self, inside: Inside) {
        match inside {
            Inside::Nothing => {
                self.state.mask_tool.close();
                self.state.pin_tool.close();
                self.state.track_tool.close_object();
                if self.state.tables.open_table().is_some() {
                    self.close_table();
                }
            }
            Inside::Effect(clip, effect) => {
                self.look_into(clip);
                let effect = ChosenEffect::Placed(effect);
                self.follow_effect_list(EffectListRequest::Choose { clip, effect });
            }
            Inside::Mask(clip, mask) => {
                self.look_into(clip);
                self.follow_mask_request(MaskRequest::Open(mask));
            }
            Inside::Pin(clip, pin) => {
                self.look_into(clip);
                let pin = Some(pin);
                self.follow_pin_request(PinRequest::Choose { clip, pin });
            }
            Inside::Zone(clip, zone) => {
                self.look_into(clip);
                self.state.zones.choose(clip, zone);
            }
            Inside::Force(clip, force) => {
                self.look_into(clip);
                self.state.particles.choose(clip, force);
            }
            Inside::Tracked(object) => self.follow_track_request(TrackRequest::Open(object)),
            Inside::Table(table) => self.open_table(table),
            Inside::Compound(clip) => self.open_compound_clip(clip),
        }
    }

    /// Свойства показывают у выбранного клипа. Уже показанный не трогают: вместе с картинкой мог быть выбран и её звук.
    fn look_into(&mut self, clip: ClipId) {
        let selected = self.state.selection().clips();
        let subject = self.controller.document().sole_subject(selected);
        if subject.is_none_or(|subject| subject.id() != clip) {
            self.state.select_clip(clip);
        }
    }
}
