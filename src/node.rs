//! Vein's native Node.js v22 runtime host (`vein run` & `vein test`).
//! Bridges `src/node.js` (compiled by JavaScriptCore) to `crate::veinkit` (pure Blood) and Tokio I/O.

use crate::jsc::{Ctx, Js, Native, Obj, Val};
use crate::veinkit::{
    self, BASE64_FORGIVING, SQLITE_OPEN_READONLY, SqliteDb, SqliteError, SqliteStep, SqliteStmt,
    SqliteType,
};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Method, Url};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};

#[cfg_attr(target_os = "macos", link(name = "JavaScriptCore", kind = "framework"))]
#[cfg_attr(target_os = "linux", link(name = "javascriptcoregtk-6.0"))]
unsafe extern "C" {
    fn JSValueIsString(c: Ctx, v: Val) -> bool;
    fn JSValueIsUndefined(c: Ctx, v: Val) -> bool;
}

/// Post-boot enhancement layered onto `node:net` and `node:http` for `allowHalfOpen` on `net.connect`
/// and full HTTP/1.1 `Agent({ keepAlive: true, maxSockets })` idle socket pooling & reuse.
const NODE_PATCH_JS: &str = r#""use strict";
(function(hooks) {
  const net = hooks.getBuiltin("net");
  const http = hooks.getBuiltin("http");
  const urlMod = hooks.getBuiltin("url");
  const { Writable } = hooks.getBuiltin("stream");

  const origConnect = net.Socket.prototype.connect;
  net.Socket.prototype.connect = function connect(...args) {
    if (args[0] && typeof args[0] === "object" && args[0].allowHalfOpen !== undefined) {
      this.allowHalfOpen = !!args[0].allowHalfOpen;
    }
    return origConnect.apply(this, args);
  };

  // Upgrade http.Agent with real keepAlive free-socket pooling and maxSockets queueing
  const OrigAgent = http.Agent;
  function ensureAgentState(ag) {
    if (!ag._veinPool) {
      ag.freeSockets = ag.freeSockets || Object.create(null);
      ag._veinPool = { active: Object.create(null), waiters: Object.create(null) };
    }
    return ag._veinPool;
  }
  OrigAgent.prototype._acquire = function _acquire(key, connectOpts, cb) {
    if (!this.keepAlive) {
      const s = new net.Socket();
      s.connect(connectOpts, () => cb(s, false));
      return s;
    }
    const pool = ensureAgentState(this);
    const freeList = this.freeSockets[key];
    while (freeList && freeList.length > 0) {
      const sock = freeList.shift();
      if (!sock.destroyed && sock.writable && sock.readable) {
        sock.ref();
        pool.active[key] = (pool.active[key] || 0) + 1;
        process.nextTick(() => cb(sock, true));
        return sock;
      }
    }
    const cur = pool.active[key] || 0;
    const max = this.maxSockets || Infinity;
    if (cur < max) {
      pool.active[key] = cur + 1;
      const s = new net.Socket();
      s.once("close", () => {
        if (!s._veinReleased) {
          s._veinReleased = true;
          pool.active[key] = Math.max(0, (pool.active[key] || 1) - 1);
          this._pumpWaiter(key);
        }
      });
      s.connect(connectOpts, () => cb(s, false));
      return s;
    }
    (pool.waiters[key] || (pool.waiters[key] = [])).push({ connectOpts, cb });
    return null;
  };
  OrigAgent.prototype._pumpWaiter = function _pumpWaiter(key) {
    const pool = ensureAgentState(this);
    const q = pool.waiters[key];
    if (!q || q.length === 0) return;
    const freeList = this.freeSockets[key];
    while (freeList && freeList.length > 0) {
      const sock = freeList.shift();
      if (!sock.destroyed && sock.writable && sock.readable) {
        const w = q.shift();
        sock.ref();
        pool.active[key] = (pool.active[key] || 0) + 1;
        process.nextTick(() => w.cb(sock, true));
        return;
      }
    }
    const cur = pool.active[key] || 0;
    if (cur < (this.maxSockets || Infinity) && q.length > 0) {
      const w = q.shift();
      this._acquire(key, w.connectOpts, w.cb);
    }
  };
  OrigAgent.prototype._release = function _release(key, sock) {
    if (!this.keepAlive) return;
    const pool = ensureAgentState(this);
    pool.active[key] = Math.max(0, (pool.active[key] || 1) - 1);
    if (sock.destroyed || !sock.writable || !sock.readable) {
      sock._veinReleased = true;
      this._pumpWaiter(key);
      return;
    }
    const q = pool.waiters[key];
    if (q && q.length > 0) {
      const w = q.shift();
      pool.active[key] = (pool.active[key] || 0) + 1;
      process.nextTick(() => w.cb(sock, true));
      return;
    }
    sock.unref();
    (this.freeSockets[key] || (this.freeSockets[key] = [])).push(sock);
  };
  OrigAgent.prototype.destroy = function destroy() {
    if (this.freeSockets) {
      for (const k of Object.keys(this.freeSockets)) {
        for (const s of this.freeSockets[k].splice(0)) s.destroy();
      }
    }
    if (this._veinPool) {
      this._veinPool.waiters = Object.create(null);
      this._veinPool.active = Object.create(null);
    }
  };

  // HTTP response parser supporting single-response detachment for keep-alive socket reuse
  function findCrlfCrlf(b) {
    for (let i = 0; i + 3 < b.length; i++) if (b[i] === 13 && b[i + 1] === 10 && b[i + 2] === 13 && b[i + 3] === 10) return i;
    return -1;
  }
  function findCrlf(b) {
    for (let i = 0; i + 1 < b.length; i++) if (b[i] === 13 && b[i + 1] === 10) return i;
    return -1;
  }
  function parseHeaders(lines) {
    const headers = Object.create(null), rawHeaders = [];
    for (const line of lines) {
      const col = line.indexOf(":"); if (col <= 0) continue;
      const rn = line.slice(0, col).trim(), val = line.slice(col + 1).trim();
      rawHeaders.push(rn, val);
      const low = rn.toLowerCase();
      if (low === "set-cookie") (headers[low] || (headers[low] = [])).push(val);
      else if (low === "cookie") headers[low] = headers[low] !== undefined ? headers[low] + "; " + val : val;
      else if (headers[low] !== undefined) {
        if (!["content-length", "content-type", "host", "authorization", "user-agent", "location"].includes(low)) headers[low] += ", " + val;
      } else headers[low] = val;
    }
    return { headers, rawHeaders };
  }

  function attachOneResponseParser(socket, isHead, onResponse, onComplete) {
    let buf = Buffer.alloc(0), state = "head", msg = null, remLen = 0, finished = false;
    const detach = () => {
      socket.removeListener("data", onData);
      socket.removeListener("end", onEnd);
    };
    const finishMsg = (canReuse) => {
      if (finished) return;
      finished = true;
      detach();
      if (buf.length > 0 && canReuse) socket.unshift(buf);
      if (msg) { const m = msg; msg = null; m.complete = true; m.push(null); }
      onComplete(canReuse);
    };
    const step = () => {
      for (;;) {
        if (state === "head") {
          const hEnd = findCrlfCrlf(buf); if (hEnd < 0) return;
          const headText = buf.subarray(0, hEnd).toString("latin1");
          buf = buf.subarray(hEnd + 4);
          const lines = headText.split("\r\n"), first = lines.shift() || "";
          const m = /^HTTP\/(\d+)\.(\d+)\s+(\d{3})(?:\s+(.*))?$/.exec(first);
          if (!m) { detach(); socket.destroy(new Error("Malformed HTTP status line")); return; }
          const { headers, rawHeaders } = parseHeaders(lines);
          msg = new http.IncomingMessage(socket);
          msg.httpVersionMajor = +m[1]; msg.httpVersionMinor = +m[2]; msg.httpVersion = m[1] + "." + m[2];
          msg.statusCode = +m[3]; msg.statusMessage = m[4] !== undefined ? m[4] : (http.STATUS_CODES[msg.statusCode] || "");
          msg.headers = headers; msg.rawHeaders = rawHeaders;
          const serverClose = /^close$/i.test(headers.connection || "") || msg.httpVersion === "1.0";
          msg._canReuse = !serverClose;
          const noBody = (msg.statusCode >= 100 && msg.statusCode < 200) || msg.statusCode === 204 || msg.statusCode === 304 || isHead;
          if (noBody) { onResponse(msg); finishMsg(msg._canReuse); return; }
          if (headers["transfer-encoding"] && /chunked/i.test(headers["transfer-encoding"])) { state = "chunkSize"; onResponse(msg); continue; }
          if (headers["content-length"] !== undefined) {
            remLen = parseInt(headers["content-length"], 10) || 0;
            onResponse(msg);
            if (remLen === 0) { finishMsg(msg._canReuse); return; }
            state = "fixed"; continue;
          }
          state = "eof"; onResponse(msg); continue;
        }
        if (state === "fixed") {
          if (buf.length === 0) return;
          const take = Math.min(buf.length, remLen);
          msg.push(Buffer.from(buf.subarray(0, take)));
          buf = buf.subarray(take); remLen -= take;
          if (remLen === 0) { finishMsg(msg._canReuse); return; }
          continue;
        }
        if (state === "chunkSize") {
          const lf = findCrlf(buf); if (lf < 0) return;
          const sz = parseInt(buf.subarray(0, lf).toString("ascii").split(";")[0].trim(), 16);
          if (Number.isNaN(sz) || sz < 0) { detach(); socket.destroy(new Error("Invalid chunk size")); return; }
          buf = buf.subarray(lf + 2);
          if (sz === 0) { state = "chunkEnd"; continue; }
          remLen = sz; state = "chunkData"; continue;
        }
        if (state === "chunkEnd") {
          if (buf.length >= 2 && buf[0] === 13 && buf[1] === 10) { buf = buf.subarray(2); finishMsg(msg._canReuse); return; }
          const tEnd = findCrlfCrlf(buf); if (tEnd < 0) return;
          buf = buf.subarray(tEnd + 4); finishMsg(msg._canReuse); return;
        }
        if (state === "chunkData") {
          if (buf.length === 0) return;
          if (remLen > 0) {
            const take = Math.min(buf.length, remLen);
            msg.push(Buffer.from(buf.subarray(0, take)));
            buf = buf.subarray(take); remLen -= take;
            if (remLen > 0) return;
          }
          if (buf.length < 2) return;
          buf = buf.subarray(2); state = "chunkSize"; continue;
        }
        if (state === "eof") {
          if (buf.length === 0) return;
          msg.push(Buffer.from(buf)); buf = Buffer.alloc(0); return;
        }
      }
    };
    const onData = (c) => { buf = buf.length === 0 ? c : Buffer.concat([buf, c]); step(); };
    const onEnd = () => {
      if (finished) return;
      if (msg && state === "eof") finishMsg(false);
      else if (msg && !msg.complete) { detach(); msg.aborted = true; msg.destroy(Object.assign(new Error("socket hang up"), { code: "ECONNRESET" })); }
    };
    socket.on("data", onData);
    socket.on("end", onEnd);
    return detach;
  }

  class PooledClientRequest extends Writable {
    constructor(input, options, cb, defaultTls = false) {
      super({ autoDestroy: false });
      if (typeof input === "string") input = new URL(input);
      if (input instanceof URL) {
        const uOpts = urlMod.urlToHttpOptions(input);
        if (typeof options === "function") { cb = options; options = uOpts; }
        else options = { ...uOpts, ...options };
      } else {
        if (typeof options === "function") cb = options;
        options = { ...input };
      }
      const isTls = defaultTls || options.protocol === "https:";
      const host = options.hostname || (options.host ? String(options.host).split(":")[0] : "localhost");
      const port = options.port !== undefined ? +options.port : (options.host && String(options.host).includes(":") ? +String(options.host).split(":")[1] : (isTls ? 443 : 80));
      const agent = options.agent === undefined ? http.globalAgent : options.agent;
      const usePool = !!(agent && agent.keepAlive);

      this.socket = this.connection = null;
      this._headers = new Map();
      this.headersSent = false;
      this._chunked = false;
      this.method = (options.method ? String(options.method) : "GET").toUpperCase();
      this.path = options.path || (options.pathname || "/") + (options.search || "");
      this.host = host;
      this.protocol = isTls ? "https:" : "http:";
      this.aborted = false;
      this._bodyChunks = [];
      this._connected = false;
      this._endCalled = false;

      if (options.headers) {
        for (const k of Object.keys(options.headers)) if (options.headers[k] !== undefined) this.setHeader(k, options.headers[k]);
      }
      if (!this.hasHeader("host")) {
        const defP = isTls ? 443 : 80;
        this.setHeader("Host", port && port !== defP ? host + ":" + port : host);
      }
      if (options.auth && !this.hasHeader("authorization")) {
        this.setHeader("Authorization", "Basic " + Buffer.from(String(options.auth)).toString("base64"));
      }
      if (!this.hasHeader("connection")) this.setHeader("Connection", usePool ? "keep-alive" : "close");
      if (typeof cb === "function") this.once("response", cb);

      if (options.signal) {
        if (options.signal.aborted) process.nextTick(() => this.destroy(options.signal.reason));
        else options.signal.addEventListener("abort", () => this.destroy(options.signal.reason), { once: true });
      }

      const poolKey = host + ":" + port + ":" + (isTls ? "1" : "0");
      const connectOpts = { host, port, tls: isTls, servername: options.servername || host };
      const bindSocket = (sock) => {
        if (this.destroyed || this.aborted) {
          if (usePool) agent._release(poolKey, sock); else sock.destroy();
          return;
        }
        this.socket = this.connection = sock;
        if (options.timeout) sock.setTimeout(options.timeout, () => this.emit("timeout"));
        let gotResponse = false, released = false;
        const onErr = (err) => this.emit("error", err);
        const onClose = () => {
          if (!gotResponse && !this.destroyed && !this.aborted) this.emit("error", Object.assign(new Error("socket hang up"), { code: "ECONNRESET" }));
          this.emit("close");
        };
        sock.on("error", onErr);
        sock.on("close", onClose);
        this._detachParser = attachOneResponseParser(
          sock,
          this.method === "HEAD",
          (res) => { gotResponse = true; this.res = res; this.emit("response", res); },
          (canReuse) => {
            if (released) return;
            released = true;
            sock.removeListener("error", onErr);
            sock.removeListener("close", onClose);
            if (usePool && canReuse && !/^close$/i.test(String(this.getHeader("connection") || ""))) {
              agent._release(poolKey, sock);
            } else if (!sock.destroyed) {
              sock.end();
            }
          }
        );
        this._connected = true;
        this.emit("socket", sock);
        this._flushToSocket();
      };

      if (agent && typeof agent._acquire === "function") agent._acquire(poolKey, connectOpts, (sock) => bindSocket(sock));
      else { const s = new net.Socket(); s.connect(connectOpts, () => bindSocket(s)); }
    }
    setHeader(name, value) {
      if (this.headersSent) throw Object.assign(new Error("Cannot set headers after they are sent"), { code: "ERR_HTTP_HEADERS_SENT" });
      this._headers.set(String(name).toLowerCase(), [String(name), value]);
      return this;
    }
    getHeader(name) { const e = this._headers.get(String(name).toLowerCase()); return e ? e[1] : undefined; }
    getHeaders() { const o = Object.create(null); for (const [k, [, v]] of this._headers) o[k] = v; return o; }
    getHeaderNames() { return [...this._headers.keys()]; }
    hasHeader(name) { return this._headers.has(String(name).toLowerCase()); }
    removeHeader(name) { if (this.headersSent) throw Object.assign(new Error("Headers sent"), { code: "ERR_HTTP_HEADERS_SENT" }); this._headers.delete(String(name).toLowerCase()); }
    flushHeaders() { this._forceFlushHead = true; if (this._connected) this._flushToSocket(); }
    abort() { this.aborted = true; this.destroy(); }
    setTimeout(ms, cb) { if (this.socket) this.socket.setTimeout(ms, cb); return this; }
    setNoDelay(v) { if (this.socket) this.socket.setNoDelay(v); return this; }
    setSocketKeepAlive(e, d) { if (this.socket) this.socket.setKeepAlive(e, d); return this; }
    _serializeHeaderLines() {
      let s = "";
      for (const [, [orig, val]] of this._headers) {
        if (Array.isArray(val)) for (const item of val) s += orig + ": " + String(item) + "\r\n";
        else s += orig + ": " + String(val) + "\r\n";
      }
      return s + "\r\n";
    }
    _buildReqHead(knownBodyLen) {
      if (this.headersSent) return Buffer.alloc(0);
      const canHaveBody = this.method !== "GET" && this.method !== "HEAD" && (knownBodyLen === null || knownBodyLen > 0 || this.hasHeader("content-length") || this.hasHeader("transfer-encoding"));
      if (this.hasHeader("transfer-encoding")) this._chunked = /chunked/i.test(String(this.getHeader("transfer-encoding")));
      else if (!this.hasHeader("content-length")) {
        if (knownBodyLen !== null) { if (canHaveBody || knownBodyLen > 0) this.setHeader("Content-Length", String(knownBodyLen)); this._chunked = false; }
        else if (canHaveBody) { this.setHeader("Transfer-Encoding", "chunked"); this._chunked = true; }
      }
      this.headersSent = true;
      return Buffer.from(this.method + " " + this.path + " HTTP/1.1\r\n" + this._serializeHeaderLines());
    }
    _flushToSocket() {
      if (!this._connected || this.destroyed || !this.socket) return;
      if (!this.headersSent) {
        if (this._endCalled) {
          const body = this._bodyChunks.length ? Buffer.concat(this._bodyChunks) : Buffer.alloc(0);
          this._bodyChunks = [];
          const head = this._buildReqHead(body.length);
          if (this._chunked) {
            const parts = [head];
            if (body.length) parts.push(Buffer.from(body.length.toString(16) + "\r\n"), body, Buffer.from("\r\n"));
            parts.push(Buffer.from("0\r\n\r\n"));
            this.socket.write(Buffer.concat(parts));
          } else this.socket.write(body.length ? Buffer.concat([head, body]) : head);
          return;
        }
        if (this._bodyChunks.length > 0 || this._forceFlushHead) this.socket.write(this._buildReqHead(null));
        else return;
      }
      while (this._bodyChunks.length > 0) {
        const c = this._bodyChunks.shift(); if (c.length === 0) continue;
        if (this._chunked) this.socket.write(Buffer.concat([Buffer.from(c.length.toString(16) + "\r\n"), c, Buffer.from("\r\n")]));
        else this.socket.write(c);
      }
      if (this._endCalled && !this._sentChunkEnd) {
        this._sentChunkEnd = true;
        if (this._chunked) this.socket.write("0\r\n\r\n");
      }
    }
    _write(chunk, enc, cb) {
      this._bodyChunks.push(typeof chunk === "string" ? Buffer.from(chunk, enc) : chunk);
      if (this._connected) this._flushToSocket();
      cb(null);
    }
    _final(cb) { this._endCalled = true; if (this._connected) this._flushToSocket(); cb(null); }
    _destroy(err, cb) {
      if (this._detachParser) { this._detachParser(); this._detachParser = null; }
      if (this.socket && !this.socket.destroyed) this.socket.destroy(err);
      cb(err);
    }
  }

  http.ClientRequest = PooledClientRequest;
  http.request = (u, o, cb) => new PooledClientRequest(u, o, cb, false);
  http.get = (u, o, cb) => { const r = http.request(u, o, cb); r.end(); return r; };
  http._makeHttpsRequest = (u, o, cb) => new PooledClientRequest(u, o, cb, true);
})
"#;

// ============================================================================
// Event Loop & Host State
// ============================================================================

#[derive(Clone, Debug)]
struct SysErr {
    code: &'static str,
    syscall: &'static str,
    path: Option<String>,
    message: String,
}

enum HostEvent {
    IoDone {
        req_id: u32,
        err: Option<SysErr>,
        bytes: usize,
    },
    NetAccept {
        srv_id: u32,
        sock_id: u32,
        r_addr: String,
        r_port: u16,
        l_addr: String,
        l_port: u16,
    },
    NetConnect {
        sock_id: u32,
        l_addr: String,
        l_port: u16,
        r_addr: String,
        r_port: u16,
        err: Option<String>,
    },
    NetData {
        sock_id: u32,
        data: Vec<u8>,
    },
    NetClose {
        sock_id: u32,
        err: Option<String>,
    },
    FetchReply {
        req_id: u32,
        status: i32,
        url: String,
        headers: String,
        body: Vec<u8>,
        err: Option<String>,
    },
    WsEvent {
        ws_id: u32,
        what: u32,
        code: u16,
        text: String,
        binary: Option<Vec<u8>>,
    },
    ProcData {
        proc_id: u32,
        fd: u32,
        data: Vec<u8>,
    },
    ProcExit {
        proc_id: u32,
        status: Option<i32>,
        signal: Option<String>,
        err: Option<String>,
    },
}

enum TcpCmd {
    Write { data: Vec<u8>, req_id: u32 },
    HalfClose,
    Destroy,
}

struct TcpHandle {
    tx: UnboundedSender<TcpCmd>,
    reader_abort: AbortHandle,
}

struct ChildHandle {
    pid: u32,
    stdin_tx: Option<UnboundedSender<Option<Vec<u8>>>>,
}

struct SqliteStmtEntry {
    db_id: u32,
    stmt: SqliteStmt,
    param_count: u32,
    param_names: Vec<Option<String>>,
    col_names: Vec<String>,
}

struct Host {
    started: Instant,
    time_origin_ms: f64,
    tx: Sender<HostEvent>,
    rt: OnceLock<tokio::runtime::Runtime>,
    http_client: OnceLock<Client>,
    ws_client: OnceLock<Client>,
    env: RwLock<BTreeMap<String, String>>,
    fds: Mutex<HashMap<i32, Arc<File>>>,
    tcp_servers: Mutex<HashMap<u32, oneshot::Sender<()>>>,
    tcp_sockets: Mutex<HashMap<u32, TcpHandle>>,
    next_accepted_sock_id: AtomicU32,
    ws_senders: Mutex<HashMap<u32, UnboundedSender<Message>>>,
    procs: Mutex<HashMap<u32, ChildHandle>>,
    sqlite_dbs: Mutex<HashMap<u32, SqliteDb>>,
    sqlite_stmts: Mutex<HashMap<u32, SqliteStmtEntry>>,
    next_sql_id: AtomicU32,
}

impl Host {
    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime")
        })
    }

    fn http_client(&self) -> &Client {
        self.http_client.get_or_init(|| {
            Client::builder()
                .user_agent(concat!("vein/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("http client")
        })
    }

    fn ws_client(&self) -> &Client {
        self.ws_client.get_or_init(|| {
            Client::builder()
                .http1_only()
                .user_agent(concat!("vein/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("ws client")
        })
    }
}

thread_local! {
    static CURRENT_HOST: RefCell<Option<Arc<Host>>> = const { RefCell::new(None) };
}

fn host() -> Arc<Host> {
    CURRENT_HOST.with(|h| h.borrow().as_ref().expect("Node host not active").clone())
}

fn with_host<R>(f: impl FnOnce(&Host) -> R) -> R {
    CURRENT_HOST.with(|h| f(h.borrow().as_ref().expect("Node host not active")))
}

// ============================================================================
// POSIX / IO Error Mapping & JSC Error Construction
// ============================================================================

fn errno_to_code(errno: i32) -> &'static str {
    match errno {
        libc::ENOENT => "ENOENT",
        libc::EEXIST => "EEXIST",
        libc::EISDIR => "EISDIR",
        libc::ENOTDIR => "ENOTDIR",
        libc::EACCES => "EACCES",
        libc::EPERM => "EPERM",
        libc::EBADF => "EBADF",
        libc::EINVAL => "EINVAL",
        libc::ENOTEMPTY => "ENOTEMPTY",
        libc::EPIPE => "EPIPE",
        libc::EAGAIN => "EAGAIN",
        libc::EBUSY => "EBUSY",
        libc::EXDEV => "EXDEV",
        libc::ELOOP => "ELOOP",
        libc::ENAMETOOLONG => "ENAMETOOLONG",
        libc::ENOSPC => "ENOSPC",
        libc::EROFS => "EROFS",
        libc::EMFILE => "EMFILE",
        libc::ENFILE => "ENFILE",
        libc::ESRCH => "ESRCH",
        libc::ECONNREFUSED => "ECONNREFUSED",
        libc::ECONNRESET => "ECONNRESET",
        libc::ECONNABORTED => "ECONNABORTED",
        libc::EADDRINUSE => "EADDRINUSE",
        libc::EADDRNOTAVAIL => "EADDRNOTAVAIL",
        libc::ETIMEDOUT => "ETIMEDOUT",
        libc::ENOTCONN => "ENOTCONN",
        _ => "EIO",
    }
}

fn io_err_code(err: &io::Error) -> &'static str {
    if let Some(os) = err.raw_os_error() {
        return errno_to_code(os);
    }
    match err.kind() {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::PermissionDenied => "EACCES",
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::InvalidInput => "EINVAL",
        io::ErrorKind::BrokenPipe => "EPIPE",
        io::ErrorKind::ConnectionRefused => "ECONNREFUSED",
        io::ErrorKind::ConnectionReset => "ECONNRESET",
        io::ErrorKind::ConnectionAborted => "ECONNABORTED",
        io::ErrorKind::AddrInUse => "EADDRINUSE",
        io::ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
        io::ErrorKind::TimedOut => "ETIMEDOUT",
        io::ErrorKind::WouldBlock => "EAGAIN",
        _ => "EIO",
    }
}

fn make_js_error(
    js: Js,
    class: &str,
    msg: &str,
    code: Option<&str>,
    syscall: Option<&str>,
    path: Option<&str>,
) -> Val {
    let ctor = js.get(js.global(), class);
    let err = js.call(ctor, &[js.str(msg)]).unwrap_or_else(|_| js.str(msg));
    if let Some(c) = code {
        js.set(err as Obj, "code", js.str(c));
    }
    if let Some(sc) = syscall {
        js.set(err as Obj, "syscall", js.str(sc));
    }
    if let Some(p) = path {
        js.set(err as Obj, "path", js.str(p));
    }
    err
}

fn throw_io(js: Js, exc: *mut Val, syscall: &'static str, path: Option<&str>, err: io::Error) -> Val {
    let code = io_err_code(&err);
    let msg = match path {
        Some(p) => format!("{code}: {err}, {syscall} '{p}'"),
        None => format!("{code}: {err}, {syscall}"),
    };
    unsafe {
        *exc = make_js_error(js, "Error", &msg, Some(code), Some(syscall), path);
    }
    js.undefined()
}

fn throw_code(js: Js, exc: *mut Val, class: &str, code: &str, msg: &str) -> Val {
    unsafe {
        *exc = make_js_error(js, class, msg, Some(code), None, None);
    }
    js.undefined()
}

fn throw_sqlite(js: Js, exc: *mut Val, err: SqliteError) -> Val {
    let e = make_js_error(js, "Error", &err.to_string(), Some("ERR_SQLITE_ERROR"), None, None);
    js.set(e as Obj, "errcode", js.num(err.code as f64));
    unsafe {
        *exc = e;
    }
    js.undefined()
}

fn idna_host(h: &str) -> Option<String> {
    if h.is_empty() || h.starts_with('[') || h.is_ascii() {
        return Some(h.to_string());
    }
    veinkit::idna_to_ascii(h)
}

fn pre_idna_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| c <= ' ');
    if trimmed.is_ascii() {
        return Some(trimmed.to_string());
    }
    let (scheme_prefix, after_scheme, is_special) =
        if let Some(colon) = trimmed.find(':')
            && colon > 0
            && trimmed.as_bytes()[0].is_ascii_alphabetic()
            && trimmed[..colon]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            let sc = trimmed[..colon].to_ascii_lowercase();
            let special = matches!(sc.as_str(), "http" | "https" | "ws" | "wss" | "ftp" | "file");
            (&trimmed[..=colon], &trimmed[colon + 1..], special)
        } else {
            ("", trimmed, true)
        };

    let bytes = after_scheme.as_bytes();
    let is_slash = |b: u8| b == b'/' || (is_special && b == b'\\');
    if bytes.len() < 2 || !is_slash(bytes[0]) || !is_slash(bytes[1]) {
        return Some(trimmed.to_string());
    }
    let slashes = &after_scheme[..2];
    let rest = &after_scheme[2..];
    let auth_end = rest
        .find(|c: char| c == '/' || c == '?' || c == '#' || (is_special && c == '\\'))
        .unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(auth_end);
    if auth.is_ascii() {
        return Some(trimmed.to_string());
    }
    let (userinfo_prefix, host_port) = match auth.rfind('@') {
        Some(at) => (&auth[..=at], &auth[at + 1..]),
        None => ("", auth),
    };
    let (host_part, port_suffix) = if host_port.starts_with('[') {
        match host_port.find(']') {
            Some(close) => (&host_port[..=close], &host_port[close + 1..]),
            None => return None,
        }
    } else {
        match host_port.find(':') {
            Some(col) => (&host_port[..col], &host_port[col..]),
            None => (host_port, ""),
        }
    };
    let ascii_host = idna_host(host_part)?;
    Some(format!(
        "{scheme_prefix}{slashes}{userinfo_prefix}{ascii_host}{port_suffix}{tail}"
    ))
}

fn url_parts(js: Js, u: &Url) -> Val {
    let q = |s: Option<&str>, c: char| {
        s.filter(|s| !s.is_empty())
            .map_or_else(String::new, |s| format!("{c}{s}"))
    };
    let host_s = u.host_str().unwrap_or("");
    let port = u.port().map_or_else(String::new, |p| p.to_string());
    let full = if port.is_empty() {
        host_s.to_string()
    } else {
        format!("{host_s}:{port}")
    };
    js.array(
        &[
            u.as_str(),
            &format!("{}:", u.scheme()),
            u.username(),
            u.password().unwrap_or(""),
            &full,
            host_s,
            &port,
            u.path(),
            &q(u.query(), '?'),
            &q(u.fragment(), '#'),
            &u.origin().ascii_serialization(),
        ]
        .map(|s| js.str(s)),
    )
}

fn signal_name(sig: i32) -> &'static str {
    match sig {
        libc::SIGHUP => "SIGHUP",
        libc::SIGINT => "SIGINT",
        libc::SIGQUIT => "SIGQUIT",
        libc::SIGILL => "SIGILL",
        libc::SIGTRAP => "SIGTRAP",
        libc::SIGABRT => "SIGABRT",
        libc::SIGBUS => "SIGBUS",
        libc::SIGFPE => "SIGFPE",
        libc::SIGKILL => "SIGKILL",
        libc::SIGUSR1 => "SIGUSR1",
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGUSR2 => "SIGUSR2",
        libc::SIGPIPE => "SIGPIPE",
        libc::SIGALRM => "SIGALRM",
        libc::SIGTERM => "SIGTERM",
        _ => "SIGTERM",
    }
}

fn fill_stat_box(meta: &fs::Metadata, out: &mut [f64]) {
    if out.len() < 15 {
        return;
    }
    let ft = meta.file_type();
    let kind = if ft.is_file() {
        1.0
    } else if ft.is_dir() {
        2.0
    } else if ft.is_symlink() {
        3.0
    } else if ft.is_fifo() {
        4.0
    } else if ft.is_socket() {
        5.0
    } else if ft.is_char_device() {
        6.0
    } else if ft.is_block_device() {
        7.0
    } else {
        0.0
    };
    let atime_ms = meta.atime() as f64 * 1000.0 + (meta.atime_nsec() as f64 / 1e6);
    let mtime_ms = meta.mtime() as f64 * 1000.0 + (meta.mtime_nsec() as f64 / 1e6);
    let ctime_ms = meta.ctime() as f64 * 1000.0 + (meta.ctime_nsec() as f64 / 1e6);
    let birth_ms = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(ctime_ms, |d| d.as_secs_f64() * 1000.0);

    out[0] = meta.dev() as f64;
    out[1] = meta.ino() as f64;
    out[2] = meta.mode() as f64;
    out[3] = meta.nlink() as f64;
    out[4] = meta.uid() as f64;
    out[5] = meta.gid() as f64;
    out[6] = meta.rdev() as f64;
    out[7] = meta.len() as f64;
    out[8] = meta.blksize() as f64;
    out[9] = meta.blocks() as f64;
    out[10] = atime_ms;
    out[11] = mtime_ms;
    out[12] = ctime_ms;
    out[13] = birth_ms;
    out[14] = kind;
}

fn spawn_tcp_tasks(host_arc: &Arc<Host>, sock_id: u32, stream: tokio::net::TcpStream) {
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();
    let (cmd_tx, mut cmd_rx) = unbounded_channel::<TcpCmd>();

    let tx_r = host_arc.tx.clone();
    let host_w = host_arc.clone();
    let reader_join = host_arc.rt().spawn(async move {
        let mut buf = [0u8; 32768];
        loop {
            match reader.read(&mut buf).await {
                Ok(0) => {
                    let _ = tx_r.send(HostEvent::NetData {
                        sock_id,
                        data: Vec::new(),
                    });
                    break;
                }
                Ok(n) => {
                    let _ = tx_r.send(HostEvent::NetData {
                        sock_id,
                        data: buf[..n].to_vec(),
                    });
                }
                Err(e) => {
                    let _ = tx_r.send(HostEvent::NetClose {
                        sock_id,
                        err: Some(format!("{}: {e}", io_err_code(&e))),
                    });
                    break;
                }
            }
        }
    });
    let reader_abort = reader_join.abort_handle();

    let tx_w = host_arc.tx.clone();
    host_arc.rt().spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            match cmd {
                TcpCmd::Write { data, req_id } => match writer.write_all(&data).await {
                    Ok(()) => {
                        let _ = tx_w.send(HostEvent::IoDone {
                            req_id,
                            err: None,
                            bytes: data.len(),
                        });
                    }
                    Err(e) => {
                        let _ = tx_w.send(HostEvent::IoDone {
                            req_id,
                            err: Some(SysErr {
                                code: io_err_code(&e),
                                syscall: "write",
                                path: None,
                                message: e.to_string(),
                            }),
                            bytes: 0,
                        });
                        break;
                    }
                },
                TcpCmd::HalfClose => {
                    let _ = writer.shutdown().await;
                }
                TcpCmd::Destroy => {
                    break;
                }
            }
        }
        host_w.tcp_sockets.lock().unwrap().remove(&sock_id);
    });

    host_arc
        .tcp_sockets
        .lock()
        .unwrap()
        .insert(sock_id, TcpHandle { tx: cmd_tx, reader_abort });
}

fn collect_readdir(
    root: &Path,
    cur: &Path,
    rel_prefix: &str,
    with_types: bool,
    recursive: bool,
    out_names: &mut Vec<String>,
    out_triples: &mut Vec<(String, String, i32)>,
) -> io::Result<()> {
    let rd = fs::read_dir(cur)?;
    for entry in rd {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let ft = entry.file_type()?;
        let kind = if ft.is_file() {
            1
        } else if ft.is_dir() {
            2
        } else if ft.is_symlink() {
            3
        } else if ft.is_fifo() {
            4
        } else if ft.is_socket() {
            5
        } else if ft.is_char_device() {
            6
        } else if ft.is_block_device() {
            7
        } else {
            0
        };
        let rel = if rel_prefix.is_empty() {
            name.clone()
        } else {
            format!("{rel_prefix}/{name}")
        };
        if with_types {
            out_triples.push((name, cur.to_string_lossy().into_owned(), kind));
        } else {
            out_names.push(rel.clone());
        }
        if recursive && ft.is_dir() {
            let _ = collect_readdir(
                root,
                &entry.path(),
                &rel,
                with_types,
                true,
                out_names,
                out_triples,
            );
        }
    }
    Ok(())
}

// ============================================================================
// SQLite Parameter Binding & Row Reading Helpers
// ============================================================================

fn bind_one_sqlite_val(js: Js, stmt: &SqliteStmt, idx: u32, v: Val) -> Result<(), SqliteError> {
    if js.is_nullish(v) {
        return stmt.bind_null(idx);
    }
    if js.is_num(v) {
        let n = js.to_num(v);
        if n.is_finite()
            && n.fract() == 0.0
            && (-9007199254740991.0..=9007199254740991.0).contains(&n)
            && !(n == 0.0 && n.is_sign_negative())
        {
            return stmt.bind_int(idx, n as i64);
        }
        return stmt.bind_double(idx, n);
    }
    if unsafe { JSValueIsString(js.0, v) } {
        return js.with_utf8(v, |b| match std::str::from_utf8(b) {
            Ok(s) => stmt.bind_text(idx, s),
            Err(_) => stmt.bind_text(idx, &String::from_utf8_lossy(b)),
        });
    }
    // Either `{ __bigint: "..." }` or a `Uint8Array`
    let bi = js.get(v as Obj, "__bigint");
    if !unsafe { JSValueIsUndefined(js.0, bi) } && !js.is_nullish(bi) {
        let s = js.to_string(bi);
        let parsed: i64 = s.parse().map_err(|_| SqliteError {
            code: -1,
            message: format!("BigInt value out of 64-bit SQLite range: {s}"),
        })?;
        return stmt.bind_int(idx, parsed);
    }
    let bytes = unsafe { js.view::<u8>(v) };
    stmt.bind_blob(idx, bytes)
}

fn bind_sqlite_params(
    js: Js,
    entry: &SqliteStmtEntry,
    pos_arr: Val,
    named_obj: Val,
) -> Result<(), SqliteError> {
    let stmt = &entry.stmt;
    stmt.reset()?;
    let pcount = entry.param_count;
    if pcount == 0 {
        return Ok(());
    }
    let has_named = !js.is_nullish(named_obj);
    let pos_len = if js.is_nullish(pos_arr) {
        0usize
    } else {
        js.to_num(js.get(pos_arr as Obj, "length")) as usize
    };

    // Fast path: purely positional bindings — no clear_bindings() or param_name() needed!
    if !has_named {
        let pos_obj = pos_arr as Obj;
        for slot in 1..=pcount {
            let idx = (slot - 1) as usize;
            if idx < pos_len {
                bind_one_sqlite_val(js, stmt, slot, js.get_index(pos_obj, idx as u32))?;
            } else {
                stmt.bind_null(slot)?;
            }
        }
        return Ok(());
    }

    let mut pos_idx = 0usize;
    let pos_obj = pos_arr as Obj;
    let named_o = named_obj as Obj;
    for slot in 1..=pcount {
        if let Some(Some(pname)) = entry.param_names.get((slot - 1) as usize) {
            let val = js.get(named_o, pname);
            if !unsafe { JSValueIsUndefined(js.0, val) } {
                bind_one_sqlite_val(js, stmt, slot, val)?;
                continue;
            }
        }
        if pos_idx < pos_len {
            let val = js.get_index(pos_obj, pos_idx as u32);
            pos_idx += 1;
            bind_one_sqlite_val(js, stmt, slot, val)?;
        } else {
            stmt.bind_null(slot)?;
        }
    }
    Ok(())
}

fn read_sqlite_row_into(
    js: Js,
    stmt: &SqliteStmt,
    ncols: u32,
    bigints: bool,
    mut types_out: Option<&mut Vec<i32>>,
    vals_out: &mut Vec<Val>,
) -> Result<(), SqliteError> {
    for col in 0..ncols {
        match stmt.column_type(col)? {
            SqliteType::Integer => {
                if let Some(t) = types_out.as_deref_mut() {
                    t.push(1);
                }
                let iv = stmt.column_int(col);
                if bigints {
                    vals_out.push(js.ascii_str(iv.to_string().as_bytes()));
                } else {
                    vals_out.push(js.num(iv as f64));
                }
            }
            SqliteType::Float => {
                if let Some(t) = types_out.as_deref_mut() {
                    t.push(2);
                }
                vals_out.push(js.num(stmt.column_double(col)));
            }
            SqliteType::Text => {
                if let Some(t) = types_out.as_deref_mut() {
                    t.push(3);
                }
                let s = stmt.column_text(col)?;
                vals_out.push(js.str_from_utf8_bytes(s.as_bytes()));
            }
            SqliteType::Blob => {
                if let Some(t) = types_out.as_deref_mut() {
                    t.push(4);
                }
                let b = stmt.column_blob(col)?;
                vals_out.push(js.bytes(&b));
            }
            SqliteType::Null => {
                if let Some(t) = types_out.as_deref_mut() {
                    t.push(5);
                }
                vals_out.push(js.null());
            }
        }
    }
    Ok(())
}

// ============================================================================
// Native `__vein_node` Callbacks (`NATIVE_NODE`)
// ============================================================================

type Args<'a> = &'a [Val];

macro_rules! native_node {
    ($($name:literal => |$js:ident, $a:ident, $exc:ident| $body:expr;)*) => {
        const NATIVE_NODE: &[(&str, Native)] = &[$(($name, {
            unsafe extern "C" fn f(c: Ctx, _: Obj, _: Obj, n: usize, a: *const Val, exc: *mut Val) -> Val {
                let $js = Js(c);
                let mut all = [std::ptr::null(); 12];
                let $a: Args = if n >= all.len() {
                    unsafe { std::slice::from_raw_parts(a, n) }
                } else {
                    for (i, v) in all.iter_mut().enumerate() {
                        *v = if i < n { unsafe { *a.add(i) } } else { $js.undefined() };
                    }
                    &all
                };
                let $exc = exc;
                let _ = $exc;
                $body
            }
            f
        })),*];
    };
}

native_node! {
    // ---- 1. Process, Environment, Time, Stdio & OS
    "now" => |js, _a, _e| js.num(host().now_ms());
    "hrtime" => |js, a, _e| {
        let elapsed = host().started.elapsed();
        let secs = elapsed.as_secs();
        let nsecs = elapsed.subsec_nanos();
        let out = unsafe { js.view::<u32>(a[0]) };
        if out.len() >= 3 {
            out[0] = secs as u32;
            out[1] = (secs >> 32) as u32;
            out[2] = nsecs;
        }
        js.undefined()
    };
    "cwd" => |js, _a, exc| {
        match std::env::current_dir() {
            Ok(p) => js.str(&p.to_string_lossy()),
            Err(e) => throw_io(js, exc, "getcwd", None, e),
        }
    };
    "chdir" => |js, a, _e| {
        let dir = js.to_string(a[0]);
        match std::env::set_current_dir(&dir) {
            Ok(()) => js.null(),
            Err(e) => js.str(&format!("{}: {e}, chdir '{dir}'", io_err_code(&e))),
        }
    };
    "exit" => |js, a, _e| {
        let code = js.to_num(a[0]) as i32;
        let _ = io::stdout().flush();
        let _ = io::stderr().flush();
        std::process::exit(code);
    };
    "kill" => |js, a, _e| {
        let pid = js.to_num(a[0]) as i32;
        let sig = js.to_num(a[1]) as i32;
        let rc = unsafe { libc::kill(pid, sig) };
        if rc == 0 {
            js.null()
        } else {
            let err = io::Error::last_os_error();
            js.str(&format!("{}: {err}", io_err_code(&err)))
        }
    };
    "memoryUsage" => |js, a, _e| {
        let out = unsafe { js.view::<f64>(a[0]) };
        if out.len() >= 5 {
            let rss = fs::read_to_string("/proc/self/statm")
                .ok()
                .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
                .map_or(32 * 1024 * 1024, |pages| pages * 4096) as f64;
            out[0] = rss;
            out[1] = (rss * 0.5).max(8.0 * 1024.0 * 1024.0);
            out[2] = (rss * 0.35).max(4.0 * 1024.0 * 1024.0);
            out[3] = 0.0;
            out[4] = 0.0;
        }
        js.undefined()
    };
    "envGet" => |js, a, _e| {
        let key = js.to_string(a[0]);
        match host().env.read().unwrap().get(&key) {
            Some(v) => js.str(v),
            None => js.undefined(),
        }
    };
    "envSet" => |js, a, _e| {
        let key = js.to_string(a[0]);
        let val = js.to_string(a[1]);
        host().env.write().unwrap().insert(key, val);
        js.undefined()
    };
    "envDel" => |js, a, _e| {
        let key = js.to_string(a[0]);
        host().env.write().unwrap().remove(&key);
        js.undefined()
    };
    "envKeys" => |js, _a, _e| {
        let h = host();
        let map = h.env.read().unwrap();
        let keys: Vec<Val> = map.keys().map(|k| js.str(k)).collect();
        js.array(&keys)
    };
    "writeFd" => |js, a, exc| {
        let fd = js.to_num(a[0]) as i32;
        let bytes = unsafe { js.view::<u8>(a[1]) };
        let res = match fd {
            1 => {
                let mut out = io::stdout().lock();
                out.write_all(bytes).and_then(|()| out.flush()).map(|()| bytes.len())
            }
            2 => {
                let mut err = io::stderr().lock();
                err.write_all(bytes).and_then(|()| err.flush()).map(|()| bytes.len())
            }
            _ => {
                let f = host().fds.lock().unwrap().get(&fd).cloned();
                match f {
                    Some(file) => (&*file).write(bytes),
                    None => Err(io::Error::from_raw_os_error(libc::EBADF)),
                }
            }
        };
        match res {
            Ok(n) => js.num(n as f64),
            Err(e) => throw_io(js, exc, "write", None, e),
        }
    };
    "readFd" => |js, a, exc| {
        let fd = js.to_num(a[0]) as i32;
        let pos = js.to_num(a[2]);
        let buf = unsafe { js.view::<u8>(a[1]) };
        let res = if fd == 0 {
            io::stdin().read(buf)
        } else {
            let f = host().fds.lock().unwrap().get(&fd).cloned();
            match f {
                Some(file) => {
                    if pos >= 0.0 {
                        file.read_at(buf, pos as u64)
                    } else {
                        (&*file).read(buf)
                    }
                }
                None => Err(io::Error::from_raw_os_error(libc::EBADF)),
            }
        };
        match res {
            Ok(n) => js.num(n as f64),
            Err(e) => throw_io(js, exc, "read", None, e),
        }
    };
    "osInfo" => |js, _a, _e| {
        let o = js.object();
        let mut hbuf = [0u8; 256];
        let hostname = unsafe {
            if libc::gethostname(hbuf.as_mut_ptr() as *mut libc::c_char, hbuf.len()) == 0 {
                let len = hbuf.iter().position(|&b| b == 0).unwrap_or(hbuf.len());
                String::from_utf8_lossy(&hbuf[..len]).into_owned()
            } else {
                "localhost".into()
            }
        };
        let env_map = host().env.read().unwrap().clone();
        let homedir = env_map.get("HOME").cloned().unwrap_or_else(|| "/tmp".into());
        let tmpdir = env_map
            .get("TMPDIR")
            .or_else(|| env_map.get("TMP"))
            .cloned()
            .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned());
        let ncpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        let cpus: Vec<Val> = (0..ncpus)
            .map(|_| {
                let c = js.object();
                js.set(c, "model", js.str("Vein CPU"));
                js.set(c, "speed", js.num(3000.0));
                let t = js.object();
                js.set(t, "user", js.num(100.0));
                js.set(t, "nice", js.num(0.0));
                js.set(t, "sys", js.num(50.0));
                js.set(t, "idle", js.num(10000.0));
                js.set(t, "irq", js.num(0.0));
                js.set(c, "times", t);
                c as Val
            })
            .collect();
        js.set(o, "hostname", js.str(&hostname));
        js.set(o, "homedir", js.str(&homedir));
        js.set(o, "tmpdir", js.str(&tmpdir));
        js.set(o, "type", js.str(if cfg!(target_os = "macos") { "Darwin" } else { "Linux" }));
        js.set(o, "totalmem", js.num(8.0 * 1024.0 * 1024.0 * 1024.0));
        js.set(o, "freemem", js.num(4.0 * 1024.0 * 1024.0 * 1024.0));
        js.set(o, "cpus", js.array(&cpus));
        o as Val
    };

    // ---- 2. Strings, Codecs, URL, Module Transform & Node Resolver (`crate::veinkit`)
    "utf8" => |js, a, _e| js.utf8_bytes(a[0]);
    "fromUtf8" => |js, a, _e| js.str_from_utf8_bytes(unsafe { js.view::<u8>(a[0]) });
    "encoding" => |js, a, _e| {
        let s = js.to_string(a[0]);
        match encoding_rs::Encoding::for_label(s.trim().as_bytes())
            .filter(|e| *e != encoding_rs::REPLACEMENT)
        {
            Some(enc) => js.str(&enc.name().to_ascii_lowercase()),
            None => js.null(),
        }
    };
    "decode" => |js, a, _e| {
        let label = js.to_string(a[1]);
        let fatal = js.to_bool(a[2]);
        let b = unsafe { js.view::<u8>(a[0]) };
        let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes()) else { return js.null() };
        if fatal {
            enc.decode_without_bom_handling_and_without_replacement(b)
                .map_or(js.null(), |s| js.str(&s))
        } else {
            js.str(&enc.decode_without_bom_handling(b).0)
        }
    };
    "base64Encode" => |js, a, _e| {
        let url_safe = js.to_bool(a[1]);
        let b = unsafe { js.view::<u8>(a[0]) };
        let enc_len = veinkit::base64_encoded_len(b.len(), !url_safe);
        js.make_ascii_str_with(enc_len, |dst| {
            veinkit::base64_encode_into(b, url_safe, !url_safe, dst)
        })
        .unwrap_or_else(|| js.str(""))
    };
    "base64Decode" => |js, a, _e| {
        js.with_utf16(a[0], |u16s| {
            if u16s.is_empty() {
                return js.make_bytes(0).0;
            }
            thread_local! {
                static B64_SCRATCH: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
                static B64_DEC: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) };
            }
            let n_chars = u16s.len();
            let mut scratch = B64_SCRATCH.take();
            if scratch.len() < n_chars {
                scratch.resize(n_chars, 0);
            }
            // Fast zero-copy path for standard/url Base64 without interior whitespace: exact decoded length known in O(1)
            if (n_chars & 3) == 0 && n_chars >= 4 {
                let pad = usize::from(u16s[n_chars - 1] == b'=' as u16)
                    + usize::from(u16s[n_chars - 2] == b'=' as u16 && u16s[n_chars - 1] == b'=' as u16);
                let exact_len = (n_chars / 4) * 3 - pad;
                let (arr, dst) = js.make_bytes(exact_len);
                if let Some(written) = veinkit::base64_decode_u16(u16s, BASE64_FORGIVING, &mut scratch[..n_chars], dst) {
                    if written == exact_len {
                        if scratch.capacity() <= (8 << 20) {
                            B64_SCRATCH.set(scratch);
                        }
                        return arr;
                    }
                    let val = js.bytes(&dst[..written]);
                    if scratch.capacity() <= (8 << 20) {
                        B64_SCRATCH.set(scratch);
                    }
                    return val;
                }
            }
            let max_len = veinkit::base64_max_decoded_len(n_chars);
            let mut out = B64_DEC.take();
            if out.len() < max_len {
                out.resize(max_len, 0);
            }
            let written = veinkit::base64_decode_u16(u16s, BASE64_FORGIVING, &mut scratch[..n_chars], &mut out[..max_len]).unwrap_or(0);
            let val = js.bytes(&out[..written]);
            if scratch.capacity() <= (8 << 20) {
                B64_SCRATCH.set(scratch);
            }
            if out.capacity() <= (8 << 20) {
                B64_DEC.set(out);
            }
            val
        })
    };
    "hexEncode" => |js, a, _e| {
        let b = unsafe { js.view::<u8>(a[0]) };
        let Some(enc_len) = b.len().checked_mul(2) else { return js.str("") };
        js.make_ascii_str_with(enc_len, |dst| veinkit::hex_encode_into(b, dst))
            .unwrap_or_else(|| js.str(""))
    };
    "hexDecode" => |js, a, _e| {
        js.with_utf8(a[0], |bytes| {
            thread_local!(static HEX_DEC: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) });
            let max_len = bytes.len() / 2;
            if max_len <= 512 {
                let mut stack = [0u8; 512];
                let n = veinkit::hex_decode_into(bytes, false, &mut stack[..max_len]).unwrap_or(0);
                return js.bytes(&stack[..n]);
            }
            let mut out = HEX_DEC.take();
            if out.len() < max_len {
                out.resize(max_len, 0);
            }
            let n = veinkit::hex_decode_into(bytes, false, &mut out[..max_len]).unwrap_or(0);
            let val = js.bytes(&out[..n]);
            if out.capacity() <= (8 << 20) {
                HEX_DEC.set(out);
            }
            val
        })
    };
    "url" => |js, a, _e| {
        let (raw_u, raw_b) = (js.to_string(a[0]), js.to_string(a[1]));
        let Some(u_str) = pre_idna_url(&raw_u) else { return js.null() };
        let r = if raw_b.is_empty() {
            Url::parse(&u_str)
        } else {
            let Some(b_str) = pre_idna_url(&raw_b) else { return js.null() };
            Url::parse(&b_str).and_then(|b| b.join(&u_str))
        };
        r.map_or(js.null(), |u| url_parts(js, &u))
    };
    "urlSet" => |js, a, _e| {
        let Some(cur_str) = pre_idna_url(&js.to_string(a[0])) else { return js.null() };
        let Ok(mut u) = Url::parse(&cur_str) else { return js.null() };
        let v = js.to_string(a[2]);
        let tail = |c: char| {
            let t = v.strip_prefix(c).unwrap_or(&v);
            (!t.is_empty()).then_some(t)
        };
        match js.to_string(a[1]).as_str() {
            "href" => {
                let Some(vp) = pre_idna_url(&v) else { return js.null() };
                match Url::parse(&vp) {
                    Ok(n) => u = n,
                    Err(_) => return js.null(),
                }
            }
            "protocol" => { let _ = u.set_scheme(v.trim_end_matches(':')); }
            "username" => { let _ = u.set_username(&v); }
            "password" => { let _ = u.set_password((!v.is_empty()).then_some(v.as_str())); }
            "host" => {
                let (h, p) = v.split_once(':').unwrap_or((&v, ""));
                if let Some(ah) = idna_host(h) {
                    let _ = u.set_host(Some(&ah));
                    if let Ok(p) = p.parse() { let _ = u.set_port(Some(p)); }
                }
            }
            "hostname" => {
                if let Some(ah) = idna_host(&v) {
                    let _ = u.set_host(Some(&ah));
                }
            }
            "port" => { let _ = u.set_port(v.parse().ok()); }
            "pathname" => u.set_path(&v),
            "search" => u.set_query(tail('?')),
            "hash" => u.set_fragment(tail('#')),
            _ => {}
        }
        url_parts(js, &u)
    };
    "domainToASCII" => |js, a, _e| {
        let d = js.to_string(a[0]);
        js.str(&veinkit::idna_to_ascii(&d).unwrap_or_default())
    };
    "domainToUnicode" => |js, a, _e| {
        let d = js.to_string(a[0]);
        js.str(&veinkit::idna_to_unicode(&d).unwrap_or_default())
    };
    "patchHttp" => |js, a, _e| {
        if let Ok(patch_fn) = js.eval(NODE_PATCH_JS, "vein:node-keepalive") {
            let _ = js.call(patch_fn, &[a[0]]);
        }
        js.undefined()
    };
    "run" => |js, a, exc| {
        let raw = js.to_string(a[0]);
        let url = js.to_string(a[1]);
        let needs_strip = raw.starts_with("#!")
            || raw.contains("<!--")
            || raw.contains("-->")
            || raw.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"</script"));
        let stripped;
        let code = if needs_strip {
            stripped = veinkit::js_script(&raw);
            stripped.as_deref().unwrap_or(&raw)
        } else {
            &raw
        };
        match js.eval(code, &url) {
            Ok(v) => v,
            Err(e) => {
                unsafe { *exc = e; }
                js.undefined()
            }
        }
    };
    "module" => |js, a, exc| {
        let src = js.to_string(a[0]);
        match veinkit::js_module(&src) {
            Ok(m) => js.array(&[js.str(&m.body), js.str(&m.deps.join("\n"))]),
            Err(msg) => throw_code(js, exc, "SyntaxError", "ERR_SYNTAX", &msg),
        }
    };
    "resolve" => |js, a, _e| {
        let spec = js.to_string(a[0]);
        let importer = js.to_string(a[1]);
        let is_esm = js.to_bool(a[2]);
        match veinkit::node_resolve(&spec, &importer, is_esm) {
            Ok(r) => js.array(&[js.str(r.kind_str()), js.str(&r.path), js.str(r.format.as_str())]),
            Err(_) => js.null(),
        }
    };

    // ---- 3. Cryptography (`crate::veinkit`)
    "random" => |js, a, _e| {
        let _ = getrandom::fill(unsafe { js.view::<u8>(a[0]) });
        js.undefined()
    };
    "digest" => |js, a, _e| {
        let kind = js.to_num(a[0]) as u32;
        let len = match kind {
            1 => 20,
            2 | 6 | 7 => 32,
            3 => 48,
            4 | 5 => 64,
            _ => return js.null(),
        };
        let (arr, out) = js.make_bytes(len);
        let data = unsafe { js.view::<u8>(a[1]) };
        if veinkit::hash_into(kind, data, out) == Some(len) { arr } else { js.null() }
    };
    "hmac" => |js, a, _e| {
        let kind = js.to_num(a[0]) as u32;
        let len = match kind {
            1 => 20,
            2 => 32,
            3 => 48,
            4 => 64,
            _ => return js.null(),
        };
        let (arr, out) = js.make_bytes(len);
        let key = unsafe { js.view::<u8>(a[1]) };
        let data = unsafe { js.view::<u8>(a[2]) };
        if veinkit::hmac_into(kind, key, data, out) == Some(len) { arr } else { js.null() }
    };
    "aead" => |js, a, _e| {
        let kind = js.to_num(a[0]) as u32;
        let seal = js.to_bool(a[1]);
        let key = unsafe { js.view::<u8>(a[2]) };
        let iv = unsafe { js.view::<u8>(a[3]) };
        let aad = unsafe { js.view::<u8>(a[4]) };
        let data = unsafe { js.view::<u8>(a[5]) };
        let Some(out_len) = (if seal { data.len().checked_add(16) } else { data.len().checked_sub(16) }) else {
            return js.null();
        };
        let (arr, out) = js.make_bytes(out_len);
        let ok = match kind {
            1 => veinkit::aes_gcm_into(seal, key, iv, aad, data, out),
            2 => veinkit::chacha20_poly1305_into(seal, key, iv, aad, data, out),
            _ => None,
        };
        if ok == Some(out_len) { arr } else { js.null() }
    };
    "aeadOpen" => |js, a, _e| {
        thread_local!(static AEAD_BUF: std::cell::Cell<Vec<u8>> = const { std::cell::Cell::new(Vec::new()) });
        let kind = js.to_num(a[0]) as u32;
        let key = unsafe { js.view::<u8>(a[1]) };
        let iv = unsafe { js.view::<u8>(a[2]) };
        let aad = unsafe { js.view::<u8>(a[3]) };
        let ct = unsafe { js.view::<u8>(a[4]) };
        let tag = unsafe { js.view::<u8>(a[5]) };
        if tag.len() != 16 {
            return js.null();
        }
        let mut combined = AEAD_BUF.take();
        combined.clear();
        combined.reserve(ct.len() + 16);
        combined.extend_from_slice(ct);
        combined.extend_from_slice(tag);
        let (arr, out) = js.make_bytes(ct.len());
        let ok = match kind {
            1 => veinkit::aes_gcm_into(false, key, iv, aad, &combined, out),
            2 => veinkit::chacha20_poly1305_into(false, key, iv, aad, &combined, out),
            _ => None,
        };
        if combined.capacity() <= (8 << 20) {
            AEAD_BUF.set(combined);
        }
        if ok == Some(ct.len()) { arr } else { js.null() }
    };
    "derive" => |js, a, _e| {
        let kind = js.to_num(a[0]) as u32;
        let turns = js.to_num(a[4]) as u32;
        let len = js.to_num(a[5]) as usize;
        let key = unsafe { js.view::<u8>(a[1]) };
        let salt = unsafe { js.view::<u8>(a[2]) };
        let info = unsafe { js.view::<u8>(a[3]) };
        veinkit::derive(kind, key, salt, info, turns, len).map_or(js.null(), |b| js.bytes(&b))
    };
    "ed25519Pub" => |js, a, exc| {
        let seed = unsafe { js.view::<u8>(a[0]) };
        match veinkit::ed25519_public(seed) {
            Some(pk) => js.bytes(&pk),
            None => throw_code(js, exc, "Error", "ERR_CRYPTO_INVALID_KEYLEN", "Invalid Ed25519 seed"),
        }
    };
    "ed25519Sign" => |js, a, exc| {
        let seed = unsafe { js.view::<u8>(a[0]) };
        let msg = unsafe { js.view::<u8>(a[1]) };
        match veinkit::ed25519_sign(seed, msg) {
            Some(sig) => js.bytes(&sig),
            None => throw_code(js, exc, "Error", "ERR_CRYPTO_OPERATION_FAILED", "Ed25519 sign failed"),
        }
    };
    "ed25519Verify" => |js, a, _e| {
        let pk = unsafe { js.view::<u8>(a[0]) };
        let msg = unsafe { js.view::<u8>(a[1]) };
        let sig = unsafe { js.view::<u8>(a[2]) };
        js.bool(veinkit::ed25519_verify(pk, msg, sig))
    };
    "x25519Pub" => |js, a, exc| {
        let priv_k = unsafe { js.view::<u8>(a[0]) };
        match veinkit::x25519_public(priv_k) {
            Some(pk) => js.bytes(&pk),
            None => throw_code(js, exc, "Error", "ERR_CRYPTO_INVALID_KEYLEN", "Invalid X25519 private key"),
        }
    };
    "x25519Shared" => |js, a, _e| {
        let priv_k = unsafe { js.view::<u8>(a[0]) };
        let peer_k = unsafe { js.view::<u8>(a[1]) };
        veinkit::x25519_shared(priv_k, peer_k).map_or(js.null(), |s| js.bytes(&s))
    };
    "timingSafeEqual" => |js, a, _e| {
        let x = unsafe { js.view::<u8>(a[0]) };
        let y = unsafe { js.view::<u8>(a[1]) };
        js.bool(veinkit::ct_eq(x, y))
    };

    // ---- 4. Compression & CRC32 (`crate::veinkit`)
    "zlib" => |js, a, exc| {
        let format = js.to_num(a[0]) as u32;
        let comp = js.to_bool(a[1]);
        let level = js.to_num(a[3]) as i32;
        let data = unsafe { js.view::<u8>(a[2]) };
        let res = if comp {
            veinkit::compress(format, level, data)
        } else {
            veinkit::decompress(format, 0, data)
        };
        match res {
            Some(out) => js.bytes(&out),
            None => throw_code(js, exc, "Error", "Z_DATA_ERROR", "zlib compression/decompression failed"),
        }
    };
    "crc32" => |js, a, _e| {
        let init = js.to_num(a[1]) as u32;
        let data = unsafe { js.view::<u8>(a[0]) };
        js.num(veinkit::crc32(init, data) as f64)
    };

    // ---- 5. SQLite (`crate::veinkit::SqliteDb` & `SqliteStmt` over `pkg/bsqlite`)
    "sqliteOpen" => |js, a, exc| {
        let path = js.to_string(a[0]);
        let read_only = js.to_bool(a[1]);
        let flags = if read_only { SQLITE_OPEN_READONLY } else { 0 };
        match SqliteDb::open(&path, flags) {
            Ok(db) => with_host(|h| {
                let id = h.next_sql_id.fetch_add(1, Ordering::Relaxed);
                h.sqlite_dbs.lock().unwrap().insert(id, db);
                js.num(id as f64)
            }),
            Err(e) => throw_sqlite(js, exc, e),
        }
    };
    "sqliteClose" => |js, a, exc| {
        let db_id = js.to_num(a[0]) as u32;
        with_host(|h| {
            {
                let mut stmts = h.sqlite_stmts.lock().unwrap();
                let owned: Vec<u32> = stmts
                    .iter()
                    .filter_map(|(&sid, entry)| (entry.db_id == db_id).then_some(sid))
                    .collect();
                for sid in owned {
                    if let Some(entry) = stmts.remove(&sid) {
                        let _ = entry.stmt.finalize();
                    }
                }
            }
            let db = h.sqlite_dbs.lock().unwrap().remove(&db_id);
            if let Some(db) = db && let Err(e) = db.close() {
                return throw_sqlite(js, exc, e);
            }
            js.undefined()
        })
    };
    "sqliteExec" => |js, a, exc| {
        let db_id = js.to_num(a[0]) as u32;
        let sql = js.to_string(a[1]);
        with_host(|h| {
            let dbs = h.sqlite_dbs.lock().unwrap();
            let Some(db) = dbs.get(&db_id) else {
                return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "database is not open");
            };
            match db.exec(&sql) {
                Ok(()) => js.undefined(),
                Err(e) => throw_sqlite(js, exc, e),
            }
        })
    };
    "sqlitePrepare" => |js, a, exc| {
        let db_id = js.to_num(a[0]) as u32;
        let sql = js.to_string(a[1]);
        with_host(|h| {
            let stmt = {
                let dbs = h.sqlite_dbs.lock().unwrap();
                let Some(db) = dbs.get(&db_id) else {
                    return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "database is not open");
                };
                match db.prepare(&sql) {
                    Ok(s) => s,
                    Err(e) => return throw_sqlite(js, exc, e),
                }
            };
            let param_count = stmt.param_count().unwrap_or(0) as u32;
            let mut param_names = Vec::with_capacity(param_count as usize);
            for slot in 1..=param_count {
                param_names.push(stmt.param_name(slot).ok().flatten());
            }
            let ncols = stmt.column_count().unwrap_or(0) as u32;
            let mut col_names = Vec::with_capacity(ncols as usize);
            for c in 0..ncols {
                col_names.push(stmt.column_name(c).unwrap_or_default());
            }
            let sid = h.next_sql_id.fetch_add(1, Ordering::Relaxed);
            h.sqlite_stmts.lock().unwrap().insert(
                sid,
                SqliteStmtEntry {
                    db_id,
                    stmt,
                    param_count,
                    param_names,
                    col_names,
                },
            );
            js.num(sid as f64)
        })
    };
    "sqliteColumns" => |js, a, exc| {
        let sid = js.to_num(a[0]) as u32;
        with_host(|h| {
            let stmts = h.sqlite_stmts.lock().unwrap();
            let Some(entry) = stmts.get(&sid) else {
                return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "statement is finalized");
            };
            let names: Vec<Val> = entry
                .col_names
                .iter()
                .map(|n| js.str_from_utf8_bytes(n.as_bytes()))
                .collect();
            js.array(&names)
        })
    };
    "sqliteSql" => |js, a, exc| {
        let sid = js.to_num(a[0]) as u32;
        with_host(|h| {
            let stmts = h.sqlite_stmts.lock().unwrap();
            let Some(entry) = stmts.get(&sid) else {
                return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "statement is finalized");
            };
            match entry.stmt.stmt_sql() {
                Ok(s) => js.str(&s),
                Err(e) => throw_sqlite(js, exc, e),
            }
        })
    };
    "sqliteRunFast" => |js, a, exc| {
        let sid = js.to_num(a[0]) as u32;
        let out_box = unsafe { js.view::<f64>(a[1]) };
        let argc = (js.to_num(a[2]) as usize).min(6);
        with_host(|h| {
            let stmts = h.sqlite_stmts.lock().unwrap();
            let Some(entry) = stmts.get(&sid) else {
                return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "statement is finalized");
            };
            let stmt = &entry.stmt;
            if let Err(e) = stmt.reset() {
                return throw_sqlite(js, exc, e);
            }
            for slot in 1..=entry.param_count {
                let idx = (slot - 1) as usize;
                let bind_res = if idx < argc {
                    bind_one_sqlite_val(js, stmt, slot, a[3 + idx])
                } else {
                    stmt.bind_null(slot)
                };
                if let Err(e) = bind_res {
                    let _ = stmt.reset();
                    return throw_sqlite(js, exc, e);
                }
            }
            loop {
                match stmt.step() {
                    Ok(SqliteStep::Row) => {}
                    Ok(SqliteStep::Done) => break,
                    Err(e) => {
                        let _ = stmt.reset();
                        return throw_sqlite(js, exc, e);
                    }
                }
            }
            let _ = stmt.reset();
            let dbs = h.sqlite_dbs.lock().unwrap();
            let (changes, rowid) = dbs
                .get(&entry.db_id)
                .map_or((0, 0), |db| (db.changes(), db.last_insert_rowid()));
            if out_box.len() >= 2 {
                out_box[0] = changes as f64;
                out_box[1] = rowid as f64;
            }
            js.undefined()
        })
    };
    "sqliteGetFast" => |js, a, exc| {
        let sid = js.to_num(a[0]) as u32;
        let argc = (js.to_num(a[1]) as usize).min(6);
        with_host(|h| {
            let stmts = h.sqlite_stmts.lock().unwrap();
            let Some(entry) = stmts.get(&sid) else {
                return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "statement is finalized");
            };
            let stmt = &entry.stmt;
            if let Err(e) = stmt.reset() {
                return throw_sqlite(js, exc, e);
            }
            for slot in 1..=entry.param_count {
                let idx = (slot - 1) as usize;
                let bind_res = if idx < argc {
                    bind_one_sqlite_val(js, stmt, slot, a[2 + idx])
                } else {
                    stmt.bind_null(slot)
                };
                if let Err(e) = bind_res {
                    let _ = stmt.reset();
                    return throw_sqlite(js, exc, e);
                }
            }
            let ncols = entry.col_names.len() as u32;
            match stmt.step() {
                Ok(SqliteStep::Done) => {
                    let _ = stmt.reset();
                    js.null()
                }
                Ok(SqliteStep::Row) => {
                    let mut vals = Vec::with_capacity(ncols as usize);
                    if let Err(e) = read_sqlite_row_into(js, stmt, ncols, false, None, &mut vals) {
                        let _ = stmt.reset();
                        return throw_sqlite(js, exc, e);
                    }
                    let _ = stmt.reset();
                    js.array(&vals)
                }
                Err(e) => {
                    let _ = stmt.reset();
                    throw_sqlite(js, exc, e)
                }
            }
        })
    };
    "sqliteQuery" => |js, a, exc| {
        let sid = js.to_num(a[0]) as u32;
        let pos_arr = a[1];
        let named_obj = a[2];
        let mode = js.to_num(a[3]) as u32;
        let bigints = js.to_bool(a[4]);
        let h = host();

        if mode == 6 {
            if let Some(entry) = h.sqlite_stmts.lock().unwrap().remove(&sid)
                && let Err(e) = entry.stmt.finalize()
            {
                return throw_sqlite(js, exc, e);
            }
            return js.null();
        }

        let stmts = h.sqlite_stmts.lock().unwrap();
        let Some(entry) = stmts.get(&sid) else {
            return throw_code(js, exc, "Error", "ERR_INVALID_STATE", "statement is finalized");
        };
        let stmt = &entry.stmt;

        if mode == 5 {
            return match stmt.reset() {
                Ok(()) => js.null(),
                Err(e) => throw_sqlite(js, exc, e),
            };
        }

        if matches!(mode, 0..=3) && let Err(e) = bind_sqlite_params(js, entry, pos_arr, named_obj) {
            let _ = stmt.reset();
            return throw_sqlite(js, exc, e);
        }

        let ncols = entry.col_names.len() as u32;

        match mode {
            0 => {
                loop {
                    match stmt.step() {
                        Ok(SqliteStep::Row) => {}
                        Ok(SqliteStep::Done) => break,
                        Err(e) => {
                            let _ = stmt.reset();
                            return throw_sqlite(js, exc, e);
                        }
                    }
                }
                let _ = stmt.reset();
                let dbs = h.sqlite_dbs.lock().unwrap();
                let (changes, rowid) = dbs
                    .get(&entry.db_id)
                    .map_or((0, 0), |db| (db.changes(), db.last_insert_rowid()));
                if bigints {
                    js.array(&[
                        js.ascii_str(changes.to_string().as_bytes()),
                        js.ascii_str(rowid.to_string().as_bytes()),
                    ])
                } else {
                    js.array(&[js.num(changes as f64), js.num(rowid as f64)])
                }
            }
            1 => match stmt.step() {
                Ok(SqliteStep::Done) => {
                    let _ = stmt.reset();
                    js.null()
                }
                Ok(SqliteStep::Row) => {
                    let mut vals = Vec::with_capacity(ncols as usize);
                    if bigints {
                        let mut types = Vec::with_capacity(ncols as usize);
                        if let Err(e) = read_sqlite_row_into(js, stmt, ncols, true, Some(&mut types), &mut vals) {
                            let _ = stmt.reset();
                            return throw_sqlite(js, exc, e);
                        }
                        let _ = stmt.reset();
                        js.array(&[js.null(), js.ints(&types), js.array(&vals)])
                    } else {
                        if let Err(e) = read_sqlite_row_into(js, stmt, ncols, false, None, &mut vals) {
                            let _ = stmt.reset();
                            return throw_sqlite(js, exc, e);
                        }
                        let _ = stmt.reset();
                        js.array(&vals)
                    }
                }
                Err(e) => {
                    let _ = stmt.reset();
                    throw_sqlite(js, exc, e)
                }
            },
            2 => {
                let mut flat_vals = Vec::new();
                if bigints {
                    let mut flat_types = Vec::new();
                    loop {
                        match stmt.step() {
                            Ok(SqliteStep::Done) => break,
                            Ok(SqliteStep::Row) => {
                                if let Err(e) = read_sqlite_row_into(js, stmt, ncols, true, Some(&mut flat_types), &mut flat_vals) {
                                    let _ = stmt.reset();
                                    return throw_sqlite(js, exc, e);
                                }
                            }
                            Err(e) => {
                                let _ = stmt.reset();
                                return throw_sqlite(js, exc, e);
                            }
                        }
                    }
                    let _ = stmt.reset();
                    js.array(&[js.null(), js.ints(&flat_types), js.array(&flat_vals)])
                } else {
                    loop {
                        match stmt.step() {
                            Ok(SqliteStep::Done) => break,
                            Ok(SqliteStep::Row) => {
                                if let Err(e) = read_sqlite_row_into(js, stmt, ncols, false, None, &mut flat_vals) {
                                    let _ = stmt.reset();
                                    return throw_sqlite(js, exc, e);
                                }
                            }
                            Err(e) => {
                                let _ = stmt.reset();
                                return throw_sqlite(js, exc, e);
                            }
                        }
                    }
                    let _ = stmt.reset();
                    js.array(&flat_vals)
                }
            }
            3 => js.null(),
            4 => match stmt.step() {
                Ok(SqliteStep::Done) => {
                    let _ = stmt.reset();
                    js.null()
                }
                Ok(SqliteStep::Row) => {
                    let mut vals = Vec::with_capacity(ncols as usize);
                    if bigints {
                        let mut types = Vec::with_capacity(ncols as usize);
                        if let Err(e) = read_sqlite_row_into(js, stmt, ncols, true, Some(&mut types), &mut vals) {
                            let _ = stmt.reset();
                            return throw_sqlite(js, exc, e);
                        }
                        js.array(&[js.null(), js.ints(&types), js.array(&vals)])
                    } else {
                        if let Err(e) = read_sqlite_row_into(js, stmt, ncols, false, None, &mut vals) {
                            let _ = stmt.reset();
                            return throw_sqlite(js, exc, e);
                        }
                        js.array(&vals)
                    }
                }
                Err(e) => {
                    let _ = stmt.reset();
                    throw_sqlite(js, exc, e)
                }
            },
            _ => js.null(),
        }
    };

    // ---- 6. Filesystem (`node:fs` & `node:fs/promises`)
    "fsExists" => |js, a, _e| {
        let p = js.to_string(a[0]);
        js.bool(fs::metadata(&p).is_ok())
    };
    "fsStat" => |js, a, exc| {
        let lstat = js.to_bool(a[1]);
        let throw_no_entry = js.to_bool(a[3]);
        if js.is_num(a[0]) {
            let fd = js.to_num(a[0]) as i32;
            let f = host().fds.lock().unwrap().get(&fd).cloned();
            let Some(file) = f else {
                return throw_io(js, exc, "fstat", None, io::Error::from_raw_os_error(libc::EBADF));
            };
            match file.metadata() {
                Ok(meta) => {
                    fill_stat_box(&meta, unsafe { js.view::<f64>(a[2]) });
                    js.bool(true)
                }
                Err(e) => throw_io(js, exc, "fstat", None, e),
            }
        } else {
            let p = js.to_string(a[0]);
            let res = if lstat { fs::symlink_metadata(&p) } else { fs::metadata(&p) };
            match res {
                Ok(meta) => {
                    fill_stat_box(&meta, unsafe { js.view::<f64>(a[2]) });
                    js.bool(true)
                }
                Err(e) if !throw_no_entry && io_err_code(&e) == "ENOENT" => js.bool(false),
                Err(e) => throw_io(js, exc, if lstat { "lstat" } else { "stat" }, Some(&p), e),
            }
        }
    };
    "fsReadFile" => |js, a, exc| {
        if js.is_num(a[0]) {
            let fd = js.to_num(a[0]) as i32;
            let f = host().fds.lock().unwrap().get(&fd).cloned();
            let Some(file) = f else {
                return throw_io(js, exc, "read", None, io::Error::from_raw_os_error(libc::EBADF));
            };
            let mut buf = Vec::new();
            match (&*file).read_to_end(&mut buf) {
                Ok(_) => js.bytes(&buf),
                Err(e) => throw_io(js, exc, "read", None, e),
            }
        } else {
            let p = js.to_string(a[0]);
            match fs::read(&p) {
                Ok(b) => js.bytes(&b),
                Err(e) => throw_io(js, exc, "open", Some(&p), e),
            }
        }
    };
    "fsWriteFile" => |js, a, exc| {
        let flags = js.to_num(a[2]) as u32;
        let mode = js.to_num(a[3]) as u32;
        let data = unsafe { js.view::<u8>(a[1]) };
        if js.is_num(a[0]) {
            let fd = js.to_num(a[0]) as i32;
            let f = host().fds.lock().unwrap().get(&fd).cloned();
            let Some(file) = f else {
                return throw_io(js, exc, "write", None, io::Error::from_raw_os_error(libc::EBADF));
            };
            match (&*file).write_all(data) {
                Ok(()) => js.undefined(),
                Err(e) => throw_io(js, exc, "write", None, e),
            }
        } else {
            use std::os::unix::fs::OpenOptionsExt;
            let p = js.to_string(a[0]);
            let mut opts = fs::OpenOptions::new();
            opts.write(true).mode(mode);
            match flags {
                1 => { opts.create(true).append(true); }
                2 => { opts.create_new(true); }
                3 => { opts.create_new(true).append(true); }
                _ => { opts.create(true).truncate(true); }
            }
            match opts.open(&p).and_then(|mut f| f.write_all(data)) {
                Ok(()) => js.undefined(),
                Err(e) => throw_io(js, exc, "open", Some(&p), e),
            }
        }
    };
    "fsOpen" => |js, a, exc| {
        let p = js.to_string(a[0]);
        let flags = js.to_num(a[1]) as libc::c_int;
        let mode = js.to_num(a[2]) as libc::c_uint;
        let Ok(cpath) = CString::new(p.as_str()) else {
            return throw_code(js, exc, "TypeError", "ERR_INVALID_ARG_VALUE", "path contains null byte");
        };
        let fd = unsafe { libc::open(cpath.as_ptr(), flags | libc::O_CLOEXEC, mode) };
        if fd < 0 {
            return throw_io(js, exc, "open", Some(&p), io::Error::last_os_error());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        host().fds.lock().unwrap().insert(fd, Arc::new(file));
        js.num(fd as f64)
    };
    "fsClose" => |js, a, exc| {
        let fd = js.to_num(a[0]) as i32;
        if host().fds.lock().unwrap().remove(&fd).is_none() {
            return throw_io(js, exc, "close", None, io::Error::from_raw_os_error(libc::EBADF));
        }
        js.undefined()
    };
    "fsRead" => |js, a, exc| {
        let fd = js.to_num(a[0]) as i32;
        let off = js.to_num(a[2]) as usize;
        let len = js.to_num(a[3]) as usize;
        let pos = js.to_num(a[4]);
        let f = host().fds.lock().unwrap().get(&fd).cloned();
        let Some(file) = f else {
            return throw_io(js, exc, "read", None, io::Error::from_raw_os_error(libc::EBADF));
        };
        let buf = unsafe { js.view::<u8>(a[1]) };
        let end = off.saturating_add(len).min(buf.len());
        let slice = if off <= end { &mut buf[off..end] } else { &mut [] };
        let res = if pos >= 0.0 {
            file.read_at(slice, pos as u64)
        } else {
            (&*file).read(slice)
        };
        match res {
            Ok(n) => js.num(n as f64),
            Err(e) => throw_io(js, exc, "read", None, e),
        }
    };
    "fsWrite" => |js, a, exc| {
        let fd = js.to_num(a[0]) as i32;
        let off = js.to_num(a[2]) as usize;
        let len = js.to_num(a[3]) as usize;
        let pos = js.to_num(a[4]);
        let f = host().fds.lock().unwrap().get(&fd).cloned();
        let Some(file) = f else {
            return throw_io(js, exc, "write", None, io::Error::from_raw_os_error(libc::EBADF));
        };
        let buf = unsafe { js.view::<u8>(a[1]) };
        let end = off.saturating_add(len).min(buf.len());
        let slice = if off <= end { &buf[off..end] } else { &[] };
        let res = if pos >= 0.0 {
            file.write_at(slice, pos as u64)
        } else {
            (&*file).write(slice)
        };
        match res {
            Ok(n) => js.num(n as f64),
            Err(e) => throw_io(js, exc, "write", None, e),
        }
    };
    "fsMkdir" => |js, a, exc| {
        use std::os::unix::fs::DirBuilderExt;
        let p = js.to_string(a[0]);
        let recursive = js.to_bool(a[1]);
        let mode = js.to_num(a[2]) as u32;
        if !recursive {
            let mut db = fs::DirBuilder::new();
            db.mode(mode);
            return match db.create(&p) {
                Ok(()) => js.undefined(),
                Err(e) => throw_io(js, exc, "mkdir", Some(&p), e),
            };
        }
        let abs = if Path::new(&p).is_absolute() {
            PathBuf::from(&p)
        } else {
            std::env::current_dir().unwrap_or_default().join(&p)
        };
        let mut first_missing: Option<PathBuf> = None;
        let mut cur = PathBuf::new();
        for comp in abs.components() {
            cur.push(comp);
            if !cur.exists() && first_missing.is_none() {
                first_missing = Some(cur.clone());
            }
        }
        let mut db = fs::DirBuilder::new();
        db.recursive(true).mode(mode);
        match db.create(&abs) {
            Ok(()) => match first_missing {
                Some(first) => js.str(&first.to_string_lossy()),
                None => js.undefined(),
            },
            Err(e) => throw_io(js, exc, "mkdir", Some(&p), e),
        }
    };
    "fsReaddir" => |js, a, exc| {
        let dir = js.to_string(a[0]);
        let with_types = js.to_bool(a[1]);
        let recursive = js.to_bool(a[2]);
        let root = Path::new(&dir);
        let mut names = Vec::new();
        let mut triples = Vec::new();
        if let Err(e) = collect_readdir(root, root, "", with_types, recursive, &mut names, &mut triples) {
            return throw_io(js, exc, "scandir", Some(&dir), e);
        }
        if with_types {
            let mut flat = Vec::with_capacity(triples.len() * 3);
            for (n, parent, kind) in triples {
                flat.push(js.str(&n));
                flat.push(js.str(&parent));
                flat.push(js.num(kind as f64));
            }
            js.array(&flat)
        } else {
            let vals: Vec<Val> = names.iter().map(|s| js.str(s)).collect();
            js.array(&vals)
        }
    };
    "fsRm" => |js, a, exc| {
        let p = js.to_string(a[0]);
        let recursive = js.to_bool(a[1]);
        let force = js.to_bool(a[2]);
        let dir_only = js.to_bool(a[3]);
        let res = if dir_only {
            if recursive { fs::remove_dir_all(&p) } else { fs::remove_dir(&p) }
        } else if recursive {
            match fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() => fs::remove_dir_all(&p),
                Ok(_) => fs::remove_file(&p),
                Err(e) => Err(e),
            }
        } else {
            fs::remove_file(&p)
        };
        match res {
            Ok(()) => js.undefined(),
            Err(e) if force && io_err_code(&e) == "ENOENT" => js.undefined(),
            Err(e) => throw_io(js, exc, if dir_only { "rmdir" } else { "unlink" }, Some(&p), e),
        }
    };
    "fsRename" => |js, a, exc| {
        let from = js.to_string(a[0]);
        let to = js.to_string(a[1]);
        match fs::rename(&from, &to) {
            Ok(()) => js.undefined(),
            Err(e) => throw_io(js, exc, "rename", Some(&from), e),
        }
    };
    "fsCopyFile" => |js, a, exc| {
        let from = js.to_string(a[0]);
        let to = js.to_string(a[1]);
        let excl = js.to_bool(a[2]);
        if excl && fs::symlink_metadata(&to).is_ok() {
            return throw_io(js, exc, "copyfile", Some(&to), io::Error::from_raw_os_error(libc::EEXIST));
        }
        match fs::copy(&from, &to) {
            Ok(_) => js.undefined(),
            Err(e) => throw_io(js, exc, "copyfile", Some(&from), e),
        }
    };
    "fsRealpath" => |js, a, exc| {
        let p = js.to_string(a[0]);
        match fs::canonicalize(&p) {
            Ok(rp) => js.str(&rp.to_string_lossy()),
            Err(e) => throw_io(js, exc, "realpath", Some(&p), e),
        }
    };
    "fsMkdtemp" => |js, a, exc| {
        use std::os::unix::fs::DirBuilderExt;
        const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let prefix = js.to_string(a[0]);
        let mut rnd = [0u8; 6];
        for _ in 0..64 {
            let _ = getrandom::fill(&mut rnd);
            let suffix: String = rnd.iter().map(|b| CHARS[(*b as usize) % CHARS.len()] as char).collect();
            let candidate = format!("{prefix}{suffix}");
            let mut db = fs::DirBuilder::new();
            db.mode(0o700);
            match db.create(&candidate) {
                Ok(()) => return js.str(&candidate),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return throw_io(js, exc, "mkdtemp", Some(&prefix), e),
            }
        }
        throw_io(js, exc, "mkdtemp", Some(&prefix), io::Error::from_raw_os_error(libc::EEXIST))
    };
    "fsSymlink" => |js, a, exc| {
        let target = js.to_string(a[0]);
        let link_p = js.to_string(a[1]);
        match std::os::unix::fs::symlink(&target, &link_p) {
            Ok(()) => js.undefined(),
            Err(e) => throw_io(js, exc, "symlink", Some(&link_p), e),
        }
    };
    "fsReadlink" => |js, a, exc| {
        let p = js.to_string(a[0]);
        match fs::read_link(&p) {
            Ok(t) => js.str(&t.to_string_lossy()),
            Err(e) => throw_io(js, exc, "readlink", Some(&p), e),
        }
    };
    "fsLink" => |js, a, exc| {
        let src = js.to_string(a[0]);
        let dst = js.to_string(a[1]);
        match fs::hard_link(&src, &dst) {
            Ok(()) => js.undefined(),
            Err(e) => throw_io(js, exc, "link", Some(&src), e),
        }
    };
    "fsChmod" => |js, a, exc| {
        let p = js.to_string(a[0]);
        let mode = js.to_num(a[1]) as u32;
        match fs::set_permissions(&p, fs::Permissions::from_mode(mode)) {
            Ok(()) => js.undefined(),
            Err(e) => throw_io(js, exc, "chmod", Some(&p), e),
        }
    };
    "fsTruncate" => |js, a, exc| {
        let len = js.to_num(a[1]) as u64;
        if js.is_num(a[0]) {
            let fd = js.to_num(a[0]) as i32;
            let f = host().fds.lock().unwrap().get(&fd).cloned();
            let Some(file) = f else {
                return throw_io(js, exc, "ftruncate", None, io::Error::from_raw_os_error(libc::EBADF));
            };
            match file.set_len(len) {
                Ok(()) => js.undefined(),
                Err(e) => throw_io(js, exc, "ftruncate", None, e),
            }
        } else {
            let p = js.to_string(a[0]);
            match fs::OpenOptions::new().write(true).open(&p).and_then(|f| f.set_len(len)) {
                Ok(()) => js.undefined(),
                Err(e) => throw_io(js, exc, "truncate", Some(&p), e),
            }
        }
    };
    "fsUtimes" => |js, a, exc| {
        let p = js.to_string(a[0]);
        let atime_s = js.to_num(a[1]);
        let mtime_s = js.to_num(a[2]);
        let Ok(cpath) = CString::new(p.as_str()) else {
            return throw_code(js, exc, "TypeError", "ERR_INVALID_ARG_VALUE", "null byte in path");
        };
        let to_ts = |s: f64| libc::timespec {
            tv_sec: s.floor() as libc::time_t,
            tv_nsec: ((s - s.floor()) * 1e9) as libc::c_long,
        };
        let times = [to_ts(atime_s), to_ts(mtime_s)];
        let rc = unsafe { libc::utimensat(libc::AT_FDCWD, cpath.as_ptr(), times.as_ptr(), 0) };
        if rc != 0 {
            return throw_io(js, exc, "utime", Some(&p), io::Error::last_os_error());
        }
        js.undefined()
    };
    "fsAccess" => |js, a, exc| {
        let p = js.to_string(a[0]);
        let mode = js.to_num(a[1]) as libc::c_int;
        let Ok(cpath) = CString::new(p.as_str()) else {
            return throw_code(js, exc, "TypeError", "ERR_INVALID_ARG_VALUE", "null byte in path");
        };
        let rc = unsafe { libc::access(cpath.as_ptr(), mode) };
        if rc != 0 {
            return throw_io(js, exc, "access", Some(&p), io::Error::last_os_error());
        }
        js.undefined()
    };
    "fsFsync" => |js, a, exc| {
        let fd = js.to_num(a[0]) as i32;
        let f = host().fds.lock().unwrap().get(&fd).cloned();
        let Some(file) = f else {
            return throw_io(js, exc, "fsync", None, io::Error::from_raw_os_error(libc::EBADF));
        };
        match file.sync_all() {
            Ok(()) => js.undefined(),
            Err(e) => throw_io(js, exc, "fsync", None, e),
        }
    };

    // ---- 7. Networking (`node:net`, `node:http`, `fetch`, `WebSocket`)
    "tcpListen" => |js, a, exc| {
        let srv_id = js.to_num(a[0]) as u32;
        let host_str = js.to_string(a[1]);
        let port = js.to_num(a[2]) as u16;
        let std_listener = match std::net::TcpListener::bind((host_str.as_str(), port)) {
            Ok(l) => l,
            Err(e) => return throw_io(js, exc, "listen", None, e),
        };
        let _ = std_listener.set_nonblocking(true);
        let local = match std_listener.local_addr() {
            Ok(a) => a,
            Err(e) => return throw_io(js, exc, "getsockname", None, e),
        };
        let h = host();
        let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
        h.tcp_servers.lock().unwrap().insert(srv_id, stop_tx);
        let h_task = h.clone();
        h.rt().spawn(async move {
            let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) else { return };
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    acc = listener.accept() => match acc {
                        Ok((stream, peer)) => {
                            let loc = stream.local_addr().unwrap_or(local);
                            let sock_id = h_task.next_accepted_sock_id.fetch_add(1, Ordering::Relaxed);
                            spawn_tcp_tasks(&h_task, sock_id, stream);
                            let _ = h_task.tx.send(HostEvent::NetAccept {
                                srv_id,
                                sock_id,
                                r_addr: peer.ip().to_string(),
                                r_port: peer.port(),
                                l_addr: loc.ip().to_string(),
                                l_port: loc.port(),
                            });
                        }
                        Err(_) => break,
                    }
                }
            }
        });
        let family = if local.is_ipv6() { "IPv6" } else { "IPv4" };
        js.array(&[js.str(&local.ip().to_string()), js.num(local.port() as f64), js.str(family)])
    };
    "tcpServerClose" => |js, a, _e| {
        let srv_id = js.to_num(a[0]) as u32;
        if let Some(stop_tx) = host().tcp_servers.lock().unwrap().remove(&srv_id) {
            let _ = stop_tx.send(());
        }
        js.undefined()
    };
    "tcpConnect" => |js, a, _e| {
        let sock_id = js.to_num(a[0]) as u32;
        let host_str = js.to_string(a[1]);
        let port = js.to_num(a[2]) as u16;
        let h = host();
        let h_task = h.clone();
        h.rt().spawn(async move {
            match tokio::net::TcpStream::connect((host_str.as_str(), port)).await {
                Ok(stream) => {
                    let loc = stream.local_addr().ok();
                    let peer = stream.peer_addr().ok();
                    spawn_tcp_tasks(&h_task, sock_id, stream);
                    let _ = h_task.tx.send(HostEvent::NetConnect {
                        sock_id,
                        l_addr: loc.map_or_else(|| "127.0.0.1".into(), |x| x.ip().to_string()),
                        l_port: loc.map_or(0, |x| x.port()),
                        r_addr: peer.map_or_else(|| host_str.clone(), |x| x.ip().to_string()),
                        r_port: peer.map_or(port, |x| x.port()),
                        err: None,
                    });
                }
                Err(e) => {
                    let _ = h_task.tx.send(HostEvent::NetConnect {
                        sock_id,
                        l_addr: String::new(),
                        l_port: 0,
                        r_addr: host_str,
                        r_port: port,
                        err: Some(format!("{}: {e}", io_err_code(&e))),
                    });
                }
            }
        });
        js.undefined()
    };
    "tcpWrite" => |js, a, _e| {
        let sock_id = js.to_num(a[0]) as u32;
        let req_id = js.to_num(a[2]) as u32;
        let data = unsafe { js.view::<u8>(a[1]) }.to_vec();
        let h = host();
        let sent = h
            .tcp_sockets
            .lock()
            .unwrap()
            .get(&sock_id)
            .and_then(|s| s.tx.send(TcpCmd::Write { data, req_id }).ok());
        if sent.is_none() {
            let _ = h.tx.send(HostEvent::IoDone {
                req_id,
                err: Some(SysErr {
                    code: "EPIPE",
                    syscall: "write",
                    path: None,
                    message: "Socket is closed".into(),
                }),
                bytes: 0,
            });
        }
        js.undefined()
    };
    "tcpClose" => |js, a, _e| {
        let sock_id = js.to_num(a[0]) as u32;
        let half_close = js.to_bool(a[1]);
        let h = host();
        if half_close {
            if let Some(s) = h.tcp_sockets.lock().unwrap().get(&sock_id) {
                let _ = s.tx.send(TcpCmd::HalfClose);
            }
        } else if let Some(s) = h.tcp_sockets.lock().unwrap().remove(&sock_id) {
            s.reader_abort.abort();
            let _ = s.tx.send(TcpCmd::Destroy);
        }
        js.undefined()
    };
    "fetch" => |js, a, _e| {
        let req_id = js.to_num(a[0]) as u32;
        let url_str = js.to_string(a[1]);
        let method_str = js.to_string(a[2]);
        let headers_str = js.to_string(a[3]);
        let body_opt = (!js.is_nullish(a[4])).then(|| Bytes::from(unsafe { js.view::<u8>(a[4]) }.to_vec()));
        let h = host();
        let client = h.http_client().clone();
        let tx = h.tx.clone();
        h.rt().spawn(async move {
            let run = async {
                let url = Url::parse(&url_str).map_err(|e| e.to_string())?;
                let method = Method::from_bytes(method_str.as_bytes()).map_err(|e| e.to_string())?;
                let mut hmap = HeaderMap::new();
                for line in headers_str.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && let (Ok(hn), Ok(hv)) = (
                            HeaderName::from_bytes(k.trim().as_bytes()),
                            HeaderValue::from_str(v.trim()),
                        )
                    {
                        hmap.append(hn, hv);
                    }
                }
                let mut rb = client.request(method, url).headers(hmap);
                if let Some(b) = body_opt {
                    rb = rb.body(b);
                }
                let resp = rb.send().await.map_err(|e| e.to_string())?;
                let status = resp.status().as_u16() as i32;
                let final_url = resp.url().to_string();
                let resp_headers: String = resp
                    .headers()
                    .iter()
                    .map(|(k, v)| format!("{}: {}\n", k.as_str(), String::from_utf8_lossy(v.as_bytes())))
                    .collect();
                let body = resp.bytes().await.map_err(|e| e.to_string())?.to_vec();
                Ok::<_, String>((status, final_url, resp_headers, body))
            };
            match run.await {
                Ok((status, url, headers, body)) => {
                    let _ = tx.send(HostEvent::FetchReply {
                        req_id,
                        status,
                        url,
                        headers,
                        body,
                        err: None,
                    });
                }
                Err(e) => {
                    let _ = tx.send(HostEvent::FetchReply {
                        req_id,
                        status: -1,
                        url: url_str,
                        headers: String::new(),
                        body: Vec::new(),
                        err: Some(e),
                    });
                }
            }
        });
        js.undefined()
    };
    "wsOpen" => |js, a, _e| {
        let ws_id = js.to_num(a[0]) as u32;
        let url_str = js.to_string(a[1]);
        let protocols_str = js.to_string(a[2]);
        let protocols: Vec<String> = protocols_str
            .split(',')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let h = host();
        let (out_tx, mut out_rx) = unbounded_channel::<Message>();
        h.ws_senders.lock().unwrap().insert(ws_id, out_tx);
        let h_task = h.clone();
        h.rt().spawn(async move {
            let shake = async {
                let mut to = Url::parse(&url_str).map_err(|e| e.to_string())?;
                let scheme = match to.scheme() {
                    "ws" | "http" => "http",
                    "wss" | "https" => "https",
                    _ => return Err("Invalid WebSocket scheme".to_string()),
                };
                to.set_scheme(scheme).map_err(|_| "Invalid WebSocket URL".to_string())?;
                let key = tokio_tungstenite::tungstenite::handshake::client::generate_key();
                let mut req = h_task
                    .ws_client()
                    .get(to)
                    .header("connection", "Upgrade")
                    .header("upgrade", "websocket")
                    .header("sec-websocket-version", "13")
                    .header("sec-websocket-key", &key);
                if !protocols.is_empty() {
                    req = req.header("sec-websocket-protocol", protocols.join(", "));
                }
                let resp = req.send().await.map_err(|e| e.to_string())?;
                let accept = resp
                    .headers()
                    .get("sec-websocket-accept")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let proto = resp
                    .headers()
                    .get("sec-websocket-protocol")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                if resp.status().as_u16() != 101
                    || accept
                        != tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes())
                {
                    return Err(format!("Unexpected WebSocket status {}", resp.status()));
                }
                let upgraded = resp.upgrade().await.map_err(|e| e.to_string())?;
                Ok::<_, String>((upgraded, proto))
            };
            let finish = |clean: bool, code: u16, reason: String| {
                h_task.ws_senders.lock().unwrap().remove(&ws_id);
                let _ = h_task.tx.send(HostEvent::WsEvent {
                    ws_id,
                    what: if clean { 2 } else { 3 },
                    code,
                    text: reason,
                    binary: None,
                });
            };
            let (stream, proto) = match shake.await {
                Ok(x) => x,
                Err(e) => {
                    finish(false, 1006, e);
                    return;
                }
            };
            let cfg = WebSocketConfig::default()
                .max_message_size(Some(256 << 20))
                .max_frame_size(Some(256 << 20));
            let (mut write, mut read) =
                tokio_tungstenite::WebSocketStream::from_raw_socket(stream, Role::Client, Some(cfg))
                    .await
                    .split();
            let _ = h_task.tx.send(HostEvent::WsEvent {
                ws_id,
                what: 0,
                code: 0,
                text: proto,
                binary: None,
            });
            loop {
                tokio::select! {
                    m = out_rx.recv() => match m {
                        Some(msg) => {
                            let is_close = matches!(msg, Message::Close(_));
                            if write.send(msg).await.is_err() {
                                finish(false, 1006, String::new());
                                return;
                            }
                            if is_close { break; }
                        }
                        None => break,
                    },
                    m = read.next() => match m {
                        Some(Ok(Message::Text(t))) => {
                            let _ = h_task.tx.send(HostEvent::WsEvent {
                                ws_id,
                                what: 1,
                                code: 0,
                                text: t.to_string(),
                                binary: None,
                            });
                        }
                        Some(Ok(Message::Binary(b))) => {
                            let _ = h_task.tx.send(HostEvent::WsEvent {
                                ws_id,
                                what: 1,
                                code: 0,
                                text: String::new(),
                                binary: Some(b.to_vec()),
                            });
                        }
                        Some(Ok(Message::Close(f))) => {
                            let _ = write.flush().await;
                            let (c, why) = f.map_or((1005, String::new()), |f| (f.code.into(), f.reason.to_string()));
                            finish(true, c, why);
                            return;
                        }
                        Some(Ok(_)) => { let _ = write.flush().await; }
                        Some(Err(_)) | None => {
                            finish(false, 1006, String::new());
                            return;
                        }
                    }
                }
            }
        });
        js.undefined()
    };
    "wsSend" => |js, a, _e| {
        let ws_id = js.to_num(a[0]) as u32;
        let is_text = js.to_bool(a[2]);
        let msg = if is_text {
            Message::text(js.to_string(a[1]))
        } else {
            Message::binary(unsafe { js.view::<u8>(a[1]) }.to_vec())
        };
        if let Some(tx) = host().ws_senders.lock().unwrap().get(&ws_id) {
            let _ = tx.send(msg);
        }
        js.undefined()
    };
    "wsClose" => |js, a, _e| {
        let ws_id = js.to_num(a[0]) as u32;
        let frame = (!js.is_nullish(a[1])).then(|| CloseFrame {
            code: (js.to_num(a[1]) as u16).into(),
            reason: js.to_string(a[2]).into(),
        });
        if let Some(tx) = host().ws_senders.lock().unwrap().get(&ws_id) {
            let _ = tx.send(Message::Close(frame));
        }
        js.undefined()
    };

    // ---- 8. Child Processes (`node:child_process`)
    "spawnSync" => |js, a, _e| {
        let file = js.to_string(a[0]);
        let args_val = a[1] as Obj;
        let args_len = js.to_num(js.get(args_val, "length")) as usize;
        let mut cmd_args = Vec::with_capacity(args_len);
        for i in 0..args_len {
            cmd_args.push(js.to_string(js.get(args_val, &i.to_string())));
        }
        let opts = a[2] as Obj;
        let cwd_v = js.get(opts, "cwd");
        let env_v = js.get(opts, "env");
        let inp_v = js.get(opts, "input");

        let mut cmd = StdCommand::new(&file);
        cmd.args(&cmd_args);
        if !js.is_nullish(cwd_v) {
            cmd.current_dir(js.to_string(cwd_v));
        }
        if !js.is_nullish(env_v) {
            cmd.env_clear();
            let env_obj = env_v as Obj;
            let elen = js.to_num(js.get(env_obj, "length")) as usize;
            for i in 0..elen {
                let kv = js.to_string(js.get(env_obj, &i.to_string()));
                if let Some((k, v)) = kv.split_once('=') {
                    cmd.env(k, v);
                }
            }
        }
        let input_bytes = (!js.is_nullish(inp_v)).then(|| unsafe { js.view::<u8>(inp_v) }.to_vec());
        cmd.stdin(if input_bytes.is_some() { Stdio::piped() } else { Stdio::null() });
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

        let out_obj = js.object();
        match cmd.spawn() {
            Ok(mut child) => {
                let pid = child.id();
                if let (Some(bytes), Some(mut stdin)) = (input_bytes, child.stdin.take()) {
                    std::thread::spawn(move || {
                        let _ = stdin.write_all(&bytes);
                    });
                }
                match child.wait_with_output() {
                    Ok(output) => {
                        js.set(out_obj, "pid", js.num(pid as f64));
                        match output.status.code() {
                            Some(code) => js.set(out_obj, "status", js.num(code as f64)),
                            None => js.set(out_obj, "status", js.null()),
                        }
                        match output.status.signal() {
                            Some(sig) => js.set(out_obj, "signal", js.str(signal_name(sig))),
                            None => js.set(out_obj, "signal", js.null()),
                        }
                        js.set(out_obj, "stdout", js.bytes(&output.stdout));
                        js.set(out_obj, "stderr", js.bytes(&output.stderr));
                    }
                    Err(e) => {
                        js.set(out_obj, "pid", js.num(pid as f64));
                        js.set(out_obj, "status", js.null());
                        js.set(out_obj, "signal", js.null());
                        js.set(out_obj, "stdout", js.bytes(&[]));
                        js.set(out_obj, "stderr", js.bytes(&[]));
                        js.set(out_obj, "errCode", js.str(io_err_code(&e)));
                        js.set(out_obj, "errMsg", js.str(&e.to_string()));
                    }
                }
            }
            Err(e) => {
                js.set(out_obj, "pid", js.num(0.0));
                js.set(out_obj, "status", js.null());
                js.set(out_obj, "signal", js.null());
                js.set(out_obj, "stdout", js.bytes(&[]));
                js.set(out_obj, "stderr", js.bytes(&[]));
                js.set(out_obj, "errCode", js.str(io_err_code(&e)));
                js.set(out_obj, "errMsg", js.str(&e.to_string()));
            }
        }
        out_obj as Val
    };
    "spawn" => |js, a, exc| {
        let proc_id = js.to_num(a[0]) as u32;
        let file = js.to_string(a[1]);
        let args_val = a[2] as Obj;
        let args_len = js.to_num(js.get(args_val, "length")) as usize;
        let mut cmd_args = Vec::with_capacity(args_len);
        for i in 0..args_len {
            cmd_args.push(js.to_string(js.get(args_val, &i.to_string())));
        }
        let opts = a[3] as Obj;
        let cwd_v = js.get(opts, "cwd");
        let env_v = js.get(opts, "env");
        let stdio_v = js.get(opts, "stdio");

        let mut stdio_modes = ["pipe".to_string(), "pipe".to_string(), "pipe".to_string()];
        if !js.is_nullish(stdio_v) {
            let so = stdio_v as Obj;
            for (i, slot) in stdio_modes.iter_mut().enumerate() {
                let sv = js.get(so, &i.to_string());
                if !js.is_nullish(sv) {
                    *slot = js.to_string(sv);
                }
            }
        }
        let map_stdio = |s: &str| match s {
            "inherit" => Stdio::inherit(),
            "ignore" => Stdio::null(),
            _ => Stdio::piped(),
        };

        let mut cmd = tokio::process::Command::new(&file);
        cmd.args(&cmd_args)
            .stdin(map_stdio(&stdio_modes[0]))
            .stdout(map_stdio(&stdio_modes[1]))
            .stderr(map_stdio(&stdio_modes[2]));
        if !js.is_nullish(cwd_v) {
            cmd.current_dir(js.to_string(cwd_v));
        }
        if !js.is_nullish(env_v) {
            cmd.env_clear();
            let env_obj = env_v as Obj;
            let elen = js.to_num(js.get(env_obj, "length")) as usize;
            for i in 0..elen {
                let kv = js.to_string(js.get(env_obj, &i.to_string()));
                if let Some((k, v)) = kv.split_once('=') {
                    cmd.env(k, v);
                }
            }
        }

        let h = host();
        let _guard = h.rt().enter();
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return throw_io(js, exc, "spawn", Some(&file), e),
        };
        let pid = child.id().unwrap_or(0);

        let stdin_tx = child.stdin.take().map(|mut stdin| {
            let (tx_in, mut rx_in) = unbounded_channel::<Option<Vec<u8>>>();
            h.rt().spawn(async move {
                while let Some(chunk) = rx_in.recv().await {
                    match chunk {
                        Some(bytes) => {
                            if stdin.write_all(&bytes).await.is_err() {
                                break;
                            }
                        }
                        None => {
                            let _ = stdin.shutdown().await;
                            break;
                        }
                    }
                }
            });
            tx_in
        });

        if let Some(mut stdout) = child.stdout.take() {
            let tx = h.tx.clone();
            h.rt().spawn(async move {
                let mut buf = [0u8; 16384];
                loop {
                    match stdout.read(&mut buf).await {
                        Ok(0) | Err(_) => {
                            let _ = tx.send(HostEvent::ProcData { proc_id, fd: 1, data: Vec::new() });
                            break;
                        }
                        Ok(n) => {
                            let _ = tx.send(HostEvent::ProcData { proc_id, fd: 1, data: buf[..n].to_vec() });
                        }
                    }
                }
            });
        }
        if let Some(mut stderr) = child.stderr.take() {
            let tx = h.tx.clone();
            h.rt().spawn(async move {
                let mut buf = [0u8; 16384];
                loop {
                    match stderr.read(&mut buf).await {
                        Ok(0) | Err(_) => {
                            let _ = tx.send(HostEvent::ProcData { proc_id, fd: 2, data: Vec::new() });
                            break;
                        }
                        Ok(n) => {
                            let _ = tx.send(HostEvent::ProcData { proc_id, fd: 2, data: buf[..n].to_vec() });
                        }
                    }
                }
            });
        }

        h.procs
            .lock()
            .unwrap()
            .insert(proc_id, ChildHandle { pid, stdin_tx });

        let h_wait = h.clone();
        h.rt().spawn(async move {
            match child.wait().await {
                Ok(status) => {
                    h_wait.procs.lock().unwrap().remove(&proc_id);
                    let _ = h_wait.tx.send(HostEvent::ProcExit {
                        proc_id,
                        status: status.code(),
                        signal: status.signal().map(|s| signal_name(s).to_string()),
                        err: None,
                    });
                }
                Err(e) => {
                    h_wait.procs.lock().unwrap().remove(&proc_id);
                    let _ = h_wait.tx.send(HostEvent::ProcExit {
                        proc_id,
                        status: None,
                        signal: None,
                        err: Some(format!("{}: {e}", io_err_code(&e))),
                    });
                }
            }
        });
        js.num(pid as f64)
    };
    "procWrite" => |js, a, _e| {
        let proc_id = js.to_num(a[0]) as u32;
        let payload = (!js.is_nullish(a[1])).then(|| unsafe { js.view::<u8>(a[1]) }.to_vec());
        if let Some(ch) = host().procs.lock().unwrap().get(&proc_id)
            && let Some(tx) = &ch.stdin_tx
        {
            let _ = tx.send(payload);
        }
        js.undefined()
    };
    "procKill" => |js, a, _e| {
        let proc_id = js.to_num(a[0]) as u32;
        let sig = js.to_num(a[1]) as i32;
        let pid = host().procs.lock().unwrap().get(&proc_id).map(|c| c.pid).unwrap_or(0);
        let ok = pid > 0 && unsafe { libc::kill(pid as i32, sig) == 0 };
        js.bool(ok)
    };
}

// ============================================================================
// CLI Parsing & Event Loop Driver
// ============================================================================

enum EntryMode {
    File(String),
    Eval { code: String, print: bool },
}

struct NodeCli {
    entry: EntryMode,
    input_esm: bool,
    exec_argv: Vec<String>,
    script_args: Vec<String>,
}

const NODE_HELP: &str = "vein run / vein test — Vein's Node.js v22 runtime

  vein run FILE [ARGS...]              run a JavaScript (.js, .mjs, .cjs) program
  vein run -e CODE [--] [ARGS...]      evaluate inline script
  vein run -p EXPR [--] [ARGS...]      evaluate expression and print result
  vein run --input-type=module -e CODE evaluate inline ES module
  vein test [FILES...]                 run node:test suites";

fn discover_test_files(dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for ent in entries {
        let name = ent.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), "node_modules" | ".git" | "target" | "vendor") {
            continue;
        }
        let path = ent.path();
        if ent.file_type().is_ok_and(|ft| ft.is_dir()) {
            discover_test_files(&path, out);
        } else if ent.file_type().is_ok_and(|ft| ft.is_file()) {
            let is_js = name.ends_with(".js") || name.ends_with(".mjs") || name.ends_with(".cjs");
            let in_test_dir = path.components().any(|c| matches!(c.as_os_str().to_str(), Some("test" | "tests")));
            let has_test_suffix = name.contains(".test.") || name.contains("_test.") || name.starts_with("test_") || name.starts_with("test.");
            if is_js && (has_test_suffix || in_test_dir) {
                out.push(path.to_string_lossy().into_owned());
            }
        }
    }
}

fn parse_run_cli(args: &[String]) -> Result<Option<NodeCli>, String> {
    let mut input_esm = false;
    let mut exec_argv = Vec::new();
    let mut eval_mode: Option<(String, bool)> = None;
    let mut i = 0usize;

    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-h" | "--help" => {
                println!("{NODE_HELP}");
                return Ok(None);
            }
            "-v" | "--version" => {
                println!("v22.0.0");
                return Ok(None);
            }
            "-e" | "--eval" | "-p" | "--print" | "-pe" => {
                let is_print = matches!(a, "-p" | "--print" | "-pe");
                let code = args
                    .get(i + 1)
                    .ok_or_else(|| format!("{a} requires a code argument"))?
                    .clone();
                exec_argv.push(a.to_string());
                exec_argv.push(code.clone());
                eval_mode = Some((code, is_print));
                i += 2;
                if args.get(i).is_some_and(|x| x == "--") {
                    i += 1;
                }
                let script_args = args[i..].to_vec();
                return Ok(Some(NodeCli {
                    entry: EntryMode::Eval {
                        code: eval_mode.unwrap().0,
                        print: is_print,
                    },
                    input_esm,
                    exec_argv,
                    script_args,
                }));
            }
            _ if a.starts_with("--eval=") => {
                let code = a["--eval=".len()..].to_string();
                exec_argv.push(a.to_string());
                i += 1;
                if args.get(i).is_some_and(|x| x == "--") {
                    i += 1;
                }
                return Ok(Some(NodeCli {
                    entry: EntryMode::Eval { code, print: false },
                    input_esm,
                    exec_argv,
                    script_args: args[i..].to_vec(),
                }));
            }
            _ if a.starts_with("--print=") => {
                let code = a["--print=".len()..].to_string();
                exec_argv.push(a.to_string());
                i += 1;
                if args.get(i).is_some_and(|x| x == "--") {
                    i += 1;
                }
                return Ok(Some(NodeCli {
                    entry: EntryMode::Eval { code, print: true },
                    input_esm,
                    exec_argv,
                    script_args: args[i..].to_vec(),
                }));
            }
            "--input-type=module" => {
                input_esm = true;
                exec_argv.push(a.to_string());
                i += 1;
            }
            "--input-type=commonjs" => {
                input_esm = false;
                exec_argv.push(a.to_string());
                i += 1;
            }
            "--input-type" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--input-type requires 'module' or 'commonjs'".to_string())?;
                input_esm = val == "module";
                exec_argv.push(a.to_string());
                exec_argv.push(val.clone());
                i += 2;
            }
            "--no-warnings"
            | "--experimental-sqlite"
            | "--enable-source-maps"
            | "--preserve-symlinks"
            | "--expose-gc"
            | "--no-deprecation"
            | "--trace-warnings" => {
                exec_argv.push(a.to_string());
                i += 1;
            }
            _ if a.starts_with("--conditions=") || a.starts_with("--max-old-space-size=") => {
                exec_argv.push(a.to_string());
                i += 1;
            }
            "--" => {
                i += 1;
                break;
            }
            _ if a.starts_with('-') && a != "-" => {
                return Err(format!("bad option: {a}"));
            }
            _ => break,
        }
    }

    if let Some((code, print)) = eval_mode {
        return Ok(Some(NodeCli {
            entry: EntryMode::Eval { code, print },
            input_esm,
            exec_argv,
            script_args: args[i..].to_vec(),
        }));
    }

    let Some(entry_file) = args.get(i) else {
        return Err("run needs a script file or -e / -p code".into());
    };
    Ok(Some(NodeCli {
        entry: EntryMode::File(entry_file.clone()),
        input_esm,
        exec_argv,
        script_args: args[i + 1..].to_vec(),
    }))
}

fn call_hook(js: Js, hooks: Obj, name: &str, args: &[Val]) -> Val {
    let f = js.get(hooks, name);
    match js.call(f, args) {
        Ok(v) => v,
        Err(e) => {
            let head = js.to_string(e);
            let stack = js.get(e as Obj, "stack");
            let text = if js.is_nullish(stack) {
                head
            } else {
                let st = js.to_string(stack);
                if st.is_empty() {
                    head
                } else if st.starts_with(&head) {
                    st
                } else {
                    format!("{head}\n{st}")
                }
            };
            eprintln!("{text}");
            js.undefined()
        }
    }
}

fn dispatch_event(js: Js, hooks: Obj, ev: HostEvent) {
    match ev {
        HostEvent::IoDone { req_id, err, bytes } => {
            let err_val = match err {
                Some(se) => make_js_error(
                    js,
                    "Error",
                    &format!("{}: {}", se.code, se.message),
                    Some(se.code),
                    Some(se.syscall),
                    se.path.as_deref(),
                ),
                None => js.null(),
            };
            call_hook(js, hooks, "io", &[js.num(req_id as f64), err_val, js.num(bytes as f64)]);
        }
        HostEvent::NetAccept {
            srv_id,
            sock_id,
            r_addr,
            r_port,
            l_addr,
            l_port,
        } => {
            call_hook(
                js,
                hooks,
                "netAccept",
                &[
                    js.num(srv_id as f64),
                    js.num(sock_id as f64),
                    js.str(&r_addr),
                    js.num(r_port as f64),
                    js.str(&l_addr),
                    js.num(l_port as f64),
                ],
            );
        }
        HostEvent::NetConnect {
            sock_id,
            l_addr,
            l_port,
            r_addr,
            r_port,
            err,
        } => {
            let err_val = err.as_deref().map_or_else(|| js.null(), |s| js.str(s));
            call_hook(
                js,
                hooks,
                "netConnect",
                &[
                    js.num(sock_id as f64),
                    js.str(&l_addr),
                    js.num(l_port as f64),
                    js.str(&r_addr),
                    js.num(r_port as f64),
                    err_val,
                ],
            );
        }
        HostEvent::NetData { sock_id, data } => {
            call_hook(js, hooks, "netData", &[js.num(sock_id as f64), js.bytes(&data)]);
        }
        HostEvent::NetClose { sock_id, err } => {
            let err_val = err.as_deref().map_or_else(|| js.null(), |s| js.str(s));
            call_hook(js, hooks, "netClose", &[js.num(sock_id as f64), err_val]);
        }
        HostEvent::FetchReply {
            req_id,
            status,
            url,
            headers,
            body,
            err,
        } => {
            let err_val = err.as_deref().map_or_else(|| js.null(), |s| js.str(s));
            call_hook(
                js,
                hooks,
                "fetchReply",
                &[
                    js.num(req_id as f64),
                    js.num(status as f64),
                    js.str(&url),
                    js.str(&headers),
                    js.bytes(&body),
                    err_val,
                ],
            );
        }
        HostEvent::WsEvent {
            ws_id,
            what,
            code,
            text,
            binary,
        } => {
            let (a, b) = match what {
                0 => (js.str(&text), js.undefined()),
                1 => match binary {
                    Some(bytes) => (js.bytes(&bytes), js.undefined()),
                    None => (js.str(&text), js.undefined()),
                },
                _ => (js.num(code as f64), js.str(&text)),
            };
            call_hook(js, hooks, "wsEvent", &[js.num(ws_id as f64), js.num(what as f64), a, b]);
        }
        HostEvent::ProcData { proc_id, fd, data } => {
            call_hook(
                js,
                hooks,
                "procData",
                &[js.num(proc_id as f64), js.num(fd as f64), js.bytes(&data)],
            );
        }
        HostEvent::ProcExit {
            proc_id,
            status,
            signal,
            err,
        } => {
            let st_val = status.map_or_else(|| js.null(), |c| js.num(c as f64));
            let sig_val = signal.as_deref().map_or_else(|| js.null(), |s| js.str(s));
            let err_val = err.as_deref().map_or_else(|| js.null(), |s| js.str(s));
            call_hook(
                js,
                hooks,
                "procExit",
                &[js.num(proc_id as f64), st_val, sig_val, err_val],
            );
        }
    }
}

fn run_single(cli: NodeCli) -> Result<i32, String> {
    veinkit::thread_enter();

    let (tx, rx): (Sender<HostEvent>, Receiver<HostEvent>) = mpsc::channel();
    let time_origin_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0);

    let env_map: BTreeMap<String, String> = std::env::vars().collect();
    let host_arc = Arc::new(Host {
        started: Instant::now(),
        time_origin_ms,
        tx,
        rt: OnceLock::new(),
        http_client: OnceLock::new(),
        ws_client: OnceLock::new(),
        env: RwLock::new(env_map),
        fds: Mutex::new(HashMap::new()),
        tcp_servers: Mutex::new(HashMap::new()),
        tcp_sockets: Mutex::new(HashMap::new()),
        next_accepted_sock_id: AtomicU32::new(100_000),
        ws_senders: Mutex::new(HashMap::new()),
        procs: Mutex::new(HashMap::new()),
        sqlite_dbs: Mutex::new(HashMap::new()),
        sqlite_stmts: Mutex::new(HashMap::new()),
        next_sql_id: AtomicU32::new(1),
    });

    CURRENT_HOST.with(|slot| *slot.borrow_mut() = Some(host_arc.clone()));

    let exec_path = std::env::current_exe()
        .ok()
        .and_then(|p| fs::canonicalize(&p).ok().or(Some(p)))
        .map_or_else(|| "vein".into(), |p| p.to_string_lossy().into_owned());

    let mut argv_strings = vec![exec_path.clone()];
    let resolved_entry = match &cli.entry {
        EntryMode::File(f) => {
            let p = Path::new(f);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                std::env::current_dir().unwrap_or_default().join(p)
            };
            let canon = fs::canonicalize(&abs).unwrap_or(abs);
            let s = canon.to_string_lossy().into_owned();
            argv_strings.push(s.clone());
            Some(s)
        }
        EntryMode::Eval { .. } => None,
    };
    argv_strings.extend(cli.script_args.iter().cloned());

    let js = Js::new();
    let n = js.object();
    for (name, func) in NATIVE_NODE {
        js.func(n, name, *func);
    }

    let argv_vals: Vec<Val> = argv_strings.iter().map(|s| js.str(s)).collect();
    let exec_argv_vals: Vec<Val> = cli.exec_argv.iter().map(|s| js.str(s)).collect();
    let is_tty = [
        unsafe { libc::isatty(0) == 1 },
        unsafe { libc::isatty(1) == 1 },
        unsafe { libc::isatty(2) == 1 },
    ];
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    };
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };

    js.set(n, "argv", js.array(&argv_vals));
    js.set(n, "argv0", js.str(&exec_path));
    js.set(n, "execPath", js.str(&exec_path));
    js.set(n, "execArgv", js.array(&exec_argv_vals));
    js.set(n, "pid", js.num(std::process::id() as f64));
    js.set(n, "ppid", js.num(unsafe { libc::getppid() } as f64));
    js.set(n, "platform", js.str(platform));
    js.set(n, "arch", js.str(arch));
    js.set(
        n,
        "isTTY",
        js.array(&[js.bool(is_tty[0]), js.bool(is_tty[1]), js.bool(is_tty[2])]),
    );
    js.set(n, "timeOrigin", js.num(host_arc.time_origin_ms));

    js.set(js.global(), "__vein_node", n);
    if let Err(e) = js.eval(include_str!("node.js"), "vein:node") {
        let msg = js.to_string(e);
        CURRENT_HOST.with(|slot| *slot.borrow_mut() = None);
        unsafe { js.release() };
        return Err(format!("failed to initialize node.js: {msg}"));
    }

    let hooks = js.get(n, "hooks") as Obj;
    js.protect(hooks);
    js.on_rejection(js.get(hooks, "rejected"));

    match &cli.entry {
        EntryMode::File(_) => {
            let entry_str = resolved_entry.as_deref().unwrap_or("");
            call_hook(js, hooks, "runMain", &[js.str(entry_str)]);
        }
        EntryMode::Eval { code, print } => {
            call_hook(
                js,
                hooks,
                "eval",
                &[js.str(code), js.bool(*print), js.bool(cli.input_esm)],
            );
        }
    }

    let exit_code = loop {
        while let Ok(ev) = rx.try_recv() {
            dispatch_event(js, hooks, ev);
        }

        let wait_ms = js.to_num(call_hook(js, hooks, "tick", &[js.num(host_arc.now_ms())]));
        let has_work = js.to_bool(call_hook(js, hooks, "hasWork", &[]));

        if wait_ms < 0.0 && !has_work {
            let code = js.to_num(call_hook(js, hooks, "onExit", &[])) as i32;
            break code;
        }

        if wait_ms == 0.0 {
            continue;
        } else if wait_ms > 0.0 {
            let dur = Duration::from_secs_f64((wait_ms / 1000.0).min(3600.0));
            if let Ok(ev) = rx.recv_timeout(dur) {
                dispatch_event(js, hooks, ev);
            }
        } else {
            match rx.recv() {
                Ok(ev) => dispatch_event(js, hooks, ev),
                Err(_) => {
                    let code = js.to_num(call_hook(js, hooks, "onExit", &[])) as i32;
                    break code;
                }
            }
        }
    };

    // Clean up SQLite statements before DBs drop
    {
        let stmts: Vec<_> = host_arc
            .sqlite_stmts
            .lock()
            .unwrap()
            .drain()
            .map(|(_, v)| v.stmt)
            .collect();
        for s in stmts {
            let _ = s.finalize();
        }
        let dbs: Vec<_> = host_arc
            .sqlite_dbs
            .lock()
            .unwrap()
            .drain()
            .map(|(_, db)| db)
            .collect();
        for db in dbs {
            let _ = db.close();
        }
    }

    CURRENT_HOST.with(|slot| *slot.borrow_mut() = None);
    let _ = io::stdout().flush();
    let _ = io::stderr().flush();
    unsafe { js.release() };
    Ok(exit_code)
}

/// Entry point invoked by `main.rs` for `vein run ...` (`test_mode = false`) and `vein test ...` (`test_mode = true`).
pub fn run(test_mode: bool, args: &[String]) -> Result<i32, String> {
    if !test_mode {
        let Some(cli) = parse_run_cli(args)? else {
            return Ok(0);
        };
        return run_single(cli);
    }

    // `vein test [FILES...]`
    let mut files = Vec::new();
    for a in args {
        if a == "-h" || a == "--help" {
            println!("{NODE_HELP}");
            return Ok(0);
        }
        if !a.starts_with('-') {
            files.push(a.clone());
        }
    }
    if files.is_empty() {
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        discover_test_files(&cwd, &mut files);
    }
    if files.is_empty() {
        return Err("no test files found".into());
    }
    if files.len() == 1 {
        return run_single(NodeCli {
            entry: EntryMode::File(files.remove(0)),
            input_esm: false,
            exec_argv: Vec::new(),
            script_args: Vec::new(),
        });
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut overall = 0;
    for f in files {
        let status = StdCommand::new(&exe)
            .arg("run")
            .arg(&f)
            .status()
            .map_err(|e| format!("{f}: {e}"))?;
        if !status.success() {
            overall = status.code().unwrap_or(1);
        }
    }
    Ok(overall)
}
