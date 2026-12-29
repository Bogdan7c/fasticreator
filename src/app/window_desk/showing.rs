//! Показать другое место — ветку, монтаж, вид, формат, таблицу — и вернуть человека туда, где он был.
use super::{super::EditorApp, named::Ground};
use crate::{
    app::window_controller::{NotShown, SeatGone},
    model::{
        difference::DocumentObject,
        ids::TableId,
        project::{Project, SequenceId},
    },
    session::{project::Asker, window::busy_with},
    state::{
        client_view::Seat,
        pointing::{Deed, FormerPlace, Note},
    },
    ui::variants::{MAIN, name_of, words::quote},
};
use kernel::reasons;
use operations::{fault_of_place, place_of};
use protocol::{
    ObjectId, Place, Refusal, RefusalCode,
    window::{WindowBusy, WindowShow},
};

impl EditorApp {
    /// Открывает место той же дорогой, что и щелчок человека, и подписывает, кто это сделал: вернуться можно одним щелчком.
    pub(super) fn show_wanted(&mut self, show: &WindowShow, by: &Asker) -> Result<(), Refusal> {
        let ground = self.ground_at(show.place.as_ref().unwrap_or(&by.place))?;
        let table = show.table.as_ref();
        let table = table.map(|name| self.table_named(&ground, name));
        let opened = FormerPlace {
            seat: ground.seat,
            table: table.transpose()?,
        };
        let before = self.whole_place();
        if opened == before {
            return Ok(());
        }
        self.go_to(opened)?;
        // Программа водит человека дальше и дальше, а вернуться он должен туда, где работал сам.
        let former = self.state.pointing.place_before(before).unwrap_or(before);
        self.state.pointing.retain(Note::is_pointing);
        if former == opened {
            // Привела обратно: возвращаться некуда.
            return Ok(());
        }
        let title = self.title_of_place(before, opened, &ground.document);
        self.state.pointing.add(Note {
            by: by.client,
            name: self.name_of_client(by.client),
            title,
            why: None,
            deed: Deed::Opened { opened, former },
        });
        Ok(())
    }

    /// Где человек сейчас, вместе с таблицей, если она открыта.
    pub(super) fn whole_place(&self) -> FormerPlace {
        FormerPlace {
            seat: self.controller.seat(),
            table: self.state.tables.open_table(),
        }
    }

    /// Место, каким его увидит окно. Есть ли оно, выясняют здесь, пока ничего ещё не сдвинулось.
    pub(super) fn ground_at(&self, place: &Place) -> Result<Ground, Refusal> {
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

    fn table_named(&self, ground: &Ground, name: &ObjectId) -> Result<TableId, Refusal> {
        match self.named(ground, name, "table")? {
            DocumentObject::Table(table) => Ok(table),
            _ => Err(super::named::wrong_kind(name).in_field("table")),
        }
    }

    /// Переходит на место функциями, которыми туда ходит рука.
    pub(super) fn go_to(&mut self, place: FormerPlace) -> Result<(), Refusal> {
        let FormerPlace { seat, table } = place;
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
        match table {
            Some(table) if self.state.tables.open_table() != Some(table) => self.open_table(table),
            Some(_) => {}
            None if self.state.tables.open_table().is_some() => self.close_table(),
            None => {}
        }
        Ok(())
    }

    /// Как зовут открытое: то, чем новое место отличается от прежнего.
    fn title_of_place(
        &self,
        before: FormerPlace,
        opened: FormerPlace,
        document: &Project,
    ) -> String {
        if let Some(table) = opened.table {
            let known = document.tables().get(table);
            return quote(known.map_or("a table", |table| table.name()));
        }
        let (was, now) = (before.seat, opened.seat);
        if was.variant != now.variant {
            let mut variants = self.controller.variants().iter();
            let own = variants.find(|own| own.id == now.variant);
            return format!("variant {}", quote(own.map_or(MAIN, name_of)));
        }
        let compound = match now.place.sequence {
            SequenceId::Compound(compound) => document.compound(compound),
            SequenceId::Root => None,
        };
        if was.place.sequence == now.place.sequence && was.place.look != now.place.look {
            let look = document.worn_look();
            let look = look.or_else(|| compound?.looks().first());
            return quote(look.map_or("the first look", |look| look.name()));
        }
        if was.place.sequence == now.place.sequence && was.place.format != now.place.format {
            let main = || document.settings().material_frame().aspect_label();
            let format = document.worn_format();
            return format!(
                "the {} format",
                format.map_or_else(main, |own| own.name().to_owned())
            );
        }
        compound.map_or_else(|| "the main timeline".to_owned(), |own| quote(own.name()))
    }
}
