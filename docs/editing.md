# Монтаж: функции и клавиши

## Дорожки

Сверху вниз: что выше, то и видно поверх. Главная дорожка — нижняя из видеодорожек; только на ней
клипы не могут перекрываться и только у неё работает магнит. Видео и его звук связаны и
правятся вместе, пока связь не снята.

## Материал из библиотеки

Работает для выбранной карточки, из меню по правому щелчку и клавишами.

| Способ | Что происходит |
| --- | --- |
| Append, `E` | Встаёт в конец главной дорожки. Курсор на место не влияет. |
| Insert, `W` | Раздвигает главную дорожку у курсора: ничего не пропадает. |
| Connect, `Q` | Ложится поверх у курсора на отдельную дорожку. |
| Overwrite, `D` | Заменяет то, что было на этом отрезке. Общая длина не меняется. |

Файл только со звуком картинку не трогает: он ложится на звуковую дорожку. Титры всегда создаются
выше видео.

## Мышью на дорожках

- Плитку эффекта, цвета, перехода или титра можно бросить прямо на дорожку. Эффект ложится на клип
  под указателем, переход — на ближайшую склейку этого клипа, титр — на время под указателем.
- У клипа под указателем видны две белые ручки: ими тянут плавное появление и исчезновение.

## Отрезок времени

`I` ставит начало на курсоре, `O` — конец; если поставлен один край, вторым служит край монтажа.
`X` берёт отрезок по клипу, `Alt+X` снимает, протяжка по линейке с `Shift` рисует его мышью.

- `Delete` вырезает отрезок на всех незаблокированных дорожках. С включённым магнитом они сразу
  смыкаются, без магнита остаётся дыра. `Shift+Delete` смыкает всегда.
- `/` проигрывает отрезок один раз, `Shift+I` и `Shift+O` переходят к его краям.
- Если выделен клип, `Delete` удаляет его, а не отрезок.
- Если звук клипа лежит на запертой дорожке, отрезок не вырезается: картинка разошлась бы со звуком.

## Точная подрезка

Инструмент Trim, `T`. Общая длина монтажа не меняется, правка сама останавливается, когда кончается
материал или место.

| Что тянуть | Что происходит |
| --- | --- |
| Склейку двух клипов | Склейка едет: один клип короче, другой длиннее. |
| Середину клипа | Клип стоит, внутри него едет материал. Рамка показывает, сколько его осталось. |
| Середину клипа с `Alt` | Клип едет между соседями, они уступают место. Прилипание при этом работает. |

`,` и `.` двигают выделенный клип на кадр, с `Shift` — на десять. С инструментом Trim так же
едет материал внутри клипа.

## Все клавиши

Источник — таблица в `src/ui/editor_request.rs`, в приложении — кнопка Shortcuts.

| Действие | Клавиши |
| --- | --- |
| Save project | `Ctrl+S` |
| Open project | `Ctrl+O` |
| Undo | `Ctrl+Z` |
| Redo | `Ctrl+Shift+Z`, `Ctrl+Y` |
| Append to timeline | `E` |
| Insert at playhead | `W` |
| Connect above | `Q` |
| Overwrite at playhead | `D` |
| Split at playhead | `Ctrl+B` |
| Split all tracks | `Ctrl+Shift+B` |
| Trim start to playhead | `Alt+[` |
| Trim end to playhead | `Alt+]` |
| Delete | `Delete`, `Backspace` |
| Delete and close gap | `Shift+Delete`, `Shift+Backspace` |
| Copy | `Ctrl+C` |
| Paste at playhead | `Ctrl+V` |
| Paste attributes | `Ctrl+Shift+V` |
| Duplicate | `Ctrl+D` |
| Detach audio | `Ctrl+Shift+S` |
| Link clips | `Ctrl+L` |
| Enable / disable clip | `V` |
| Freeze frame | `Alt+F` |
| Play clip backward | `Ctrl+R` |
| Select all | `Ctrl+A` |
| Select clip at playhead | `C` |
| Add marker | `M` |
| Select | `A` |
| Blade | `B` |
| Trim: roll, slip, Alt+drag to slide | `T` |
| Nudge 10 frames left / right | `Shift+,` / `Shift+.` |
| Nudge one frame left / right | `,` / `.` |
| Range start / end at playhead | `I` / `O` |
| Range around clip | `X` |
| Clear range | `Alt+X` |
| Go to range start / end | `Shift+I` / `Shift+O` |
| Play range | `/` |
| Crop | `Shift+C` |
| Play / pause | `Space` |
| Play backward, again: faster | `J` |
| Stop | `K` |
| Play forward, again: faster | `L` |
| Previous frame | `←` |
| Next frame | `→` |
| 10 frames back | `Shift+←` |
| 10 frames forward | `Shift+→` |
| Previous edit | `↑` |
| Next edit | `↓` |
| Zoom in | `Ctrl++` |
| Zoom out | `Ctrl+−` |
| Fit timeline | `Shift+Z`, `Ctrl+0` |
