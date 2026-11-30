#!/usr/bin/env python3
"""A fake tray app for tests (StatusNotifierItem + a two-entry dbusmenu).

    scripts/fake-tray-item.py COUNT_FILE [--no-activate]

Registers with the bar's StatusNotifierWatcher on the session bus and
writes "activate=N menu=M" to COUNT_FILE whenever the bar calls Activate
or fetches the menu (GetLayout). With --no-activate, Activate fails, so the
bar falls back to showing the menu (like apps whose icon is only a menu).
Used by scripts/tray-click-test.sh. Needs PyGObject.
"""
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

ITEM_XML = """
<node><interface name="org.kde.StatusNotifierItem">
  <method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
</interface></node>"""

MENU_XML = """
<node><interface name="com.canonical.dbusmenu">
  <method name="GetLayout">
    <arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/>
    <arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/>
  </method>
  <method name="Event">
    <arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/>
  </method>
  <method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
</interface></node>"""

count_file = sys.argv[1]
activate_fails = "--no-activate" in sys.argv
counts = {"activate": 0, "menu": 0}


def save():
    with open(count_file, "w") as f:
        f.write(f"activate={counts['activate']} menu={counts['menu']}\n")


def item_call(conn, sender, path, iface, method, params, invocation):
    if method == "Activate":
        counts["activate"] += 1
        save()
        if activate_fails:
            invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", "menu only")
            return
    invocation.return_value(None)


def item_prop(conn, sender, path, iface, prop):
    values = {
        "Id": GLib.Variant("s", "fake-tray"),
        "Title": GLib.Variant("s", "Fake tray app"),
        "Status": GLib.Variant("s", "Active"),
        "IconName": GLib.Variant("s", "mail-unread-symbolic"),
        "Menu": GLib.Variant("o", "/MenuBar"),
        "ItemIsMenu": GLib.Variant("b", False),
    }
    return values[prop]


def child(entry_id, label):
    props = {"label": GLib.Variant("s", label)}
    return GLib.Variant("(ia{sv}av)", (entry_id, props, []))


def menu_call(conn, sender, path, iface, method, params, invocation):
    if method == "GetLayout":
        counts["menu"] += 1
        save()
        root = (0, {"children-display": GLib.Variant("s", "submenu")}, [child(1, "Open"), child(2, "Quit")])
        invocation.return_value(GLib.Variant("(u(ia{sv}av))", (1, root)))
    elif method == "AboutToShow":
        invocation.return_value(GLib.Variant("(b)", (False,)))
    else:
        invocation.return_value(None)


def on_bus(conn, name):
    item = Gio.DBusNodeInfo.new_for_xml(ITEM_XML).interfaces[0]
    menu = Gio.DBusNodeInfo.new_for_xml(MENU_XML).interfaces[0]
    conn.register_object("/StatusNotifierItem", item, item_call, item_prop, None)
    conn.register_object("/MenuBar", menu, menu_call, None, None)
    conn.call_sync(
        "org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher", "org.kde.StatusNotifierWatcher",
        "RegisterStatusNotifierItem", GLib.Variant("(s)", (conn.get_unique_name(),)),
        None, Gio.DBusCallFlags.NONE, 2000, None,
    )
    save()


# Keep the connection referenced: when the last reference goes, GLib closes
# it and the bar (rightly) removes the icon.
CONNECTION = Gio.bus_get_sync(Gio.BusType.SESSION, None)
on_bus(CONNECTION, None)
GLib.MainLoop().run()
