# Observed UI S16

App composition root: src/app/playback_bridge/{mod,observation,time}. Mock host: src/playback/simulated/{mod,install,worker,image}. ProjectClock владеет временем; PlayerState проецирует snapshot. Intent маршрутизируется единожды; texture upload получает borrowed image без передачи lease. Presented metadata хранит actual source PTS отдельно requested position. Ready требует matching preferred top retained frame. Simulation подпись обязательна; real decode/GPU submit не заявлены.

Native Instant, deterministic headless monotonic source. Audio fake потребляет silence sample frames, monitor не влияет на транспорт; buffering freeze. После panel intent compose должен request repaint через has_work/has_pending, поскольку pump уже прошёл. Seek отмечает pending для следующего poll.

Revision coherence консервативная: retire старый root, дождаться physical drain, затем paused rebuild с clamped position. Latest intent deferred, init failure cached by stamp, monitor retained. S17 уточнит semantic invalidation.

Functional tests src/app/preview_transport_tests.rs, acceptance ruler/late finite preview regression. Документ docs/engine-preparation/observed-ui.md, handoff user/prep/sessions/S16.md. См. mem:preview-transport, mem:playback-clock, mem:playback-streaming.

Native S16 smoke подтверждён: PID/window ID capture, clicked Play даёт меняющиеся texture/timecode/playhead без нового ввода, keyboard Pause показывает Play glyph и два идентичных screenshot. Debug full-size RGBA synthesis медленная; smoke не измеряет production performance. Evidence validation.json хранит pixel comparison и script.
