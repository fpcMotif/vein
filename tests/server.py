#!/usr/bin/env python3
"""A small server for the tests: files from this folder, cookies, and a WebSocket that sends everything back."""
import base64, hashlib, http.server, os, struct, sys

class H(http.server.SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def text(self, s, *headers):
        b = s.encode(); self.send_response(200); self.send_header("content-type", "text/html; charset=utf-8"); self.send_header("content-length", str(len(b)))
        for h in headers: self.send_header(*h)
        self.end_headers(); self.wfile.write(b)
    def do_GET(self):
        p = self.path.split("?")[0]
        if p == "/echo" and "upgrade" in self.headers.get("connection", "").lower(): return self.echo()
        if p == "/cookie": return self.text(self.headers.get("cookie", ""), ("set-cookie", "seen=1; Max-Age=3600"), ("set-cookie", "secret=2; HttpOnly; Max-Age=3600"))
        if p == "/origin": return self.text(self.headers.get("origin", ""))
        super().do_GET()
    def echo(self):
        key = self.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
        self.send_response(101); self.send_header("upgrade", "websocket"); self.send_header("connection", "Upgrade")
        self.send_header("sec-websocket-accept", base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
        if self.headers.get("sec-websocket-protocol"): self.send_header("sec-websocket-protocol", self.headers["sec-websocket-protocol"].split(",")[0].strip())
        self.end_headers(); self.close_connection = True
        read = self.rfile.read
        while True:
            a, b = read(2); n = b & 127
            if n == 126: n = struct.unpack(">H", read(2))[0]
            elif n == 127: n = struct.unpack(">Q", read(8))[0]
            mask = read(4); d = read(n); d = (int.from_bytes(d, "big") ^ int.from_bytes((mask * (n // 4 + 1))[:n], "big")).to_bytes(n, "big") if n else b""
            size = bytes([n]) if n < 126 else b"\x7e" + struct.pack(">H", n) if n < 65536 else b"\x7f" + struct.pack(">Q", n)
            self.wfile.write(bytes([a]) + size + d); self.wfile.flush()
            if a & 15 == 8: return

os.chdir(os.path.dirname(os.path.abspath(__file__)))
s = http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1]) if len(sys.argv) > 1 else 0), H)
print(s.server_port, flush=True); s.serve_forever()
