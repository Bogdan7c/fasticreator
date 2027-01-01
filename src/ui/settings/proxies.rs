//! Лёгкие копии тяжёлых файлов: кому они нужны, какого размера и чем записаны.
use super::{
    SettingsAction, SettingsView,
    render_cache::{good_for, name},
    rows::{hint, number, row, switch, wide},
};
use crate::preferences::touched::Touched;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    engine::format_trials::Verdict,
    state::settings_window::RecipeCheck,
    theme::fonts,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        segmented::segmented,
    },
    workspace::{ProxyChoice, ProxyMeasure, ProxySettings, ProxySize},
};
use egui::{ComboBox, Id, PopupCloseBehavior, ScrollArea, TextEdit, Ui, WidgetInfo, WidgetType};
use media_engine::films::{
    FilmCoder, FilmFormat, FilmQuality, FilmRecipe, FilmTrial, ProcessorCoder, processor_coders,
    usual_options,
};

const COMBO_WIDTH: f32 = 270.0;
const RESOLUTION_WIDTH: f32 = 130.0;
const CODER_LIST_WIDTH: f32 = 420.0;
const CODER_LIST_HEIGHT: f32 = 260.0;
/// Кадров в минуте пробной съёмки.
const FRAMES_IN_MINUTE: u64 = 30 * 60;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let current = &view.settings.proxies;
    let mut wanted = current.clone();
    ui.colored_label(
        config.theme.text_secondary,
        "Light copies of files this computer struggles with. They are used only while you edit.",
    );
    ui.add_space(6.0);
    if switch(ui, config, "Use proxies", wanted.in_use) {
        wanted.in_use = !wanted.in_use;
    }
    hint(
        ui,
        config,
        "Export and the Original button always read the original files.",
    );
    if wanted.in_use {
        which(ui, config, &mut wanted);
        size(ui, config, &mut wanted);
        format(ui, config, view, &mut wanted, actions);
    }
    paused_frame(ui, config, &mut wanted);
    let touched = Touched::between(current.clone(), wanted);
    actions.extend(touched.map(SettingsAction::SetProxies));
}

/// Каким файлам делать копии.
fn which(ui: &mut Ui, config: &AppConfig, wanted: &mut ProxySettings) {
    row(ui, config, "Make for", |knob| {
        wide(knob, 300.0, |knob| {
            let choices = [
                (ProxyChoice::Smart, "Heavy files"),
                (ProxyChoice::Everything, "All files"),
                (ProxyChoice::ByHand, "By hand"),
            ];
            segmented(knob, &choices, &mut wanted.files, config);
        });
    });
    let about = match wanted.files {
        ProxyChoice::Smart => "Every file in the montage is measured once on this computer.",
        ProxyChoice::Everything => "Takes the most disk space.",
        ProxyChoice::ByHand => "Right-click a file in the library and choose Proxy, Always.",
    };
    hint(ui, config, about);
    if wanted.files == ProxyChoice::Smart {
        const LABEL: &str = "Count as heavy";
        row(ui, config, LABEL, |knob| {
            knob.colored_label(config.theme.text_secondary, "above");
            let shares = ProxySettings::HEAVY_PERCENTS;
            number(knob, config, LABEL, " %", shares, &mut wanted.heavy_percent);
            knob.colored_label(config.theme.text_secondary, "of the time a frame has");
        });
        hint(
            ui,
            config,
            "Files seen at the same moment are counted together, and the heaviest get proxies first.",
        );
    }
}

/// Привычные разрешения по длинной стороне. Любое другое набирают в поле рядом.
const RESOLUTIONS: [(u32, &str); 8] = [
    (640, "640 × 360"),
    (854, "854 × 480"),
    (960, "960 × 540"),
    (1280, "1280 × 720"),
    (1920, "1920 × 1080"),
    (2560, "2560 × 1440"),
    (3840, "3840 × 2160"),
    (7680, "7680 × 4320"),
];

fn size(ui: &mut Ui, config: &AppConfig, wanted: &mut ProxySettings) {
    row(ui, config, "Size", |knob| {
        wide(knob, 300.0, |knob| {
            let choices = [
                (ProxySize::Share, "Part of original"),
                (ProxySize::Resolution, "Resolution"),
            ];
            segmented(knob, &choices, &mut wanted.size, config);
        });
    });
    let sides = ProxySettings::LONG_SIDES;
    match wanted.size {
        ProxySize::Share => {
            row(ui, config, "Part", |knob| {
                wide(knob, 300.0, |knob| {
                    let choices = [(1, "Full"), (2, "1/2"), (4, "1/4"), (8, "1/8")];
                    segmented(knob, &choices, &mut wanted.divisor, config);
                });
            });
            const LABEL: &str = "Never smaller than";
            row(ui, config, LABEL, |knob| {
                number(knob, config, LABEL, " px", sides, &mut wanted.least_side);
                knob.colored_label(config.theme.text_secondary, "on the long side");
            });
        }
        ProxySize::Resolution => {
            const LABEL: &str = "Long side";
            row(ui, config, "Resolution", |knob| {
                let known = RESOLUTIONS
                    .iter()
                    .find(|(side, _)| *side == wanted.long_side);
                ComboBox::from_id_salt("settings_proxy_resolution")
                    .selected_text(known.map_or("Custom", |(_, name)| name))
                    .width(RESOLUTION_WIDTH)
                    .show_ui(knob, |menu| {
                        for (side, name) in RESOLUTIONS {
                            menu.selectable_value(&mut wanted.long_side, side, name);
                        }
                    });
                number(knob, config, LABEL, " px", sides, &mut wanted.long_side);
                knob.colored_label(config.theme.text_secondary, "long side");
            });
        }
    }
    hint(
        ui,
        config,
        "The frame shape stays the same, and small files are never enlarged. Used for new proxies.",
    );
}

/// Кто пишет копии.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Writer {
    Auto,
    Card,
    Processor,
}

fn format(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    wanted: &mut ProxySettings,
    actions: &mut Vec<SettingsAction>,
) {
    ui.add_space(4.0);
    ui.label(fonts::strong("Format", 13.5, config.theme.text_primary));
    ui.add_space(4.0);
    let current = match &wanted.coder {
        None => Writer::Auto,
        Some(FilmCoder::Card(_)) => Writer::Card,
        Some(FilmCoder::Processor(_)) => Writer::Processor,
    };
    let mut writer = current;
    row(ui, config, "Written by", |knob| {
        wide(knob, 350.0, |knob| {
            let choices = [
                (Writer::Auto, "Auto"),
                (Writer::Card, "Video card"),
                (Writer::Processor, "FFmpeg encoder"),
            ];
            segmented(knob, &choices, &mut writer, config);
        });
    });
    if writer != current {
        match writer {
            Writer::Auto => wanted.coder = None,
            Writer::Card => wanted.coder = Some(FilmCoder::Card(view.formats.best())),
            Writer::Processor => choose_processor(wanted, FIRST_PROCESSOR_CODER),
        }
    }
    match wanted.coder.clone() {
        None => hint(ui, config, good_for(view.formats.best())),
        Some(FilmCoder::Card(format)) => card_format(ui, config, view, wanted, format),
        Some(FilmCoder::Processor(coder)) => {
            processor_format(ui, config, wanted, &coder);
        }
    }
    space(ui, config, view, wanted);
    check(ui, config, view, actions);
}

/// DNxHR: монтажный кодек, который читают все редакторы и быстро разбирает процессор.
const FIRST_PROCESSOR_CODER: &str = "dnxhd";

/// Монтажные кодеки идут в списке первыми. На выбор это не влияет: ниже есть все остальные.
const USUAL_CODERS: [&str; 7] = [
    FIRST_PROCESSOR_CODER,
    "prores_ks",
    "cfhd",
    "mjpeg",
    "libx264",
    "libx265",
    "ffv1",
];

fn choose_processor(wanted: &mut ProxySettings, name: &str) {
    wanted.coder = Some(FilmCoder::Processor(name.to_owned()));
    wanted.options = usual_options(name).to_owned();
}

fn card_format(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    wanted: &mut ProxySettings,
    current: FilmFormat,
) {
    let mut chosen = current;
    row(ui, config, "Codec", |knob| {
        ComboBox::from_id_salt("settings_proxy_format")
            .selected_text(name(chosen))
            .width(COMBO_WIDTH)
            .show_ui(knob, |menu| {
                for format in FilmFormat::ALL {
                    // Чего видеокарта не умеет, того в списке нет.
                    if view.formats.of(format) != Some(Verdict::Fails) {
                        menu.selectable_value(&mut chosen, format, name(format));
                    }
                }
            });
    });
    if chosen != current {
        wanted.coder = Some(FilmCoder::Card(chosen));
    }
    hint(ui, config, good_for(chosen));
}

fn processor_format(ui: &mut Ui, config: &AppConfig, wanted: &mut ProxySettings, current: &str) {
    let coders = processor_coders();
    let about = coders.iter().find(|coder| coder.name == current);
    row(ui, config, "Encoder", |knob| {
        ComboBox::from_id_salt("settings_proxy_coder")
            .selected_text(current)
            .width(COMBO_WIDTH)
            .height(CODER_LIST_HEIGHT + 60.0)
            // Щелчок по полю поиска список не закрывает.
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(knob, |menu| {
                if let Some(name) = coder_list(menu, coders, current) {
                    choose_processor(wanted, name);
                }
            });
    });
    let about = about.map_or("This encoder is not in the installed FFmpeg.", |coder| {
        coder.about.as_str()
    });
    hint(
        ui,
        config,
        &format!("{about}. Written by the processor, which is slower."),
    );
    deed::leading(ui, deed::OWNER_ONLY, |ui| {
        row(ui, config, "Encoder options", |knob| {
            let field = TextEdit::singleline(&mut wanted.options)
                .hint_text("profile=dnxhr_lb:pix_fmt=yuv422p")
                .desired_width(COMBO_WIDTH);
            knob.add(field);
        })
    });
    hint(
        ui,
        config,
        "The same names FFmpeg uses: name=value, separated by colons.",
    );
}

/// Список кодеров с поиском. Отдаёт выбранный.
fn coder_list<'coders>(
    ui: &mut Ui,
    coders: &'coders [ProcessorCoder],
    current: &str,
) -> Option<&'coders str> {
    ui.set_min_width(CODER_LIST_WIDTH);
    let id = Id::new("settings_proxy_coder_search");
    let mut search = ui
        .data(|kept| kept.get_temp::<String>(id))
        .unwrap_or_default();
    let field = ui.add(
        TextEdit::singleline(&mut search)
            .hint_text("Search encoders")
            .desired_width(f32::INFINITY),
    );
    field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Search encoders"));
    let wanted = search.to_lowercase();
    ui.data_mut(|kept| kept.insert_temp(id, search));
    let mut chosen = None;
    ScrollArea::vertical()
        .max_height(CODER_LIST_HEIGHT)
        .show(ui, |list| {
            let fits = |coder: &&ProcessorCoder| {
                coder.name.contains(&wanted) || coder.about.to_lowercase().contains(&wanted)
            };
            // Сначала то, чем копии пишут чаще всего.
            let usual = USUAL_CODERS.iter();
            let usual = usual.filter_map(|name| coders.iter().find(|coder| coder.name == *name));
            let rest = coders.iter();
            let rest = rest.filter(|coder| !USUAL_CODERS.contains(&coder.name.as_str()));
            for coder in usual.chain(rest).filter(fits) {
                let label = format!("{} — {}", coder.name, coder.about);
                if list
                    .selectable_label(coder.name == current, label)
                    .clicked()
                {
                    chosen = Some(coder.name.as_str());
                    list.close();
                }
            }
        });
    chosen
}

/// Сколько места отдать картинке и как часто ставить опорные кадры.
fn space(ui: &mut Ui, config: &AppConfig, view: &SettingsView<'_>, wanted: &mut ProxySettings) {
    let fixed = match wanted.recipe(view.formats).coder {
        FilmCoder::Card(format) if !format.takes_bit_rate() => Some(format),
        _ => None,
    };
    if fixed.is_none() {
        row(ui, config, "Space is set by", |knob| {
            wide(knob, 200.0, |knob| {
                let choices = [
                    (ProxyMeasure::Quality, "Quality"),
                    (ProxyMeasure::BitRate, "Bitrate"),
                ];
                segmented(knob, &choices, &mut wanted.measure, config);
            });
        });
    }
    let by_quality = fixed.is_some() || wanted.measure == ProxyMeasure::Quality;
    if by_quality && fixed.is_none_or(FilmFormat::has_quality) {
        row(ui, config, "Quality", |knob| {
            wide(knob, 270.0, |knob| {
                let choices = [
                    (FilmQuality::Compact, "Compact"),
                    (FilmQuality::Balanced, "Balanced"),
                    (FilmQuality::High, "High"),
                ];
                segmented(knob, &choices, &mut wanted.quality, config);
            });
        });
    }
    if !by_quality {
        const LABEL: &str = "Bitrate";
        row(ui, config, LABEL, |knob| {
            let rates = FilmRecipe::MEGABITS;
            number(knob, config, LABEL, " Mbps", rates, &mut wanted.megabits);
        });
    }
    if fixed.is_none() {
        const LABEL: &str = "Key frame every";
        row(ui, config, LABEL, |knob| {
            number(
                knob,
                config,
                LABEL,
                "",
                FilmRecipe::KEYS,
                &mut wanted.key_every,
            );
            knob.colored_label(config.theme.text_secondary, "frames");
        });
        hint(
            ui,
            config,
            "1 makes every jump instant. Larger numbers save space but jumps get slower.",
        );
    }
}

/// Кнопка, которая пробует запись на этом компьютере.
fn check(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let check = view.check.as_ref();
    let is_busy = matches!(check, Some(RecipeCheck::Waiting | RecipeCheck::Working));
    row(ui, config, "Try it", |knob| {
        let availability = if is_busy {
            Availability::disabled("Already trying")
        } else {
            Availability::enabled()
        };
        let look = ButtonLook::Raised;
        let button = labelled_button(
            knob,
            None,
            "Check on this computer",
            look,
            availability,
            config,
        );
        if button.leads_to(&["proxy.try"]).clicked() {
            actions.push(SettingsAction::TryProxyFormat);
        }
    });
    let text = match check {
        None => "Writes and reads a short test film.".to_owned(),
        Some(RecipeCheck::Waiting) => "Waiting for the video card…".to_owned(),
        Some(RecipeCheck::Working) => "Trying…".to_owned(),
        Some(RecipeCheck::Works(trial)) => numbers(*trial),
        Some(RecipeCheck::Fails(reason)) => format!("Does not work: {reason}"),
        Some(RecipeCheck::Unfinished(reason)) => reason.clone(),
    };
    hint(ui, config, &text);
}

fn numbers(trial: FilmTrial) -> String {
    let milliseconds = |time: std::time::Duration| time.as_secs_f64() * 1000.0;
    format!(
        "Works. Read {:.1} ms, write {:.1} ms a frame. 1 min of 1080p: {:.2} GB.",
        milliseconds(trial.read),
        milliseconds(trial.write),
        (trial.frame_bytes * FRAMES_IN_MINUTE) as f64 / 1e9,
    )
}

/// Чем становится кадр, когда проигрывание остановлено.
fn paused_frame(ui: &mut Ui, config: &AppConfig, wanted: &mut ProxySettings) {
    ui.add_space(4.0);
    ui.label(fonts::strong(
        "Paused frame",
        13.5,
        config.theme.text_primary,
    ));
    ui.add_space(4.0);
    const LABEL: &str = "Sharpen on pause";
    if switch(ui, config, LABEL, wanted.sharpen_stills) {
        wanted.sharpen_stills = !wanted.sharpen_stills;
    }
    hint(
        ui,
        config,
        "The paused frame is drawn again from the original files, in full detail.",
    );
    if wanted.sharpen_stills {
        const LABEL: &str = "After";
        row(ui, config, LABEL, |knob| {
            let waits = ProxySettings::SHARPEN_AFTER_MS;
            number(
                knob,
                config,
                LABEL,
                " ms",
                waits,
                &mut wanted.sharpen_after_ms,
            );
            knob.colored_label(config.theme.text_secondary, "without moving the playhead");
        });
    }
}
