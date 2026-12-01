// Extensión de GNOME Shell para centrar y enfocar las ventanas de ApkStart.
//
// GNOME Wayland no permite que un proceso externo mueva ventanas de otra
// aplicación. scrcpy exporta SDL_APP_ID=io.github.apkstart.<paquete>, así que
// la extensión escucha las ventanas nuevas, espera a que tengan geometría y las
// centra en el monitor activo sin cambiar su tamaño.

import GLib from 'gi://GLib';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const APP_ID_PREFIX = 'io.github.apkstart.';

// 40 reintentos × 250 ms ≈ 10 s. scrcpy puede tardar en mapear la ventana.
const RETRY_INTERVAL_MS = 250;
const MAX_RETRIES = 40;

export default class ApkStartExtension extends Extension {
    enable() {
        this._windowCreatedId = 0;
        // Ids ya atendidos, incluidos los que están en periodo de reintento.
        this._placedIds = new Set();
        // id de ventana -> { sourceId, attempts }
        this._retries = new Map();

        this._windowCreatedId = global.display.connect(
            'window-created',
            (_display, win) => this._consider(win));

        // Las ventanas que ya existían al activar la extensión también cuentan.
        for (const actor of global.get_window_actors()) {
            if (actor?.meta_window)
                this._consider(actor.meta_window);
        }
    }

    disable() {
        if (this._windowCreatedId !== 0) {
            global.display.disconnect(this._windowCreatedId);
            this._windowCreatedId = 0;
        }

        for (const {sourceId} of this._retries?.values() ?? [])
            GLib.source_remove(sourceId);
        this._retries?.clear();
        this._placedIds?.clear();
    }

    _consider(win) {
        if (!win)
            return;

        const id = win.get_id();
        if (this._placedIds.has(id) || this._retries.has(id))
            return;

        const wmClass = win.get_wm_class() ?? '';
        const wmClassInstance = win.get_wm_class_instance() ?? '';
        if (!wmClass.startsWith(APP_ID_PREFIX) &&
            !wmClassInstance.startsWith(APP_ID_PREFIX))
            return;

        // Se marca antes de mover: si aún no hay geometría, el reintento se
        // encarga. Así no se programa dos veces la misma ventana.
        this._placedIds.add(id);

        if (!this._place(win))
            this._scheduleRetry(win, id);
    }

    _scheduleRetry(win, id) {
        const sourceId = GLib.timeout_add(
            GLib.PRIORITY_DEFAULT, RETRY_INTERVAL_MS, () => {
                const state = this._retries.get(id);
                if (!state)
                    return GLib.SOURCE_REMOVE;

                state.attempts += 1;

                let placed = false;
                try {
                    placed = this._place(win);
                } catch (error) {
                    // La ventana pudo destruirse durante el reintento.
                    logError(error, 'ApkStart: no se pudo centrar la ventana');
                    placed = true;
                }

                if (placed || state.attempts >= MAX_RETRIES) {
                    // Al mover la ventana (o agotar los reintentos) se cancela
                    // el timer: devolver SOURCE_REMOVE lo elimina del bucle.
                    this._retries.delete(id);
                    return GLib.SOURCE_REMOVE;
                }

                return GLib.SOURCE_CONTINUE;
            });

        this._retries.set(id, {sourceId, attempts: 0});
    }

    _place(win) {
        // Sin actor de compositor mapeado la ventana todavía no está en
        // pantalla; moverla antes puede quedar anulado por la colocación
        // inicial de Mutter.
        const actor = win.get_compositor_private();
        if (!actor)
            return false;
        // `mapped` es una propiedad de Clutter.Actor; si no existiera en esta
        // versión, el resto de comprobaciones (geometría) sigue valiendo.
        if (actor.mapped === false)
            return false;

        const rect = win.get_frame_rect();
        if (!rect || rect.width <= 0 || rect.height <= 0)
            return false;

        const index = global.display.get_current_monitor();
        const monitors = Main.layoutManager.monitors;
        const monitor = monitors[index] ?? Main.layoutManager.primaryMonitor;
        if (!monitor)
            return false;

        // Centrado sin redimensionar. Si la ventana es mayor que el monitor,
        // se alinea con su esquina superior izquierda.
        const x = monitor.x +
            Math.max(0, Math.floor((monitor.width - rect.width) / 2));
        const y = monitor.y +
            Math.max(0, Math.floor((monitor.height - rect.height) / 2));

        win.move_frame(true, x, y);
        win.activate(global.get_current_time());
        return true;
    }
}
