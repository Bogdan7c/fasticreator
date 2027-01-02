//! Второе окно той же программы.
use super::*;

/// Окно, за которым сейчас не сидят, и всё, что о нём помнят.
pub(super) struct Seat {
    pub app: EditorApp,
    neighbour: (Session, Link),
    context: Context,
    pub open: Work,
    turn: ProjectTurn,
    aimed: Option<PathBuf>,
    is_saving_everything: bool,
    pub line: Line,
    pub copies: CopiesDisk,
    places: SafePlaces,
    late: Vec<Late>,
    written: Option<FilePrint>,
}

impl Seat {
    /// Сменился ли здесь проект с тех пор, как за окном сидели.
    pub fn has_parted(&self) -> bool {
        self.turn != self.app.controller.project_turn()
    }
}

/// Человек пересаживается. Второго окна ещё нет — открывает его, а работу первого, оставшуюся несохранённой, ему при этом не предлагают: она жива.
pub(super) fn changes_the_window(life: &mut Life) {
    // Дожидается того, что здесь открывают: иначе о копии, которую уже читают, пришлось бы помнить отдельно.
    match life.disk.now().is_held {
        false => life.app.wait_for_opening(),
        // Диск под файлом держат, а с ним и взгляд в этот файл: его не дождаться. Читают проекты мимо этого диска.
        true => life
            .app
            .pump_until("проект прочитали", |app| app.save.opening().is_none()),
    }
    life.check();
    if life.other.is_none() {
        let (copies, places) = CopiesDisk::under(&life.folder, life.has_more_places, &life.clock);
        let recent = recent(life.remembers_recent);
        let mut app = window(
            &life.folder,
            (&copies, &places),
            (&life.disk, recent),
            &life.hand,
        );
        let blank = Seat {
            neighbour: neighbour_within(&mut app, &[life.folder.path()]),
            context: Context::default(),
            open: open_in(&app),
            turn: app.controller.project_turn(),
            app,
            aimed: None,
            is_saving_everything: false,
            line: life.line,
            copies,
            places,
            late: Vec::new(),
            written: None,
        };
        life.other = Some(Box::new(blank));
        life.swap_seats();
        life.told.push("  окно второе".to_owned());
        life.launches();
        return;
    }
    life.swap_seats();
}

impl Life {
    fn swap_seats(&mut self) {
        let Some(other) = &mut self.other else {
            return;
        };
        std::mem::swap(&mut self.app, &mut other.app);
        std::mem::swap(&mut self.neighbour, &mut other.neighbour);
        std::mem::swap(&mut self.context, &mut other.context);
        std::mem::swap(&mut self.open, &mut other.open);
        std::mem::swap(&mut self.turn, &mut other.turn);
        std::mem::swap(&mut self.aimed, &mut other.aimed);
        let is_saving = &mut self.is_saving_everything;
        std::mem::swap(is_saving, &mut other.is_saving_everything);
        std::mem::swap(&mut self.line, &mut other.line);
        std::mem::swap(&mut self.copies, &mut other.copies);
        std::mem::swap(&mut self.places, &mut other.places);
        std::mem::swap(&mut self.late, &mut other.late);
        std::mem::swap(&mut self.written, &mut other.written);
    }
}
