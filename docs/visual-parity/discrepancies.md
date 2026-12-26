# Матрица до правок, 2026-09-30

> Исторический документ: редактор начинался как повторение интерфейса CapCut. Сейчас это уже не цель.

Эталон: реальные source-anonymized English macOS Desktop 9.2.0, CapCutGuide,
About показывает v9.2.0. Полный размер окна, UI zoom, системный DPI неизвестны.
893×423 — crop; масштабировать его под окно Fasticut запрещено. Размеры ниже —
наблюдения в исходных пикселях crop, не предписание размеров в egui points.

| Область | Наблюдение CapCut / Fasticut до правок | Решение и владелец | Приёмка |
| --- | --- | --- | --- |
| Геометрия панелей | CapCut crop: library x≈9–406, player x≈415–812, Details от x≈820; Fasticut 1360: library 520, player 520, inspector 320 | Не переносить crop pixels в default panel sizes без DPI; workspace сохраняет границы | 12 native combinations, snapshot geometry |
| Иерархия/fill | CapCut header ≈#121212, panel ≈#262626, Player header ≈#303030; Fasticut header и library #1a1a1c, preview #121214 | Theme владеет нейтральными поверхностями, отдельная header surface; layout читает tokens | Native before/after, raster golden |
| Отступы | CapCut import primary tile отделён от sidebar; Fasticut только маленький Import между search и capabilities | Новый empty-library module, одна primary import tile, compact fallback; никаких случайных глобальных offsets | Real Import pointer → source → rendered card |
| Типографика | Подписи CapCut малы, compressed crop и неизвестный DPI; Fasticut 10–13 points | Не менять шрифты на основании неэквивалентного raster | blocked exact font metrics |
| Иконки | CapCut тонкие монохромные outline; Fasticut собственные painter paths | Независимый `fasticut-ui` egui-only crate, icons/timeline_icons отдельные модули; domain→icon mapping остаётся в приложении | Existing interactions + snapshots |
| Controls | Reference Export/Share compact; размеры/DPI неизвестны | Не трогать рабочие controls без измеряемого эталона | partial qualitative |
| Timeline rows / ruler / clip chips | Reference timeline пуст, crop снизу; Fasticut точная geometry времени | Сохранить TimelineView/Frame/TrackRows; только passive empty hint в clips viewport | Drop/seek/history tests |
| Library cards | Нет imported cards в референсе | blocked CapCut parity; собственные golden проверяют regressions | fixed demo baseline |
| Inspector | Reference пустой Details; Fasticut пустая selection hint | Сохранять contextual inspector; project Details не добавлять под видом functional parity | blocked selected inspector |
| Transport | Reference один Play и muted counters; Fasticut requested/shown time и monitoring/steps | Сохранять working transport и честный shown/requested contract | existing narrow playback test |
| Menus/modals | Есть только warning empty export 280×220, не export settings | blocked filled export parity; snapshot собственного simulation modal | cancel/export interaction |
| Hover/selected/disabled | Статические референсы не подтверждают transitions | Общий typed ControlState/Availability сохраняется; raster + interaction regressions | partial Fasticut only |
| Навигация | Media Audio Text Stickers Effects Transitions Captions Filters; Fasticut Subtitles/Graphics стоят раньше Effects | Display labels/order соответствуют подтверждённому crop, typed enum/каталог не меняются | Click each tab → own provider |

## Архитектура исправлений

1. Отдельный deliberate boundary change: `crates/fasticut-ui` зависит только от egui,
   владеет reusable painter icons и empty-state primitive, без Project/config/controller.
   Адаптер widgets/icons в приложении переводит LibraryTab в IconKind.
2. Theme и WidgetLayout/ImportTileMetrics конфигурация владеют цветами/размерами. Панель библиотеки
   выбирает empty / no-results / populated; empty.rs рисует и возвращает ImportFiles.
   Один контроль доступности, реальный file picker route, pending imports не считаются empty.
3. Passive timeline hint рисуется в существующей области clips, без нового hitbox,
   изменения time mapping или создания фиктивной дорожки.
4. Snapshot harness egui_kittest **0.36.2** (crates.io API подтверждает egui ^0.36.2)
   рисует тот же compose. Golden принимаются только после просмотра; missing/changed
   snapshot в обычном прогоне является ошибкой. UI zoom отдельно от system scale.

Намеренные отличия: название Fasticut, Linux window controls, доступность media/creative
providers, simulation/unavailable, requested/shown time, working history/savepoint.
Templates/Generate/AI avatars/Record из референса не добавляются как декоративные controls.
