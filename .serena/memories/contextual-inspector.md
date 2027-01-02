# Контекстный инспектор (шаг 15)

## Владение и поток данных
- `src/ui/inspector.rs` — тонкий entry point: каждый кадр строит `InspectorSelection` из read-only `&Project` и `ClipSelection`, затем вызывает секции.
- `src/ui/inspector/selection_view.rs` — immutable view выбранных клипов. Он хранит устойчивые `ClipId`, вычисляет пересечение `SelectionCapabilities`, возвращает `PropertyValue::{Single, Mixed}` и строит команды, не позволяя UI читать/менять поля модели напрямую.
- `src/ui/inspector/sections.rs` — только представление и `Vec<EditorAction>`. Transform, crop, opacity, audio, text, speed и reset отделены как секции. Все UI-изменения идут через `EditorAction` → `EditorController`.

## Инварианты
- Capability — пересечение, не объединение: audio selection не видит video/visual properties; mixed-type multi-selection получает лишь общее (например, speed).
- `Mixed` никогда не подменяется значением primary clip. Command создаётся только в ответ на явную правку; multi-edit — один staged `EditorCommand::Group`, поэтому atomic и одна Undo.
- Inspector вложен в `ui.push_id(("inspector-selection", selection.scope_key()))`, где key содержит все выбранные ClipId в порядке selection. Черновик/focus предыдущего объекта не может примениться после смены selection.
- `InspectorSelection` знает playhead: значения читаются через `evaluated_style_at`, а `change_style` идёт через `editor::style_edit::commands_for_look` — анимированное свойство получает ключ на курсоре, остальные меняются в `ClipStyle`. Тем же правилом пользуются canvas и кнопка поворота.
- `reset_style(parameters, …)` сбрасывает свойства вместе с их ключами (`commands_for_reset`). `change_style` меняет только намеренно выбранное поле. Локальный `Reset Position & Size` затрагивает только scale/position/rotation; speed, volume, crop и opacity сохраняются. Глобальный reset имеет отдельную кнопку «Reset all clip properties».
- Clip volume — свойство `ClipStyle`; это не monitoring volume. Speed — `Clip::speed`.
- Stabilization/denoise/auto reframe/animation не имеют executor: UI показывает unavailable, не рабочие toggle.
- Text имеет свою document boundary: `Project::set_clip_text(ClipId, String)` требует text content и unlocked track, возвращает typed `ClipOpError::TextContentExpected` для media. Поле текста многострочное и живое: каждая буква — команда, `EditorAction::FinishTyping` на потере фокуса закрывает запись истории, `Escape` возвращает исходный текст. Подпись титра — `Clip::title()`. Путь команды: `EditorCommand::SetClipText` → `DocumentChange::ClipTextChanged`.

## Проверки
- Acceptance и ограничения: `docs/ui-readiness.md` §5.19 и №55–58.
- `src/app/inspector_tests.rs`: real headless frames для mixed group+Undo, visible canvas transform after inspector edit, stale draft on selection switch, locked track, local reset and text save/Undo.
- `crates/document/src/model/project/tests.rs`, `crates/document/src/editor/tests/mod.rs`, `crates/document/src/project_file/tests/round_trip.rs`: text owner, command/history and persistence.

## Inspector keyframes

- Ромбик есть только при одном выбранном клипе и работает, пока playhead внутри него. Значение берётся из `Clip::evaluated_style_at`, а не из постоянного style.
- Ромб рисует `widgets::diamond` (в шрифте нет ◇, ▼): контур — постоянное свойство, закрашенный — анимируемая дорожка, accent — ключ в playhead. Клик создаёт/удаляет ключ; числовой ввод делает upsert; Hold/Linear меняется отдельной command. Inspector scope по selection не допускает переноса ключей на другой clip.

## Keyframes and number rows (2026-12)

- There is no separate Keyframes section: `ui/inspector/keys.rs::keyframe_controls` draws the diamond with arrows to neighbouring keys in `NumberRow::key_slot`; right click opens `KeyMenu`. Rows collect everything into `Edits{drag, commands, ready, seek}`; `sections::show` returns `InspectorOutcome{actions, seek}`.
- `number_row` returns a value only when the slider moved or the field was edited. Comparing the rounded shown value with the stored one is wrong: it wrote keyframes while the playhead was just moving.
- Delete has no order of kinds: it removes the last choice (`editor-actions`). A press on the timeline body clears the selected keyframes, and the clip does not take their place until it is clicked.
- Shortcuts: `editor_request::take_presses` counts every press of a frame; key repeat is honoured only by `follows_held_key` actions.

## Слой эффектов
`SelectionCapabilities::layer`: у слоя картинки только Strength (это `opacity`), эффекты и нарастания; Transform, Crop, Correction и Speed скрыты. Рамки на холсте у слоя нет (`preview/canvas.rs`).
- Inspector scroll is remembered per `inspector::InspectorPage` (media, text, layer, transition): a new title opens at its text field, neighbouring videos keep the same knob in view.

## Blend list and masks (2026-12)
- `inspector/blend.rs`: hovering a row returns `BlendPreview{clips, mode}`; `playback_bridge` puts it over the plan only, the document and the save state are untouched. It lives for one frame: no hover, no preview.
- `inspector/masks.rs` is shared by clips and effects; it returns `MaskRequest`, followed by `app/mask_actions.rs`. Add/Subtract is shown from the second mask on. "Fixed in frame" is hidden for effect layers: they have no picture of their own.
- Rows with a list or a button use `rows::TALL_ROW_HEIGHT`, otherwise the label sits above the centre.

## Tabs (2026-12)
- `inspector/tabs.rs`: Video, Color, Audio, Info above the scroll area; only the ones that fit the selection are offered, the choice is kept in egui temp data and survives clips without that tab. Scroll is remembered per page and tab.
- Color holds the source colour profile and the whole effect stack. `ClipStyle` has no colour knobs: the only correction is the catalogue effect `correction`.
- A single clip without a correction shows an offered one (`KnobOwner::Offered`): the first knob move sends `AddClipEffect` with the edited values, placed first in the stack. The offered and the placed first correction share one `push_id` and `HEADER_HEIGHT`, so the drag goes on and nothing jumps; `inspector_tab_tests::a_correction_appears_from_the_first_touch` guards it.
- An added effect opens its tab itself (`InspectorTab::of_effects`). Video/Audio end with cut transitions, fades (sound only), speed, global reset; `Animate` stands above Transform, for titles right after Styles (`mem:motions`). `inspector/info.rs` is read-only.
- The panel has full window height: `app/inspector_panel.rs::reserve` takes the place before the timeline panel, `show` fills it after timeline actions are applied, so knobs see the fresh document.
- Tests that need colour or effect knobs call `Window::open_inspector_tab("Color")`.

## List of corrections (2026-12)
- `inspector/effect_list.rs`: rows in the order of application (dot switches, drag moves, double click renames, right click menu), buttons "+ Correction", "+ Effect". Only the open one shows knobs and masks (`creative.rs`). Requests leave as `EffectListRequest`, `app/creative_actions.rs::follow_effect_list` executes them.
- Which one is open lives in `state/effect_choice.rs` (`UiState::effect_choice`, per clip). Default: the offered correction, then the first correction, then the first effect. `UiState::reveal_effect(clip, effect)` opens a just added one. Tests that apply `AddClipEffect` past the window must click the row (accessibility role RadioButton).
- `EffectInstance::title()` = own name (`model/effect_name.rs`, `RenameClipEffect`) or the effect's name. Tests: `app/effect_list_tests.rs`.
- Folders (`model/creative/stack.rs`): instances stay flat, a folder is a tag on a contiguous run; empty folders disappear, nesting is impossible, `EffectStack::restored` rejects torn ones, `stack_tests.rs::no_sequence_of_moves_tears_a_folder` guards it. Places are named by `EffectPlacement` (First, Before, BeforeFolder, LastIn, Last). UI: `effect_list/{mod,row,carry,name,folder}.rs`; collapsed state is egui memory, not document.
- `EffectStack::working()` is the only reader for playback: skips switched-off folders, returns `StackPart::SideBySide`. Engine: `VideoEffect::SideBySide(Vec<MaskedEffect>)`, `render/effects.rs::side_by_side`, `shaders/effects/together.wgsl` adds changes in stops (asinh, so opposite exposures cancel). Sound clips have only in-order folders.
- Shared corrections (`model/project/shared_effects.rs`, `model/creative/shared.rs`): linked copies marked with `SharedEffect{id, scope: Clips|Source}`; every effect mutator of a clip must go through `Project::edit_shared` (it spreads constants, name, switch, masks; keys/place/folder stay per clip). Locked tracks are skipped and catch up. Source scope keeps a template in `MediaSource.corrections`, applied by `dress_new_clip` in `add_clip`.
- `inspector/applies_to.rs`: `EditedClips` = first selected clip + the others; "Applies to" row; in multi-selection only effects shared by all selected are editable, others offer "Apply to all". Tests: `app/shared_effect_tests.rs`, `model/project/shared_effects_tests.rs`.
- Clip chip shows the number of working effects (`widgets/clip.rs::EffectCount`).
- After an effect lands on several clips the selection stays and the effect stack is narrowed to one of them (`EffectChoice::narrowed`, valid while the selection is the very same; `selection_view/narrowed.rs`, row `narrowed_row.rs` with "All N selected"). Anything that shows or edits the open effect takes `part.narrowed()` first (`sections.rs`, `open_correction.rs`). While narrowed, the lock of that one clip decides availability of the effect stack and the "Unlock every selected track" line; other sections still need every selected track open, except the Animate "+" (`is_any_editable`: locked clips are skipped and named). Tests: `app/effect_placing_tests.rs`, `app/several_tests.rs`.

- Tool tabs inside an effect: knob field `page` (`effect.toml`) → `ui/inspector/tool_pages.rs::open_page`; the open page and the chosen knob of a row live in egui temp memory, shared by all effects of the kind. `knobs.rs::stand_together` decides which neighbours are drawn as one block (wheels, ranges, curves with one `graph`). Blocks: `color_tools.rs` (graph, ranges, warper, title row with reset), widgets `widgets/shapes/{curve,backdrop,warper}.rs`, `widgets/swatches.rs`.
- Tabs, segments and swatches are AccessKit `Button`s; a segment and its editor may share a name — tests take the lower/taller one.
- Curves around the hue circle are `CurveEnds::Joined` values (`{"around": …}` in the project file); keep the ends with `Curve::with_points`.

## Correction on the picture, the "hand" (2026-12)
- State `state/color_hand.rs::ColorHand`; pure maths `editor/color_grip.rs::ColorGrip` (picked colour → knobs, pull → values); the open correction for the canvas: `inspector/open_correction.rs::with_open_correction`; gesture and words: `ui/preview/color_canvas.rs`; owner of requests and Escape: `app/color_hand.rs`.
- The colour is asked from `FrameLook::ToolInput`, never from the shown frame. The answer arrives a few frames after the press: the grip is taken only then.
- The hand, mask drawing and crop exclude each other; opening another project/sequence puts the hand away.
- Tests: `editor/color_grip_tests.rs`, `app/color_hand_tests.rs` (window), `engine/tool_input_tests.rs` (render).
- Row reset: `rows.rs::NumberRowSpec::home` (`Home::{At, Absent}`) draws the button for number rows; other effect knobs get it in `knobs.rs::show_knob` (curves, ranges and the warper keep it in their title row); combos and colours call `reset_beside`. It never takes layout space. New rows must state their `home`. A row reset writes a key at the playhead when the property is animated; section resets also drop the keys. Masks: `MaskShape::usual_value`; titles: a fresh title fitted to the frame. Test `src/app/reset_tests.rs` walks every knob of every built-in effect.
- `src/ui/anchor.rs` (`hold_pressed`) — раздел, в котором нажали, остаётся под курсором, когда выше появилась или пропала строка (Motion blur после первого ключа). Место раздела запоминает `rows::header`; нажатие в меню поверх панели якорь не включает. Там же `hold_watched` — для страниц, где строки приходят сами (Diagnostics): `mem:black-box`.
- Клавиши при щелчке читать только через `widgets::hand::hand_modifiers`, а не `input.modifiers`: к концу кадра Ctrl могли отпустить. `input.modifiers` годится для протяжки.

## Row widths (2026-12-28)
`src/ui/inspector/columns.rs` decides the name column and the slider from the width of the panel (limits in `LayoutConfig::inspector_rows`): the slider gives way first, then the name, the number and the key always fit. Never use `LABEL_WIDTH` as the width of a row part; ask `label_width`.
