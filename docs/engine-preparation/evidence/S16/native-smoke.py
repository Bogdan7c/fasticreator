import ctypes, os, subprocess, time, pathlib, json
root=pathlib.Path('/home/bogdan/projects/fasticut')
out=root/'docs/engine-preparation/evidence/S16'
log=out/'native.log'
env=os.environ.copy();env.pop('WAYLAND_DISPLAY',None)
script=pathlib.Path('/tmp/s16-activate.js')
script.write_text('for (const window of workspace.windowList()) { if (window.caption === "Fasticut") { workspace.activeWindow = window; window.frameGeometry = {x: 0, y: 0, width: 1360, height: 780}; } } workspace.cursorPos = {x: 1919, y: 1079};')
x=ctypes.CDLL('libX11.so.6');xt=ctypes.CDLL('libXtst.so.6')
x.XOpenDisplay.argtypes=[ctypes.c_char_p];x.XOpenDisplay.restype=ctypes.c_void_p
x.XStringToKeysym.argtypes=[ctypes.c_char_p];x.XStringToKeysym.restype=ctypes.c_ulong
x.XKeysymToKeycode.argtypes=[ctypes.c_void_p,ctypes.c_ulong];x.XKeysymToKeycode.restype=ctypes.c_uint
x.XFlush.argtypes=[ctypes.c_void_p];xt.XTestFakeKeyEvent.argtypes=[ctypes.c_void_p,ctypes.c_uint,ctypes.c_int,ctypes.c_ulong]
d=x.XOpenDisplay(None)
if not d: raise RuntimeError('No X11 display for native input smoke')
code=x.XKeysymToKeycode(d,x.XStringToKeysym(b'space'))
x.XDefaultRootWindow.argtypes=[ctypes.c_void_p];x.XDefaultRootWindow.restype=ctypes.c_ulong
x.XQueryTree.argtypes=[ctypes.c_void_p,ctypes.c_ulong,ctypes.POINTER(ctypes.c_ulong),ctypes.POINTER(ctypes.c_ulong),ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)),ctypes.POINTER(ctypes.c_uint)]
x.XFetchName.argtypes=[ctypes.c_void_p,ctypes.c_ulong,ctypes.POINTER(ctypes.c_char_p)]
x.XFree.argtypes=[ctypes.c_void_p]
x.XRaiseWindow.argtypes=[ctypes.c_void_p,ctypes.c_ulong]
x.XSetInputFocus.argtypes=[ctypes.c_void_p,ctypes.c_ulong,ctypes.c_int,ctypes.c_ulong]
x.XGetInputFocus.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_ulong),ctypes.POINTER(ctypes.c_int)]
def find(window, depth=0):
    name=ctypes.c_char_p()
    if x.XFetchName(d,window,ctypes.byref(name)) and name.value:
        caption=name.value.decode(errors='replace');x.XFree(name)
        if caption=='Fasticut':
            pid_property=subprocess.check_output(['xprop','-id',str(window),'_NET_WM_PID'],text=True)
            if pid_property.strip().endswith('= '+str(p.pid)):return window
    if depth>3:return None
    r=ctypes.c_ulong();parent=ctypes.c_ulong();children=ctypes.POINTER(ctypes.c_ulong)();count=ctypes.c_uint()
    if not x.XQueryTree(d,window,ctypes.byref(r),ctypes.byref(parent),ctypes.byref(children),ctypes.byref(count)):return None
    ids=[children[i] for i in range(count.value)]
    if children:x.XFree(children)
    for child in ids:
        result=find(child,depth+1)
        if result:return result
    return None
xt.XTestFakeMotionEvent.argtypes=[ctypes.c_void_p,ctypes.c_int,ctypes.c_int,ctypes.c_int,ctypes.c_ulong]
xt.XTestFakeButtonEvent.argtypes=[ctypes.c_void_p,ctypes.c_uint,ctypes.c_int,ctypes.c_ulong]
window=None
action_count=0
def key():
    global action_count
    action_count+=1
    x.XRaiseWindow(d,window);x.XSetInputFocus(d,window,2,0)
    xt.XTestFakeMotionEvent(d,-1,650,200,0);x.XFlush(d);time.sleep(0.2)
    # Warm focus with a harmless preview-background click; screenshot capture steals focus.
    xt.XTestFakeButtonEvent(d,1,1,0);x.XFlush(d);time.sleep(0.4);xt.XTestFakeButtonEvent(d,1,0,0);x.XFlush(d);time.sleep(0.8)
    if action_count==2:
        xt.XTestFakeKeyEvent(d,code,1,0);x.XFlush(d);time.sleep(0.4);xt.XTestFakeKeyEvent(d,code,0,0);x.XFlush(d)
        return
    xt.XTestFakeMotionEvent(d,-1,767,414,0);x.XFlush(d);time.sleep(0.2)
    actual=ctypes.c_ulong();revert=ctypes.c_int();x.XGetInputFocus(d,ctypes.byref(actual),ctypes.byref(revert))
    if actual.value!=window:raise RuntimeError('native window did not receive X11 input focus')
    xt.XTestFakeButtonEvent(d,1,1,0);x.XFlush(d);time.sleep(0.4);xt.XTestFakeButtonEvent(d,1,0,0);x.XFlush(d)
def shot(name):
    subprocess.run(['import','-window',str(window),str(out/(name+'.png'))],check=True)
with log.open('w') as f:
    p=subprocess.Popen([str(root/'target/debug/fasticut'),'--fixture','fractional-fps','--window','1360x780','--workspace','/tmp/s16-smoke-workspace.toml'],env=env,stdout=f,stderr=f)
    plugin='fasticut-s16-smoke'
    script.write_text('for (const window of workspace.windowList()) { if (window.pid === '+str(p.pid)+') { workspace.activeWindow = window; window.frameGeometry = {x: 0, y: 0, width: 1360, height: 780}; } }')
    try:
        time.sleep(2)
        if p.poll() is not None: raise RuntimeError(log.read_text())
        subprocess.run(['qdbus6','org.kde.KWin','/Scripting','loadScript',str(script),plugin],check=True,stdout=subprocess.DEVNULL)
        subprocess.run(['qdbus6','org.kde.KWin','/Scripting','start'],check=True,stdout=subprocess.DEVNULL)
        time.sleep(0.4);window=find(x.XDefaultRootWindow(d));
        if window is None:raise RuntimeError('Fasticut X11 window absent')
        shot('native-initial')
        key();time.sleep(1.5);shot('native-play-1')
        time.sleep(1.5);shot('native-play-2')
        key();time.sleep(1.5);shot('native-pause-1')
        time.sleep(1.5);shot('native-pause-2')
        print(json.dumps({'alive_after_actions':p.poll() is None,'actions':['click Play','advancing frames','keyboard Pause','held frame'],'fixture':'fractional-fps'}))
    finally:
        subprocess.run(['qdbus6','org.kde.KWin','/Scripting','unloadScript',plugin],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        p.terminate()
        try:p.wait(timeout=5)
        except subprocess.TimeoutExpired:p.kill();p.wait()
