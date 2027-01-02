//! Экран проверок. Окна у них нет, а показывать кадры кому-то надо: он отвечает за систему показа теми же шагами, что и `shell::native`.
use super::super::{EditorApp, Sights, Signs};
use egui::Context;
use gpu::FrameFate;

pub(in crate::app) struct StandScreen {
    watch: Sights<()>,
    /// Кадр, который сейчас рисуют, и чего из него ещё не видели. Один кадр egui бывает собирает дважды, а на экран уходит только последняя сборка: первая ничего не показала.
    drawing: Option<(u64, Signs)>,
    /// Что становится с каждым кадром. Иначе как «закончен» — окно рисует, а человек этого не видит.
    pub(in crate::app) fate: FrameFate,
    /// Говорит ли драйвер, что стало с кадром.
    pub(in crate::app) confirms: bool,
    /// Поверх имени программы что-то лежит: меню, подсказка, чужое окно редактора.
    pub(in crate::app) covers_the_name: bool,
}

impl Default for StandScreen {
    fn default() -> Self {
        Self {
            watch: Sights::default(),
            drawing: None,
            fate: FrameFate::Completed,
            confirms: true,
            covers_the_name: false,
        }
    }
}

impl EditorApp {
    pub(in crate::app) fn stand_gives_a_frame(&mut self, context: &Context) {
        let number = context.cumulative_frame_nr();
        if self
            .stand_screen
            .drawing
            .is_some_and(|(own, _)| own == number)
        {
            return;
        }
        let drawn = self
            .stand_screen
            .drawing
            .replace((number, Signs::default()));
        if let Some((_, unseen)) = drawn {
            self.stand_screen.watch.accepted((), unseen);
        }
        let (fate, reports) = (self.stand_screen.fate, self.frame_reports());
        let seen = self.stand_screen.watch.next_frame(|()| fate, reports);
        self.are_seen(seen);
    }

    pub(in crate::app) fn stand_takes_the_frame(&mut self, context: &Context) {
        if let Some(drawn) = self.state.drawn_program
            && self.stand_screen.covers_the_name
        {
            let above = egui::Area::new("stand_above".into()).order(egui::Order::Foreground);
            above.fixed_pos(drawn.plate.min).show(context, |ui| {
                let (_, place) = ui.allocate_space(drawn.plate.size());
                // Цвет любой, лишь бы сплошной: заливкой панелей из палитры имя закрыто целиком.
                let solid = ui.visuals().panel_fill;
                ui.painter().rect_filled(place, 0.0, solid);
            });
        }
        let unseen = self.unseen_signs(context);
        self.stand_screen.drawing = Some((context.cumulative_frame_nr(), unseen));
    }
}
