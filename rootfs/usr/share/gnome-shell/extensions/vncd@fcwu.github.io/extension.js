// Gives vncd, the init of docker-ubuntu-vnc-desktop, what Mutter's D-Bus API
// lacks: typing text outside the keyboard layout, and the window list, which
// org.gnome.Shell.Introspect keeps to the portal backends. It also hides the
// screen sharing indicator: vncd's own screen cast is always on, and the
// indicator's stop button would end it.
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const BUS_NAME = 'io.github.fcwu.Vncd';
const OBJECT_PATH = '/io/github/fcwu/Vncd';
const IFACE = `<node>
  <interface name="io.github.fcwu.Vncd">
    <method name="CommitText">
      <arg type="s" name="text" direction="in"/>
      <arg type="b" name="committed" direction="out"/>
    </method>
    <method name="GetWindows">
      <arg type="s" name="json" direction="out"/>
    </method>
  </interface>
</node>`;

const LISTED = [Meta.WindowType.NORMAL, Meta.WindowType.DIALOG, Meta.WindowType.MODAL_DIALOG];

class Service {
    // Commit text to the focused program through the shell's input method,
    // which passes it on with text-input-v3. False when no program has text
    // input focus; vncd then types the text as keysyms.
    CommitText(text) {
        if (!Main.inputMethod.currentFocus)
            return false;
        Main.inputMethod.commit(text);
        return true;
    }

    // Normal windows with title, app ID, focus and frame rectangle, as JSON.
    GetWindows() {
        const focus = global.display.focus_window;
        const tracker = Shell.WindowTracker.get_default();
        const windows = global.get_window_actors()
            .map(a => a.meta_window)
            .filter(w => LISTED.includes(w.get_window_type()) && !w.is_skip_taskbar())
            .map(w => {
                const r = w.get_frame_rect();
                const app = tracker.get_window_app(w);
                return {
                    id: w.get_stable_sequence(),
                    title: w.get_title() ?? '',
                    appId: w.get_gtk_application_id() ?? w.get_wm_class() ?? app?.get_id()?.replace(/\.desktop$/, '') ?? '',
                    focus: w === focus,
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                };
            });
        return JSON.stringify(windows);
    }
}

export default class VncdExtension extends Extension {
    enable() {
        this._sharing = Main.panel.statusArea.screenSharing;
        if (this._sharing) {
            this._origSync = this._sharing._sync;
            this._sharing._sync = () => this._sharing.hide();
            this._sharing.hide();
        }
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, new Service());
        this._dbus.export(Gio.DBus.session, OBJECT_PATH);
        this._owner = Gio.bus_own_name_on_connection(Gio.DBus.session, BUS_NAME,
            Gio.BusNameOwnerFlags.NONE, null, null);
    }

    disable() {
        if (this._sharing) {
            this._sharing._sync = this._origSync;
            this._sharing._sync();
            this._sharing = null;
        }
        Gio.bus_unown_name(this._owner);
        this._dbus.unexport();
        this._dbus = null;
    }
}
