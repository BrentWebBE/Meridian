#!/usr/bin/env python3
"""Bad tray registrations for scripts/tray-abuse-test.sh (issue #27).

    scripts/tray-abuse-test.py ICON_DIR

1. Registers an invalid name: the watcher must answer with an error.
2. Registers 1000 items from one connection: at most 64 may be accepted.
3. Registers one real item whose icon exists only in ICON_DIR (its
   IconThemePath): the bar must show it.
Prints one line per check and keeps running (so the last item stays).
"""
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

icon_dir = sys.argv[1]
WATCHER = ("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher", "org.kde.StatusNotifierWatcher")
ITEM_XML = """
<node><interface name="org.kde.StatusNotifierItem">
  <property name="Status" type="s" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="IconThemePath" type="s" access="read"/>
</interface></node>"""


def register(conn, service):
    try:
        conn.call_sync(*WATCHER, "RegisterStatusNotifierItem", GLib.Variant("(s)", (service,)),
                       None, Gio.DBusCallFlags.NONE, 2000, None)
        return None
    except GLib.Error as err:
        return err.message


def item_count(conn):
    reply = conn.call_sync(WATCHER[0], WATCHER[1], "org.freedesktop.DBus.Properties", "Get",
                           GLib.Variant("(ss)", (WATCHER[2], "RegisteredStatusNotifierItems")),
                           None, Gio.DBusCallFlags.NONE, 2000, None)
    return len(reply.unpack()[0])


CONN = Gio.bus_get_sync(Gio.BusType.SESSION, None)
err = register(CONN, "not a name")
print(f"invalid name: {'refused: ' + err if err else 'ACCEPTED'}", flush=True)

# The real item first, so it is not crowded out by the flood.
item = Gio.DBusNodeInfo.new_for_xml(ITEM_XML).interfaces[0]
props = {"Status": GLib.Variant("s", "Active"),
         "IconName": GLib.Variant("s", "meridian-own-test-icon"),
         "IconThemePath": GLib.Variant("s", icon_dir)}
CONN.register_object("/OwnIcon", item, None, lambda *a: props[a[4]], None)
register(CONN, "/OwnIcon")

refused = sum(1 for n in range(1000) if register(CONN, f"/flood/item{n}"))
print(f"flood: 1000 registered, {refused} refused, items now {item_count(CONN)}", flush=True)
GLib.MainLoop().run()
