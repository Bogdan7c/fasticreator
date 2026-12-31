//! Двойной и тройной щелчок с местом и кнопкой каждого. egui 0.36.2 (`input_state`) для тройного сверяет время позапрошлого щелчка, а место — только прошлого: щелчок в А
//! и двойной в Б за 0,6 с он считает тройным в Б, и двойного там никто не видит. Кнопку он не сверяет вовсе. Поэтому спрашивают здесь, а не у egui: прямой вызов не
//! пропускает проверка архитектуры (`tests/architecture/bypass.rs`).
//!
//! Счёт лежит поверх egui и строже его: что щелчок был и сколько длилась пауза, решают его же меры, а двойного, которого не видит egui, здесь не бывает.
use egui::{Context, Event, InputState, Plugin, PointerButton, Pos2, Response, Ui};

/// Вопросы об ответе области вместо одноимённых у egui.
pub trait Clicks {
    /// Второй щелчок подряд левой кнопкой по тому же месту.
    fn was_double_clicked(&self) -> bool;

    /// То же для названной кнопки.
    fn was_double_clicked_by(&self, button: PointerButton) -> bool;

    /// Третий щелчок подряд левой кнопкой по тому же месту.
    fn was_triple_clicked(&self) -> bool;
}

impl Clicks for Response {
    fn was_double_clicked(&self) -> bool {
        self.was_double_clicked_by(PointerButton::Primary)
    }

    fn was_double_clicked_by(&self, button: PointerButton) -> bool {
        self.clicked_by(button) && is_double_click(&self.ctx, button)
    }

    fn was_triple_clicked(&self) -> bool {
        let button = PointerButton::Primary;
        self.clicked_by(button) && came(&self.ctx, button, Streak::Triple)
    }
}

/// Пришёл ли в этом кадре двойной щелчок, где бы он ни был. Для полотен, которые сами разбирают, по чему щёлкнули.
pub fn is_double_click(context: &Context, button: PointerButton) -> bool {
    came(context, button, Streak::Double)
}

/// Начинает считать щелчки окна. Второй раз на том же окне ничего не делает.
pub fn install(context: &Context) {
    if context.with_plugin(|_: &mut ClickCount| ()).is_none() {
        context.add_plugin(ClickCount::default());
    }
}

/// Которым по счёту вышел щелчок.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Streak {
    Single,
    Double,
    Triple,
}

fn came(context: &Context, button: PointerButton, wanted: Streak) -> bool {
    let (is_double, is_triple) = context.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.button_double_clicked(button),
            pointer.button_triple_clicked(button),
        )
    });
    let counted = context.with_plugin(|own: &mut ClickCount| own.now.contains(&(button, wanted)));
    match counted {
        // egui остаётся верхней границей: протяжка, отпущенная в одном кадре со щелчком, в его счёт не входит.
        Some(counted) => counted && (is_double || is_triple),
        // Счёт ставит окно. Отдельный виджет на голом egui, без окна, отвечает по его мерке.
        None => match wanted {
            Streak::Single => false,
            Streak::Double => is_double,
            Streak::Triple => is_triple,
        },
    }
}

#[derive(Clone, Copy)]
struct Click {
    button: PointerButton,
    pos: Pos2,
    time: f64,
}

#[derive(Default)]
struct ClickCount {
    /// Прошлый щелчок и позапрошлый.
    earlier: [Option<Click>; 2],
    /// Что вышло из щелчков этого прохода.
    now: Vec<(PointerButton, Streak)>,
}

impl Plugin for ClickCount {
    fn debug_name(&self) -> &'static str {
        "click_count"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let (reach, delay) = ui.ctx().options(|options| {
            let input = &options.input_options;
            (input.max_click_dist, input.max_double_click_delay)
        });
        self.now.clear();
        for click in ui.input(clicks_of) {
            let streak = self.count(click, reach, delay);
            self.now.push((click.button, streak));
        }
    }
}

impl ClickCount {
    /// Меры те же, что у egui: для двойного пауза после прошлого, для тройного — две паузы после позапрошлого. Место и кнопку сверяют у каждого.
    fn count(&mut self, click: Click, reach: f32, delay: f64) -> Streak {
        let joins = |earlier: Option<Click>, pause: f64| {
            earlier.is_some_and(|earlier| {
                earlier.button == click.button
                    && earlier.pos.distance(click.pos) < reach
                    && click.time - earlier.time < pause
            })
        };
        let [last, before] = self.earlier;
        let streak = if joins(last, delay * 2.0) && joins(before, delay * 2.0) {
            Streak::Triple
        } else if joins(last, delay) {
            Streak::Double
        } else {
            Streak::Single
        };
        self.earlier = [Some(click), last];
        streak
    }
}

/// Отпускания этого кадра, которые egui признал щелчками, по порядку. Щелчки в разных местах одним кадром сюда не приходят: их разносит по кадрам очередь ввода.
fn clicks_of(input: &InputState) -> Vec<Click> {
    let releases = input.raw.events.iter().filter_map(|event| match event {
        Event::PointerButton {
            pos,
            button,
            pressed: false,
            ..
        } => Some(Click {
            button: *button,
            pos: *pos,
            time: input.time,
        }),
        _ => None,
    });
    let clicks = releases.filter(|click| input.pointer.button_clicked(click.button));
    clicks.collect()
}
