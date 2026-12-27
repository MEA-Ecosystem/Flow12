# Pembantu kontrol layar Flow12: memegang satu sesi xdg-desktop-portal.
# Perintah masuk satu JSON per baris di stdin, balasan satu JSON per baris di stdout.
# argv: <file pengaturan> <local|remote> <file token>
import base64
import json
import os
import select
import struct
import sys
import time

import gi

gi.require_version("Gst", "1.0")
from gi.repository import Gio, GLib, Gst

NAME = "org.freedesktop.portal.Desktop"
PATH = "/org/freedesktop/portal/desktop"
RD = "org.freedesktop.portal.RemoteDesktop"
SC = "org.freedesktop.portal.ScreenCast"
IDLE_SECS = 120
BUTTONS = {"left": 272, "right": 273, "middle": 274}
KEYS = {"ctrl": 0xffe3, "shift": 0xffe1, "alt": 0xffe9, "super": 0xffeb, "enter": 0xff0d, "tab": 0xff09,
        "esc": 0xff1b, "backspace": 0xff08, "delete": 0xffff, "space": 0x20, "left": 0xff51, "up": 0xff52,
        "right": 0xff53, "down": 0xff54, "home": 0xff50, "end": 0xff57, "pageup": 0xff55, "pagedown": 0xff56,
        **{f"f{i}": 0xffbd + i for i in range(1, 13)}}


def keysym(char):
    if char == "\n":
        return KEYS["enter"]
    if char == "\t":
        return KEYS["tab"]
    code = ord(char)
    return code if 0x20 <= code <= 0x7e or 0xa0 <= code <= 0xff else 0x01000000 + code


class Portal:
    def __init__(self, settings_file, access, token_file):
        Gst.init(None)
        self.settings_file, self.access = settings_file, access
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        self.sender = self.bus.get_unique_name()[1:].replace(".", "_")
        self.counter = 0
        self.closed = False
        self.held = []
        self.shot = None
        if not Gst.ElementFactory.find("pipewiresrc"):
            raise RuntimeError("kurang paket: sudo apt install gstreamer1.0-pipewire gstreamer1.0-plugins-good")

        self.session = self.request(RD, "CreateSession", "(a{sv})", (), {
            "session_handle_token": GLib.Variant("s", f"flow12_{os.getpid()}")})["session_handle"]
        self.bus.signal_subscribe(NAME, "org.freedesktop.portal.Session", "Closed", self.session, None, 0,
                                  self.on_closed)
        devices = {"types": GLib.Variant("u", 3), "persist_mode": GLib.Variant("u", 2)}
        if os.path.exists(token_file):
            with open(token_file) as f:
                devices["restore_token"] = GLib.Variant("s", f.read().strip())
        self.request(RD, "SelectDevices", "(oa{sv})", (self.session,), devices)
        self.request(SC, "SelectSources", "(oa{sv})", (self.session,), {
            "types": GLib.Variant("u", 1), "cursor_mode": GLib.Variant("u", 2)})
        started = self.request(RD, "Start", "(osa{sv})", (self.session, ""), {})
        if started.get("restore_token"):
            fd = os.open(token_file, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
            with os.fdopen(fd, "w") as f:
                f.write(started["restore_token"])
        if started.get("devices", 0) & 3 != 3 or not started.get("streams"):
            raise RuntimeError("izin layar, mouse, dan keyboard tidak lengkap (aktifkan Allow Remote Interaction)")
        self.node, props = started["streams"][0]
        self.size = props.get("size")

        reply, fds = self.bus.call_with_unix_fd_list_sync(
            NAME, PATH, SC, "OpenPipeWireRemote", GLib.Variant("(oa{sv})", (self.session, {})),
            None, 0, -1, None, None)
        self.pipeline = Gst.parse_launch(
            f"pipewiresrc fd={fds.get(reply.unpack()[0])} path={self.node} ! videoconvert ! pngenc "
            "! fakesink name=out sync=false enable-last-sample=true")
        self.pipeline.set_state(Gst.State.PLAYING)

    def on_closed(self, *_):
        # Sesi ditutup dari luar (tombol stop GNOME): cabut izin supaya AI tidak membukanya lagi.
        with open(self.settings_file, "w") as f:
            json.dump({"local": False, "remote": False}, f)
        self.closed = True

    def allowed(self):
        try:
            with open(self.settings_file) as f:
                return not self.closed and bool(json.load(f).get(self.access))
        except (OSError, ValueError):
            return False

    def request(self, interface, method, signature, args, options):
        self.counter += 1
        token = f"flow12_{os.getpid()}_{self.counter}"
        options["handle_token"] = GLib.Variant("s", token)
        loop, result = GLib.MainLoop(), {}

        def on_response(*event):
            result["code"], result["data"] = event[5].unpack()
            loop.quit()

        sub = self.bus.signal_subscribe(NAME, "org.freedesktop.portal.Request", "Response",
                                        f"{PATH}/request/{self.sender}/{token}", None, 0, on_response)
        self.bus.call_sync(NAME, PATH, interface, method, GLib.Variant(signature, (*args, options)),
                           None, 0, -1, None)
        timer = GLib.timeout_add_seconds(60, loop.quit)
        loop.run()
        self.bus.signal_unsubscribe(sub)
        if "code" not in result:
            raise RuntimeError("dialog izin di komputer user tidak dijawab")
        GLib.source_remove(timer)
        if result["code"] != 0:
            raise RuntimeError("user menolak atau membatalkan izin di dialog sistem")
        return result["data"]

    def notify(self, method, signature, *args):
        self.pump()
        if not self.allowed():
            raise RuntimeError("izin kontrol layar sudah dicabut user")
        self.bus.call_sync(NAME, PATH, RD, method, GLib.Variant(signature, (self.session, {}, *args)),
                           None, 0, -1, None)

    def pump(self):
        context = GLib.MainContext.default()
        while context.iteration(False):
            pass

    def capture(self):
        time.sleep(0.6)  # beri waktu layar selesai berubah
        sink = self.pipeline.get_by_name("out")
        for attempt in range(20):
            sample = sink.get_property("last-sample")
            if sample:
                break
            if self.size:  # GNOME hanya mengirim frame kalau layar berubah
                self.move_stream(self.size[0] / 2 + attempt % 2, self.size[1] / 2)
            time.sleep(0.25)
        else:
            raise RuntimeError("tidak ada gambar dari layar")
        buffer = sample.get_buffer()
        data = buffer.extract_dup(0, buffer.get_size())
        self.shot = struct.unpack(">II", data[16:24])  # lebar dan tinggi dari header PNG
        return {"image": base64.b64encode(data).decode(), "width": self.shot[0], "height": self.shot[1]}

    def move_stream(self, x, y):
        self.notify("NotifyPointerMotionAbsolute", "(oa{sv}udd)", self.node, float(x), float(y))

    def check_point(self, x, y):
        if not self.shot:
            raise RuntimeError("panggil screen_capture dulu sebelum memakai koordinat")
        if not (0 <= x < self.shot[0] and 0 <= y < self.shot[1]):
            raise RuntimeError(f"koordinat di luar layar {self.shot[0]}x{self.shot[1]}")

    def move(self, x, y, pause=0.08):
        """Koordinat dalam piksel screenshot, diubah ke koordinat stream."""
        self.check_point(x, y)
        width, height = self.size or self.shot
        self.move_stream(x * width / self.shot[0], y * height / self.shot[1])
        time.sleep(pause)

    def button(self, code, state):
        self.notify("NotifyPointerButton", "(oa{sv}iu)", code, state)

    def key(self, sym, state):
        self.notify("NotifyKeyboardKeysym", "(oa{sv}iu)", sym, state)

    def run(self, command):
        action = command["action"]
        if action == "capture":
            return self.capture()
        if action == "click":
            code = BUTTONS[command.get("button", "left")]
            self.move(command["x"], command["y"])
            if "to_x" in command:  # seret
                x, y, to_x, to_y = command["x"], command["y"], command["to_x"], command["to_y"]
                self.check_point(to_x, to_y)  # ditolak sebelum tombol sempat ditekan
                time.sleep(0.1)
                self.button(code, 1)
                try:
                    time.sleep(0.3)  # ditahan dulu supaya dianggap seret, bukan klik
                    # Digeser bertahap: satu lompatan tidak memulai drag-and-drop.
                    for step in range(1, 31):
                        self.move(x + (to_x - x) * step / 30, y + (to_y - y) * step / 30, pause=0.02)
                    # Di Wayland tujuan baru menerima setelah ada gerakan di atasnya: digoyang dulu.
                    for step in range(12):
                        shift = (4, 0, -4, 0)[step % 4]
                        near_x = min(max(to_x + shift, 0), self.shot[0] - 1)
                        self.move(near_x, to_y, pause=0.06)
                    self.move(to_x, to_y)
                    time.sleep(0.8)  # diam sebentar sebelum dilepas
                finally:
                    # Dilepas langsung, juga kalau izin dicabut di tengah jalan.
                    self.bus.call_sync(NAME, PATH, RD, "NotifyPointerButton",
                                       GLib.Variant("(oa{sv}iu)", (self.session, {}, code, 0)), None, 0, -1, None)
            else:
                for _ in range(min(max(int(command.get("count", 1)), 1), 3)):
                    self.button(code, 1)
                    self.button(code, 0)
                    time.sleep(0.05)
        elif action == "scroll":
            self.move(command["x"], command["y"])
            steps = min(max(int(command["steps"]), -30), 30)
            self.notify("NotifyPointerAxisDiscrete", "(oa{sv}ui)",
                        1 if command.get("horizontal") else 0, steps)
        elif action == "type":
            for char in command["text"]:
                self.key(keysym(char), 1)
                self.key(keysym(char), 0)
                time.sleep(0.01)
        elif action == "key":
            names = [n.strip().lower() for n in command["keys"].split("+")]
            syms = [KEYS[n] if n in KEYS else keysym(n) if len(n) == 1 else None for n in names]
            if None in syms:
                raise RuntimeError("tombol tidak dikenal: " + command["keys"])
            pressed = []
            try:
                for sym in syms:
                    self.key(sym, 1)
                    pressed.append(sym)
            finally:
                for sym in reversed(pressed):  # dilepas walau gagal di tengah
                    self.bus.call_sync(NAME, PATH, RD, "NotifyKeyboardKeysym",
                                       GLib.Variant("(oa{sv}iu)", (self.session, {}, sym, 0)), None, 0, -1, None)
        return {}


def main():
    portal, idle = None, time.monotonic()
    buffer = b""
    while True:
        if portal:
            portal.pump()
            if not portal.allowed() or time.monotonic() - idle > IDLE_SECS:
                return  # proses selesai = sesi portal ditutup
        if b"\n" not in buffer:
            if not select.select([0], [], [], 0.5)[0]:
                continue
            chunk = os.read(0, 65536)
            if not chunk:
                return
            buffer += chunk
            continue
        line, buffer = buffer.split(b"\n", 1)
        try:
            portal = portal or Portal(*sys.argv[1:4])
            reply = {"ok": portal.run(json.loads(line))}
        except Exception as error:  # dilaporkan ke AI, bukan mematikan proses diam-diam
            reply = {"error": str(error)}
        idle = time.monotonic()
        print(json.dumps(reply), flush=True)


if __name__ == "__main__":
    main()
