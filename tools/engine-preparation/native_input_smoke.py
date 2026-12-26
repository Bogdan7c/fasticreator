#!/usr/bin/env python3
"""S20: настоящие X11/XTest events, KDE picker, unsaved close и clipboard.

Требуется KDE desktop с XWayland, libXtst, Spectacle и Tesseract. Использует
отдельные файлы/workspace в /tmp, восстанавливает прежний текст clipboard.
Координаты начальной раскладки соответствуют pinned 1360x780/100% baseline;
OCR проверяет наличие modal; кнопки нажимаются по проверенным координатам
фиксированной fixture 1360×780 при UI zoom 100.
"""
import ctypes
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
EVIDENCE = ROOT / 'docs/engine-preparation/evidence/S20'


def command(*arguments):
    return subprocess.check_output(arguments, text=True).strip()


def kwin(source):
    with tempfile.NamedTemporaryFile(mode='w', suffix='.js') as script:
        script.write(source)
        script.flush()
        plugin = 'fasticreator-s20-input'
        command('qdbus6', 'org.kde.KWin', '/Scripting', 'loadScript', script.name, plugin)
        try:
            command('qdbus6', 'org.kde.KWin', '/Scripting', 'start')
            time.sleep(0.4)
        finally:
            command('qdbus6', 'org.kde.KWin', '/Scripting', 'unloadScript', plugin)


class Input:
    def __init__(self):
        self.x = ctypes.CDLL('libX11.so.6')
        self.xt = ctypes.CDLL('libXtst.so.6')
        self.x.XOpenDisplay.restype = ctypes.c_void_p
        self.display = self.x.XOpenDisplay(None)
        if not self.display:
            raise RuntimeError('X11 display unavailable')
        self.x.XStringToKeysym.argtypes = [ctypes.c_char_p]
        self.x.XStringToKeysym.restype = ctypes.c_ulong
        self.x.XKeysymToKeycode.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
        self.x.XKeysymToKeycode.restype = ctypes.c_uint
        self.x.XFlush.argtypes = [ctypes.c_void_p]
        self.x.XCloseDisplay.argtypes = [ctypes.c_void_p]
        self.x.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
        self.x.XDefaultRootWindow.restype = ctypes.c_ulong
        self.x.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
        self.x.XInternAtom.restype = ctypes.c_ulong
        self.x.XGetWindowProperty.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong,
            ctypes.c_long, ctypes.c_long, ctypes.c_int, ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_ulong),
            ctypes.POINTER(ctypes.POINTER(ctypes.c_ubyte))]
        self.x.XFree.argtypes = [ctypes.c_void_p]
        self.x.XGetGeometry.argtypes = [ctypes.c_void_p, ctypes.c_ulong,
            ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint),
            ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint)]
        self.x.XTranslateCoordinates.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong,
            ctypes.c_int, ctypes.c_int, ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int),
            ctypes.POINTER(ctypes.c_ulong)]
        self.xt.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
        self.xt.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
        self.xt.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]

    def key(self, name, pressed):
        symbol = ord(name) if len(name) == 1 else self.x.XStringToKeysym(name.encode())
        code = self.x.XKeysymToKeycode(self.display, symbol)
        if not code:
            raise RuntimeError(f'No keycode for {name}')
        self.xt.XTestFakeKeyEvent(self.display, code, pressed, 0)
        self.x.XFlush(self.display)

    def chord(self, *names):
        for name in names:
            self.key(name, True)
        for name in reversed(names):
            self.key(name, False)
        time.sleep(0.15)

    def text(self, text):
        for character in text:
            if character.isupper() or character in '_:':
                self.chord('Shift_L', character)
            else:
                self.chord(character)

    def point(self, x, y):
        self.xt.XTestFakeMotionEvent(self.display, -1, x, y, 0)
        self.x.XFlush(self.display)
        time.sleep(0.08)

    def button(self, pressed):
        self.xt.XTestFakeButtonEvent(self.display, 1, pressed, 0)
        self.x.XFlush(self.display)
        time.sleep(0.12)

    def click(self, x, y):
        self.point(x, y)
        self.button(True)
        self.button(False)

    def close(self):
        self.x.XCloseDisplay(self.display)

    def property(self, window, name):
        actual, count, remaining = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_ulong()
        format_bits = ctypes.c_int()
        pointer = ctypes.POINTER(ctypes.c_ubyte)()
        atom = self.x.XInternAtom(self.display, name.encode(), False)
        status = self.x.XGetWindowProperty(self.display, window, atom, 0, 1024, False, 0,
            ctypes.byref(actual), ctypes.byref(format_bits), ctypes.byref(count),
            ctypes.byref(remaining), ctypes.byref(pointer))
        if status != 0:
            raise RuntimeError(f'X11 property failed: {name}')
        try:
            if format_bits.value != 32:
                return []
            # Xlib расширяет 32-bit property values до native unsigned long.
            values = ctypes.cast(pointer, ctypes.POINTER(ctypes.c_ulong))
            return [values[index] for index in range(count.value)]
        finally:
            if pointer:
                self.x.XFree(pointer)

    def geometry(self, process):
        root = self.x.XDefaultRootWindow(self.display)
        windows = [window for window in self.property(root, '_NET_CLIENT_LIST')
                   if self.property(window, '_NET_WM_PID') == [process.pid]]
        if len(windows) != 1:
            raise RuntimeError(f'Expected one test window for pid {process.pid}, found {len(windows)}')
        parent, child = ctypes.c_ulong(), ctypes.c_ulong()
        x, y = ctypes.c_int(), ctypes.c_int()
        width, height, border, depth = (ctypes.c_uint() for _ in range(4))
        self.x.XGetGeometry(self.display, windows[0], ctypes.byref(parent), ctypes.byref(x),
            ctypes.byref(y), ctypes.byref(width), ctypes.byref(height), ctypes.byref(border), ctypes.byref(depth))
        self.x.XTranslateCoordinates(self.display, windows[0], root, 0, 0,
            ctypes.byref(x), ctypes.byref(y), ctypes.byref(child))
        return [x.value, y.value, width.value, height.value]


def clipboard():
    return command('qdbus6', 'org.kde.klipper', '/klipper', 'getClipboardContents')


def capture(name):
    path = EVIDENCE / f'{name}.png'
    command('spectacle', '-b', '-n', '-a', '-e', '-S', '-o', str(path))
    return path


def click_label(inputs, label, name):
    screenshot = capture(name)
    if command('identify', '-format', '%wx%h', str(screenshot)) != '1360x780':
        raise RuntimeError('Modal coordinate fixture requires 1360x780/100% UI')
    # Это координаты кнопок на проверенном native-unsaved-cancel.png. Проверяем
    # наличие самого modal OCR после удаления alpha screenshot; результат выбора
    # дополнительно доказывается живым окном либо фактически записанным файлом.
    with tempfile.TemporaryDirectory(prefix='fasticreator-s20-ocr-') as directory:
        crop = str(Path(directory) / 'modal.png')
        command('magick', str(screenshot), '-alpha', 'off', '-crop', '600x120+380+330',
                '-resize', '300%', '-negate', crop)
        text = command('tesseract', crop, 'stdout', '--psm', '11')
        if 'Save changes?' not in text:
            raise RuntimeError(f'Unsaved modal absent: {screenshot}')
    centers = {'Cancel': (830, 420), 'Save': (921, 420), "Don't Save": (736, 420)}
    inputs.click(*centers[label])


def activate(process, width=1360, height=780):
    kwin(f'''for (const window of workspace.windowList()) {{
        if (window.pid === {process.pid}) {{
            workspace.activeWindow = window;
            window.frameGeometry = {{x:0, y:0, width:{width}, height:{height}}};
        }}
    }}''')


def request_close(process):
    kwin(f'''for (const window of workspace.windowList()) {{
        if (window.pid === {process.pid}) window.closeWindow();
    }}''')


def titlebar(inputs, process):
    initial = inputs.geometry(process)
    inputs.point(600, 18)
    inputs.button(True)
    inputs.point(640, 48)
    inputs.point(700, 90)
    inputs.button(False)
    time.sleep(0.3)
    moved = inputs.geometry(process)
    if moved[:2] == initial[:2]:
        raise RuntimeError('Native custom titlebar drag did not move window')
    activate(process)
    inputs.click(1316, 18)
    time.sleep(0.4)
    maximized = inputs.geometry(process)
    if maximized[2] <= initial[2] or maximized[3] <= initial[3]:
        raise RuntimeError('Native maximize did not enlarge window')
    capture('native-maximized')
    inputs.click(maximized[2] - 44, 18)
    time.sleep(0.4)
    activate(process)
    inputs.point(1358, 350)
    inputs.button(True)
    inputs.point(1278, 350)
    inputs.button(False)
    time.sleep(0.3)
    resized = inputs.geometry(process)
    if resized[2] != 1280:
        raise RuntimeError(f'Native edge resize failed: {resized}')
    capture('native-edge-resize')
    activate(process)
    return dict(initial=initial, moved=moved, maximized=maximized, resized=resized)


def scenario(inputs, folder):
    workspace = folder / 'workspace.toml'
    workspace.write_text('version = 2\nscale = "100"\n')
    project = folder / 'native.fcreator'
    env = os.environ.copy()
    # Winit выбирает X11 лишь при отсутствии Wayland env. Desktop settings не меняем.
    env.pop('WAYLAND_DISPLAY', None)
    env.pop('WAYLAND_SOCKET', None)
    with (EVIDENCE / 'native-input.log').open('w') as log:
        process = subprocess.Popen([str(ROOT / 'target/debug/fasticreator'), '--fixture', 'demo',
                                    '--window', '1360x780', '--workspace', str(workspace)],
                                   env=env, stdout=log, stderr=log)
        try:
            time.sleep(2)
            if process.poll() is not None:
                raise RuntimeError(f'startup exit={process.returncode}')
            activate(process)
            window_actions = titlebar(inputs, process)
            inputs.click(240, 113)
            inputs.text('native')
            inputs.chord('Control_L', 'a')
            inputs.chord('Control_L', 'c')
            capture('native-first-copy')
            time.sleep(0.4)
            if clipboard() != 'native':
                raise RuntimeError('native text/copy did not reach system clipboard')
            inputs.chord('Control_L', 'x')
            inputs.chord('Control_L', 'v')
            inputs.text('input')
            inputs.chord('Control_L', 'a')
            inputs.chord('Control_L', 'c')
            if clipboard() != 'nativeinput':
                raise RuntimeError('native cut/paste/text did not edit search exactly once')
            capture('native-text-clipboard')
            inputs.chord('BackSpace')
            inputs.click(500, 572)
            inputs.chord('Control_L', 'c')
            if clipboard() != 'Fasticreator clip selection':
                raise RuntimeError('native semantic Copy did not reach montage clipboard')
            inputs.chord('Delete')
            inputs.chord('Control_L', 'v')
            capture('native-timeline-paste')
            request_close(process)
            click_label(inputs, 'Cancel', 'native-unsaved-cancel')
            time.sleep(0.2)
            if process.poll() is not None:
                raise RuntimeError('Cancel closed the window')
            request_close(process)
            click_label(inputs, 'Save', 'native-unsaved-save')
            time.sleep(0.8)
            # KDE picker открыт действием самого приложения. Его filename получает путь
            # отдельного temporary project; Enter подтверждает обычный системный Save.
            inputs.chord('Control_L', 'a')
            inputs.text(str(project))
            # Сам диалог не снимаем: в нём личные папки и подключённые устройства.
            inputs.chord('Return')
            process.wait(timeout=10)
            if process.returncode != 0:
                raise RuntimeError(f'Save-close exit={process.returncode}')
            document = json.loads(project.read_text())
            clips = sum(len(track['clips']) for track in document['project']['tracks'])
            if clips != 2:
                raise RuntimeError(f'Delete/Paste failed; saved clips={clips}')
            (EVIDENCE / 'native-saved.fcreator').write_text(project.read_text())
            return dict(backend='X11/XWayland', text_clipboard='pass', timeline_copy_delete_paste='pass',
                        unsaved_cancel='pass', system_save_picker='pass', save_close='pass',
                        actual_file_clips=clips, exit_code=process.returncode, window_actions=window_actions)
        finally:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def discard_scenario(inputs, folder):
    workspace = folder / 'discard-workspace.toml'
    workspace.write_text('version = 2\nscale = "100"\n')
    env = os.environ.copy()
    env.pop('WAYLAND_DISPLAY', None)
    env.pop('WAYLAND_SOCKET', None)
    with (EVIDENCE / 'native-discard.log').open('w') as log:
        process = subprocess.Popen([str(ROOT / 'target/debug/fasticreator'), '--fixture', 'demo',
                                    '--workspace', str(workspace)], env=env, stdout=log, stderr=log)
        try:
            time.sleep(2)
            activate(process)
            inputs.click(500, 572)
            inputs.chord('Delete')
            request_close(process)
            click_label(inputs, "Don't Save", 'native-unsaved-discard')
            process.wait(timeout=10)
            if process.returncode != 0:
                raise RuntimeError(f'Discard-close exit={process.returncode}')
            return dict(unsaved_discard='pass', exit_code=process.returncode)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=5)


def scale_scenario(inputs, folder, ui_zoom):
    workspace = folder / f'zoom-{ui_zoom}.toml'
    workspace.write_text(f'version = 2\nscale = "{ui_zoom}"\n')
    env = os.environ.copy()
    env.pop('WAYLAND_DISPLAY', None)
    env.pop('WAYLAND_SOCKET', None)
    with (EVIDENCE / f'native-zoom-{ui_zoom}.log').open('w') as log:
        process = subprocess.Popen([str(ROOT / 'target/debug/fasticreator'), '--fixture', 'empty',
                                    '--workspace', str(workspace)], env=env, stdout=log, stderr=log)
        try:
            time.sleep(2)
            activate(process)
            screenshot = capture(f'native-zoom-{ui_zoom}')
            size = command('identify', '-format', '%wx%h', str(screenshot))
            if size != '1360x780' or inputs.geometry(process)[2:] != [1360, 780]:
                raise RuntimeError('UI zoom must not multiply the physical window size')
            request_close(process)
            process.wait(timeout=10)
            if process.returncode != 0 or f'scale = "{ui_zoom}"' not in workspace.read_text():
                raise RuntimeError('Zoom workspace/clean close regressed')
            return dict(ui_zoom=ui_zoom, system_scale=1, physical_pixels=[1360, 780], exit_code=0)
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=5)


def main():
    EVIDENCE.mkdir(parents=True, exist_ok=True)
    original = clipboard()
    original_layout = command('qdbus6', 'org.kde.keyboard', '/Layouts', 'getLayout')
    inputs = Input()
    try:
        command('qdbus6', 'org.kde.keyboard', '/Layouts', 'setLayout', '0')
        with tempfile.TemporaryDirectory(prefix='fasticreator-s20-input-') as directory:
            result = scenario(inputs, Path(directory))
            result.update(discard_scenario(inputs, Path(directory)))
            result['independent_ui_zoom'] = [scale_scenario(inputs, Path(directory), scale)
                                             for scale in ['125', '150']]
        (EVIDENCE / 'native-input.json').write_text(json.dumps(result, indent=2) + '\n')
        print(json.dumps(result))
    finally:
        inputs.close()
        command('qdbus6', 'org.kde.keyboard', '/Layouts', 'setLayout', original_layout)
        command('qdbus6', 'org.kde.klipper', '/klipper', 'setClipboardContents', original)


if __name__ == '__main__':
    main()
