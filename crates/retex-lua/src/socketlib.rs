//! luasocket's `socket` and `socket.core`, which LuaTeX carries (in
//! `texlua` always, when typesetting with `--socket` or full shell
//! escape): TCP and UDP over `std::net`, with `socket.url`,
//! `socket.headers` and a plain-HTTP `socket.http` in Lua. Written after
//! luasocket's reference manual and observed texlua behaviour (the
//! values `send` and `receive` return, timeouts as floats, ports from
//! `getsockname` as strings); no luasocket code was read.
//!
//! Not provided: `socket.ftp`, `socket.smtp` and `socket.tp`; HTTPS;
//! `dns.tohostname` beyond addresses it can answer without the system's
//! resolver (std has no reverse lookup).

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mlua::{
    AnyUserData, Lua, MetaMethod, MultiValue, Table, UserData, UserDataMethods, Value, Variadic,
};

const SOCKET_LUA: &str = include_str!("socket.lua");
const URL_LUA: &str = include_str!("socket_url.lua");
const HEADERS_LUA: &str = include_str!("socket_headers.lua");
const HTTP_LUA: &str = include_str!("socket_http.lua");

/// Makes `socket`, `socket.core`, `socket.url`, `socket.headers` and
/// `socket.http` available to `require`, and sets the global `socket`.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let package: Table = lua.globals().get("package")?;
    let preload: Table = package.get("preload")?;
    preload.set("socket.core", lua.create_function(|lua, ()| core(lua))?)?;
    for (name, code) in [
        ("socket", SOCKET_LUA),
        ("socket.url", URL_LUA),
        ("socket.headers", HEADERS_LUA),
        ("socket.http", HTTP_LUA),
    ] {
        preload.set(
            name,
            lua.create_function(move |lua, ()| {
                let v: Value = lua.load(code).set_name(format!("={name}")).call(())?;
                Ok(v)
            })?,
        )?;
    }
    // As in texlua, the global `socket` with its submodules loaded.
    let require: mlua::Function = lua.globals().get("require")?;
    let socket: Table = require.call("socket")?;
    for (field, name) in [
        ("url", "socket.url"),
        ("headers", "socket.headers"),
        ("http", "socket.http"),
    ] {
        socket.set(field, require.call::<Value>(name)?)?;
    }
    lua.globals().set("socket", socket)
}

fn elapsed(start: Instant) -> f64 {
    start.elapsed().as_secs_f64()
}

/// luasocket's error strings for I/O errors.
fn message(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => "timeout".into(),
        ErrorKind::ConnectionRefused => "connection refused".into(),
        ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => {
            "closed".into()
        }
        ErrorKind::AddrInUse => "address already in use".into(),
        ErrorKind::AddrNotAvailable => "address not available".into(),
        ErrorKind::PermissionDenied => "permission denied".into(),
        _ => e.to_string(),
    }
}

/// The message of a failed lookup in `connect` and `bind` (getaddrinfo's).
const LOOKUP_FAILED: &str = "host or service not provided, or not known";

/// The addresses of `host` (`*` any) and `port`, of the family asked.
fn resolve(host: &str, port: u16, family: Family) -> Result<Vec<SocketAddr>, String> {
    let host = match host {
        "*" if family == Family::Inet6 => "::",
        "*" => "0.0.0.0",
        h => h,
    };
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|_| LOOKUP_FAILED.to_string())?
        .filter(|a| match family {
            Family::Inet => a.is_ipv4(),
            Family::Inet6 => a.is_ipv6(),
            Family::Any => true,
        })
        .collect();
    if addrs.is_empty() {
        return Err(LOOKUP_FAILED.into());
    }
    Ok(addrs)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Inet,
    Inet6,
    Any,
}

impl Family {
    fn name(self, addr: Option<&SocketAddr>) -> &'static str {
        match (self, addr) {
            (_, Some(SocketAddr::V6(_))) | (Family::Inet6, None) => "inet6",
            _ => "inet",
        }
    }
}

fn timeout_of(t: Option<f64>) -> Option<Duration> {
    t.filter(|t| *t >= 0.0)
        .map(|t| Duration::from_secs_f64(t.max(1e-6)))
}

fn name_triple(lua: &Lua, a: std::io::Result<SocketAddr>) -> mlua::Result<MultiValue> {
    match a {
        Ok(a) => (
            a.ip().to_string(),
            a.port().to_string(),
            if a.is_ipv6() { "inet6" } else { "inet" },
        )
            .into_lua_multi(lua),
        Err(e) => (Value::Nil, message(&e)).into_lua_multi(lua),
    }
}

use mlua::IntoLuaMulti;

enum TcpState {
    Master,
    Bound(TcpListener),
    Server(TcpListener),
    Client { stream: TcpStream, buf: Vec<u8> },
    Closed,
}

/// The sockets the document's Lua has open (made and neither closed nor
/// collected), in every Lua state of the process.
static OPEN: AtomicUsize = AtomicUsize::new(0);

/// The number of sockets open in Lua (see [`crate::open_sockets`]).
pub fn open_sockets() -> usize {
    OPEN.load(Ordering::Relaxed)
}

/// Counts one open socket in [`OPEN`] while it lives.
struct Open;

impl Open {
    fn new() -> Option<Open> {
        OPEN.fetch_add(1, Ordering::Relaxed);
        Some(Open)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Tcp {
    state: TcpState,
    /// `None` once closed.
    _open: Option<Open>,
    /// Whether anything was read from the connection.
    got_data: bool,
    family: Family,
    timeout: Option<f64>,
}

impl Tcp {
    fn new(family: Family) -> Self {
        Tcp {
            state: TcpState::Master,
            _open: Open::new(),
            got_data: false,
            family,
            timeout: None,
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            TcpState::Master | TcpState::Bound(_) | TcpState::Closed => "master",
            TcpState::Server(_) => "server",
            TcpState::Client { .. } => "client",
        }
    }

    /// Reads more into the buffer: false at the end of the stream.
    fn fill(stream: &mut TcpStream, buf: &mut Vec<u8>) -> Result<bool, String> {
        let mut chunk = [0u8; 8192];
        match stream.read(&mut chunk) {
            Ok(0) => Ok(false),
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => Ok(true),
            Err(e) => Err(message(&e)),
        }
    }

    /// `receive(pattern, prefix)`: the data, or the error and what was
    /// read.
    fn receive(&mut self, pattern: Value, prefix: &[u8]) -> Result<Vec<u8>, (String, Vec<u8>)> {
        let TcpState::Client { stream, buf } = &mut self.state else {
            return Err(("closed".into(), Vec::new()));
        };
        if !buf.is_empty() {
            self.got_data = true;
        }
        let _ = stream.set_read_timeout(timeout_of(self.timeout));
        let mut out = prefix.to_vec();
        let take = |buf: &mut Vec<u8>, n: usize| buf.drain(..n).collect::<Vec<u8>>();
        match pattern {
            Value::Integer(_) | Value::Number(_) => {
                let n = match pattern {
                    Value::Integer(i) => i.max(0) as usize,
                    Value::Number(f) => f.max(0.0) as usize,
                    _ => 0,
                };
                while buf.len() < n {
                    match Self::fill(stream, buf) {
                        Ok(true) => {}
                        Ok(false) => {
                            out.extend(take(buf, buf.len()));
                            return Err(("closed".into(), out));
                        }
                        Err(e) => {
                            out.extend(take(buf, buf.len()));
                            return Err((e, out));
                        }
                    }
                }
                out.extend(take(buf, n));
                Ok(out)
            }
            // All up to the end of the stream; "closed" if there was
            // nothing (observed).
            Value::String(s) if matches!(&*s.as_bytes(), b"*a" | b"a") => loop {
                match Self::fill(stream, buf) {
                    Ok(true) => {}
                    Ok(false) => {
                        let empty = buf.is_empty();
                        out.extend(take(buf, buf.len()));
                        return if empty && !self.got_data {
                            Err(("closed".into(), out))
                        } else {
                            Ok(out)
                        };
                    }
                    Err(e) => {
                        out.extend(take(buf, buf.len()));
                        return Err((e, out));
                    }
                }
            },
            _ => loop {
                // A line: up to LF, without it and without CRs.
                if let Some(i) = buf.iter().position(|&b| b == b'\n') {
                    let line = take(buf, i + 1);
                    out.extend(line[..i].iter().filter(|&&b| b != b'\r'));
                    return Ok(out);
                }
                match Self::fill(stream, buf) {
                    Ok(true) => {}
                    Ok(false) => {
                        out.extend(take(buf, buf.len()).into_iter().filter(|&b| b != b'\r'));
                        return Err(("closed".into(), out));
                    }
                    Err(e) => {
                        out.extend(take(buf, buf.len()).into_iter().filter(|&b| b != b'\r'));
                        return Err((e, out));
                    }
                }
            },
        }
    }

    /// Whether `receive` would return without waiting (for `select`).
    fn readable(&mut self) -> bool {
        match &mut self.state {
            TcpState::Client { stream, buf } => {
                if !buf.is_empty() {
                    return true;
                }
                let _ = stream.set_nonblocking(true);
                let mut b = [0u8; 1];
                let r = stream.peek(&mut b);
                let _ = stream.set_nonblocking(false);
                !matches!(r, Err(ref e) if e.kind() == ErrorKind::WouldBlock)
            }
            TcpState::Server(l) => {
                // A pending connection is taken now and kept for `accept`.
                let _ = l.set_nonblocking(true);
                let r = l.accept();
                let _ = l.set_nonblocking(false);
                match r {
                    Ok((s, _)) => {
                        PENDING.with(|p| p.borrow_mut().push((l.local_addr().ok(), s)));
                        true
                    }
                    Err(_) => PENDING.with(|p| {
                        let a = l.local_addr().ok();
                        p.borrow().iter().any(|(k, _)| *k == a)
                    }),
                }
            }
            _ => false,
        }
    }
}

thread_local! {
    /// Connections taken by `select` from a server before `accept`.
    static PENDING: std::cell::RefCell<Vec<(Option<SocketAddr>, TcpStream)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn pending_for(l: &TcpListener) -> Option<TcpStream> {
    let a = l.local_addr().ok();
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        let i = p.iter().position(|(k, _)| *k == a)?;
        Some(p.remove(i).1)
    })
}

fn lstr(lua: &Lua, b: &[u8]) -> mlua::Result<Value> {
    Ok(Value::String(lua.create_string(b)?))
}

impl UserData for Tcp {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!("tcp{{{}}}: {:p}", this.kind(), this as *const Tcp))
        });
        m.add_method("class", |_, this, ()| Ok(format!("tcp{{{}}}", this.kind())));
        m.add_method("getfamily", |_, this, ()| {
            let a = match &this.state {
                TcpState::Client { stream, .. } => stream.local_addr().ok(),
                TcpState::Bound(l) | TcpState::Server(l) => l.local_addr().ok(),
                _ => None,
            };
            Ok(this.family.name(a.as_ref()))
        });
        m.add_method_mut(
            "settimeout",
            |_, this, (t, _mode): (Option<f64>, Option<String>)| {
                this.timeout = t.filter(|t| *t >= 0.0);
                Ok(1.0)
            },
        );
        m.add_method("gettimeout", |_, this, ()| {
            Ok((this.timeout.unwrap_or(-1.0), -1.0))
        });
        m.add_method_mut("connect", |lua, this, (host, port): (String, u16)| {
            let addrs = match resolve(&host, port, this.family) {
                Ok(a) => a,
                Err(e) => return (Value::Nil, e).into_lua_multi(lua),
            };
            let mut last = String::from(LOOKUP_FAILED);
            for a in addrs {
                let r = match timeout_of(this.timeout) {
                    Some(d) => TcpStream::connect_timeout(&a, d),
                    None => TcpStream::connect(a),
                };
                match r {
                    Ok(stream) => {
                        this.state = TcpState::Client {
                            stream,
                            buf: Vec::new(),
                        };
                        return 1.0.into_lua_multi(lua);
                    }
                    Err(e) => last = message(&e),
                }
            }
            (Value::Nil, last).into_lua_multi(lua)
        });
        m.add_method_mut("bind", |lua, this, (host, port): (String, u16)| {
            let r = resolve(&host, port, this.family)
                .and_then(|a| TcpListener::bind(&a[..]).map_err(|e| message(&e)));
            match r {
                Ok(l) => {
                    this.state = TcpState::Bound(l);
                    1.0.into_lua_multi(lua)
                }
                Err(e) => (Value::Nil, e).into_lua_multi(lua),
            }
        });
        m.add_method_mut(
            "listen",
            |lua, this, _backlog: Option<i64>| match std::mem::replace(
                &mut this.state,
                TcpState::Closed,
            ) {
                TcpState::Bound(l) | TcpState::Server(l) => {
                    this.state = TcpState::Server(l);
                    1.0.into_lua_multi(lua)
                }
                other => {
                    this.state = other;
                    (Value::Nil, "not bound").into_lua_multi(lua)
                }
            },
        );
        m.add_method_mut("accept", |lua, this, ()| {
            let TcpState::Server(l) = &this.state else {
                return (Value::Nil, "closed").into_lua_multi(lua);
            };
            if let Some(stream) = pending_for(l) {
                let c = Tcp {
                    state: TcpState::Client {
                        stream,
                        buf: Vec::new(),
                    },
                    _open: Open::new(),
                    family: this.family,
                    timeout: None,
                    got_data: false,
                };
                return lua.create_userdata(c)?.into_lua_multi(lua);
            }
            let r = match timeout_of(this.timeout) {
                None => l.accept().map(|(s, _)| s).map_err(|e| message(&e)),
                Some(d) => {
                    let start = Instant::now();
                    let _ = l.set_nonblocking(true);
                    let r = loop {
                        match l.accept() {
                            Ok((s, _)) => break Ok(s),
                            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                                if start.elapsed() >= d {
                                    break Err("timeout".to_string());
                                }
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            Err(e) => break Err(message(&e)),
                        }
                    };
                    let _ = l.set_nonblocking(false);
                    r.inspect(|s| {
                        let _ = s.set_nonblocking(false);
                    })
                }
            };
            match r {
                Ok(stream) => {
                    let c = Tcp {
                        state: TcpState::Client {
                            stream,
                            buf: Vec::new(),
                        },
                        family: this.family,
                        timeout: None,
                        _open: Open::new(),
                        got_data: false,
                    };
                    lua.create_userdata(c)?.into_lua_multi(lua)
                }
                Err(e) => (Value::Nil, e).into_lua_multi(lua),
            }
        });
        m.add_method_mut(
            "send",
            |lua, this, (data, i, j): (mlua::LuaString, Option<i64>, Option<i64>)| {
                let start = Instant::now();
                let bytes = data.as_bytes();
                let len = bytes.len() as i64;
                let norm = |k: i64| {
                    if k < 0 {
                        (len + k + 1).max(0)
                    } else {
                        k.min(len)
                    }
                };
                let i = norm(i.unwrap_or(1)).max(1);
                let j = norm(j.unwrap_or(-1));
                let TcpState::Client { stream, .. } = &mut this.state else {
                    return (Value::Nil, "closed", (i - 1) as f64, elapsed(start))
                        .into_lua_multi(lua);
                };
                let _ = stream.set_write_timeout(timeout_of(this.timeout));
                let part = if i <= j {
                    &bytes[(i - 1) as usize..j as usize]
                } else {
                    &[][..]
                };
                let mut sent = 0usize;
                while sent < part.len() {
                    match stream.write(&part[sent..]) {
                        Ok(0) => {
                            return (
                                Value::Nil,
                                "closed",
                                (i - 1 + sent as i64) as f64,
                                elapsed(start),
                            )
                                .into_lua_multi(lua);
                        }
                        Ok(n) => sent += n,
                        Err(e) if e.kind() == ErrorKind::Interrupted => {}
                        Err(e) => {
                            return (
                                Value::Nil,
                                message(&e),
                                (i - 1 + sent as i64) as f64,
                                elapsed(start),
                            )
                                .into_lua_multi(lua);
                        }
                    }
                }
                (j.max(i - 1) as f64, Value::Nil, Value::Nil, elapsed(start)).into_lua_multi(lua)
            },
        );
        m.add_method_mut(
            "receive",
            |lua, this, (pattern, prefix): (Option<Value>, Option<mlua::LuaString>)| {
                let start = Instant::now();
                let prefix = prefix.map(|p| p.as_bytes().to_vec()).unwrap_or_default();
                let r = this.receive(pattern.unwrap_or(Value::Nil), &prefix);
                if match &r {
                    Ok(d) | Err((_, d)) => d.len() > prefix.len(),
                } {
                    this.got_data = true;
                }
                match r {
                    Ok(d) => {
                        (lstr(lua, &d)?, Value::Nil, Value::Nil, elapsed(start)).into_lua_multi(lua)
                    }
                    Err((e, partial)) => {
                        (Value::Nil, e, lstr(lua, &partial)?, elapsed(start)).into_lua_multi(lua)
                    }
                }
            },
        );
        m.add_method_mut("close", |_, this, ()| {
            if let TcpState::Client { stream, .. } = &this.state {
                let _ = stream.shutdown(Shutdown::Both);
            }
            this.state = TcpState::Closed;
            this._open = None;
            Ok(1.0)
        });
        m.add_method("shutdown", |_, this, how: Option<String>| {
            if let TcpState::Client { stream, .. } = &this.state {
                let how = match how.as_deref() {
                    Some("send") => Shutdown::Write,
                    Some("receive") => Shutdown::Read,
                    _ => Shutdown::Both,
                };
                let _ = stream.shutdown(how);
            }
            Ok(1.0)
        });
        m.add_method("getpeername", |lua, this, ()| match &this.state {
            TcpState::Client { stream, .. } => name_triple(lua, stream.peer_addr()),
            _ => (Value::Nil, "Bad file descriptor").into_lua_multi(lua),
        });
        m.add_method("getsockname", |lua, this, ()| match &this.state {
            TcpState::Client { stream, .. } => name_triple(lua, stream.local_addr()),
            TcpState::Bound(l) | TcpState::Server(l) => name_triple(lua, l.local_addr()),
            _ => (Value::Nil, "Bad file descriptor").into_lua_multi(lua),
        });
        m.add_method("setoption", |_, this, (name, v): (String, Value)| {
            if let TcpState::Client { stream, .. } = &this.state
                && name == "tcp-nodelay"
            {
                let _ = stream.set_nodelay(!matches!(v, Value::Nil | Value::Boolean(false)));
            }
            Ok(1.0)
        });
        m.add_method("getoption", |_, _, _name: String| Ok(Value::Nil));
        m.add_method("getfd", |_, _, ()| Ok(-1));
        m.add_method("setfd", |_, _, _fd: Value| Ok(()));
        m.add_method("dirty", |_, this, ()| {
            Ok(matches!(&this.state, TcpState::Client { buf, .. } if !buf.is_empty()))
        });
        m.add_method("getstats", |_, _, ()| Ok((0.0, 0.0, 0.0)));
        m.add_method("setstats", |_, _, _: MultiValue| Ok(1.0));
    }
}

struct Udp {
    sock: Option<UdpSocket>,
    /// `None` once closed.
    _open: Option<Open>,
    family: Family,
    timeout: Option<f64>,
    connected: bool,
}

impl Udp {
    /// The socket, bound to any address on first use.
    fn sock(&mut self) -> Result<&UdpSocket, String> {
        if self.sock.is_none() {
            let any = if self.family == Family::Inet6 {
                "[::]:0"
            } else {
                "0.0.0.0:0"
            };
            self.sock = Some(UdpSocket::bind(any).map_err(|e| message(&e))?);
        }
        let s = self.sock.as_ref().unwrap();
        let _ = s.set_read_timeout(timeout_of(self.timeout));
        let _ = s.set_write_timeout(timeout_of(self.timeout));
        Ok(s)
    }
}

impl UserData for Udp {
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            let kind = if this.connected {
                "connected"
            } else {
                "unconnected"
            };
            Ok(format!("udp{{{kind}}}: {:p}", this as *const Udp))
        });
        m.add_method("class", |_, this, ()| {
            Ok(if this.connected {
                "udp{connected}"
            } else {
                "udp{unconnected}"
            })
        });
        m.add_method("getfamily", |_, this, ()| Ok(this.family.name(None)));
        m.add_method_mut("settimeout", |_, this, t: Option<f64>| {
            this.timeout = t.filter(|t| *t >= 0.0);
            Ok(1.0)
        });
        m.add_method("gettimeout", |_, this, ()| Ok(this.timeout.unwrap_or(-1.0)));
        m.add_method_mut("setsockname", |lua, this, (host, port): (String, u16)| {
            let r = resolve(&host, port, this.family)
                .and_then(|a| UdpSocket::bind(&a[..]).map_err(|e| message(&e)));
            match r {
                Ok(s) => {
                    this.sock = Some(s);
                    1.0.into_lua_multi(lua)
                }
                Err(e) => (Value::Nil, e).into_lua_multi(lua),
            }
        });
        m.add_method_mut(
            "setpeername",
            |lua, this, (host, port): (String, Option<u16>)| {
                if host == "*" {
                    this.connected = false;
                    return 1.0.into_lua_multi(lua);
                }
                let r = resolve(&host, port.unwrap_or(0), this.family).and_then(|a| {
                    let s = this.sock()?;
                    s.connect(&a[..]).map_err(|e| message(&e))
                });
                match r {
                    Ok(()) => {
                        this.connected = true;
                        1.0.into_lua_multi(lua)
                    }
                    Err(e) => (Value::Nil, e).into_lua_multi(lua),
                }
            },
        );
        m.add_method_mut("send", |lua, this, data: mlua::LuaString| {
            let r = this
                .sock()
                .and_then(|s| s.send(&data.as_bytes()).map_err(|e| message(&e)));
            match r {
                Ok(n) => (n as f64).into_lua_multi(lua),
                Err(e) => (Value::Nil, e).into_lua_multi(lua),
            }
        });
        m.add_method_mut(
            "sendto",
            |lua, this, (data, host, port): (mlua::LuaString, String, u16)| {
                let r = resolve(&host, port, this.family).and_then(|a| {
                    let s = this.sock()?;
                    s.send_to(&data.as_bytes(), a[0]).map_err(|e| message(&e))
                });
                match r {
                    Ok(n) => (n as f64).into_lua_multi(lua),
                    Err(e) => (Value::Nil, e).into_lua_multi(lua),
                }
            },
        );
        m.add_method_mut("receive", |lua, this, size: Option<usize>| {
            let mut b = vec![0u8; size.unwrap_or(8192)];
            let r = this
                .sock()
                .and_then(|s| s.recv(&mut b).map_err(|e| message(&e)));
            match r {
                Ok(n) => lstr(lua, &b[..n])?.into_lua_multi(lua),
                Err(e) => (Value::Nil, e).into_lua_multi(lua),
            }
        });
        m.add_method_mut("receivefrom", |lua, this, size: Option<usize>| {
            let mut b = vec![0u8; size.unwrap_or(8192)];
            let r = this
                .sock()
                .and_then(|s| s.recv_from(&mut b).map_err(|e| message(&e)));
            match r {
                Ok((n, a)) => {
                    (lstr(lua, &b[..n])?, a.ip().to_string(), a.port() as i64).into_lua_multi(lua)
                }
                Err(e) => (Value::Nil, e).into_lua_multi(lua),
            }
        });
        m.add_method("getsockname", |lua, this, ()| match &this.sock {
            Some(s) => name_triple(lua, s.local_addr()),
            None => (Value::Nil, "Bad file descriptor").into_lua_multi(lua),
        });
        m.add_method("getpeername", |lua, this, ()| match &this.sock {
            Some(s) if this.connected => name_triple(lua, s.peer_addr()),
            _ => (Value::Nil, "Bad file descriptor").into_lua_multi(lua),
        });
        m.add_method_mut("close", |_, this, ()| {
            this.sock = None;
            this._open = None;
            this.connected = false;
            Ok(1.0)
        });
        m.add_method("setoption", |_, this, (name, v): (String, Value)| {
            if let Some(s) = &this.sock
                && name == "broadcast"
            {
                let _ = s.set_broadcast(!matches!(v, Value::Nil | Value::Boolean(false)));
            }
            Ok(1.0)
        });
        m.add_method("getoption", |_, _, _name: String| Ok(Value::Nil));
        m.add_method("getfd", |_, _, ()| Ok(-1));
        m.add_method("setfd", |_, _, _fd: Value| Ok(()));
        m.add_method("dirty", |_, _, ()| Ok(false));
    }
}

/// The host's name, without the system's resolver library.
fn hostname() -> String {
    for f in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(s) = std::fs::read_to_string(f)
            && !s.trim().is_empty()
        {
            return s.trim().to_string();
        }
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "localhost".into())
}

fn dns(lua: &Lua) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("gethostname", lua.create_function(|_, ()| Ok(hostname()))?)?;
    // `toip(name)`: the first address, and a table of the name, its
    // aliases and its addresses.
    let info = |lua: &Lua, name: &str, ips: &[IpAddr]| -> mlua::Result<Table> {
        let r = lua.create_table()?;
        r.set("name", name)?;
        r.set("alias", lua.create_table()?)?;
        r.set(
            "ip",
            lua.create_sequence_from(ips.iter().map(|i| i.to_string()))?,
        )?;
        Ok(r)
    };
    t.set(
        "toip",
        lua.create_function(move |lua, name: String| {
            let ips: Vec<IpAddr> = match (name.as_str(), 0).to_socket_addrs() {
                Ok(a) => {
                    let mut v: Vec<IpAddr> = a.map(|a| a.ip()).filter(|i| i.is_ipv4()).collect();
                    v.dedup();
                    v
                }
                Err(_) => Vec::new(),
            };
            match ips.first() {
                Some(ip) => (ip.to_string(), info(lua, &name, &ips)?).into_lua_multi(lua),
                None => (Value::Nil, "host not found").into_lua_multi(lua),
            }
        })?,
    )?;
    t.set(
        "tohostname",
        lua.create_function(move |lua, name: String| {
            // Without a reverse lookup: the local addresses and names.
            let ips: Vec<IpAddr> = (name.as_str(), 0)
                .to_socket_addrs()
                .map(|a| a.map(|a| a.ip()).collect())
                .unwrap_or_default();
            let host = if ips.iter().any(|i| i.is_loopback()) {
                Some("localhost".to_string())
            } else if name.parse::<IpAddr>().is_err() && !ips.is_empty() {
                Some(name.clone())
            } else {
                None
            };
            match host {
                Some(h) => (h.clone(), info(lua, &h, &ips)?).into_lua_multi(lua),
                None => (Value::Nil, "host not found").into_lua_multi(lua),
            }
        })?,
    )?;
    t.set(
        "getaddrinfo",
        lua.create_function(
            |lua, name: String| match (name.as_str(), 0).to_socket_addrs() {
                Ok(a) => {
                    let r = lua.create_table()?;
                    for a in a {
                        let e = lua.create_table()?;
                        e.set("family", if a.is_ipv6() { "inet6" } else { "inet" })?;
                        e.set("addr", a.ip().to_string())?;
                        r.push(e)?;
                    }
                    r.into_lua_multi(lua)
                }
                Err(_) => (Value::Nil, "host not found").into_lua_multi(lua),
            },
        )?,
    )?;
    Ok(t)
}

fn core(lua: &Lua) -> mlua::Result<Table> {
    let loaded: Table = lua.globals().get::<Table>("package")?.get("loaded")?;
    if let Ok(t) = loaded.get::<Table>("socket.core") {
        return Ok(t);
    }
    let t = lua.create_table()?;
    t.set("_VERSION", "LuaSocket 3.0-rc1")?;
    t.set("_DEBUG", false)?;
    t.set("_SETSIZE", 1024)?;
    t.set("_SOCKETINVALID", -1)?;
    t.set("_DATAGRAMSIZE", 8192)?;
    t.set(
        "gettime",
        lua.create_function(|_, ()| {
            Ok(std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0))
        })?,
    )?;
    t.set(
        "sleep",
        lua.create_function(|_, s: f64| {
            if s > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(s.min(1e9)));
            }
            Ok(())
        })?,
    )?;
    t.set(
        "skip",
        lua.create_function(|_, (n, rest): (i64, Variadic<Value>)| {
            Ok(Variadic::from_iter(
                rest.into_iter().skip(n.max(0) as usize),
            ))
        })?,
    )?;
    let new = |f: Family| move |lua: &Lua, ()| lua.create_userdata(Tcp::new(f));
    t.set("tcp", lua.create_function(new(Family::Any))?)?;
    t.set("tcp4", lua.create_function(new(Family::Inet))?)?;
    t.set("tcp6", lua.create_function(new(Family::Inet6))?)?;
    let newu = |f: Family| {
        move |lua: &Lua, ()| {
            lua.create_userdata(Udp {
                sock: None,
                _open: Open::new(),
                family: f,
                timeout: None,
                connected: false,
            })
        }
    };
    t.set("udp", lua.create_function(newu(Family::Inet))?)?;
    t.set("udp4", lua.create_function(newu(Family::Inet))?)?;
    t.set("udp6", lua.create_function(newu(Family::Inet6))?)?;
    // `select(recvt, sendt, timeout)`: TCP sockets ready to read (data
    // waiting, end of stream, or a connection to accept) and all of
    // `sendt` as writable, polled every millisecond.
    t.set(
        "select",
        lua.create_function(
            |lua, (recvt, sendt, timeout): (Option<Table>, Option<Table>, Option<f64>)| {
                let start = Instant::now();
                let readable = lua.create_table()?;
                let writable = lua.create_table()?;
                if let Some(s) = &sendt {
                    for v in s.sequence_values::<AnyUserData>().flatten() {
                        writable.push(v.clone())?;
                        writable.set(v, true)?;
                    }
                }
                loop {
                    if let Some(r) = &recvt {
                        for v in r.sequence_values::<AnyUserData>().flatten() {
                            let ready = match v.borrow_mut::<Tcp>() {
                                Ok(mut t) => t.readable(),
                                Err(_) => false,
                            };
                            if ready {
                                readable.push(v.clone())?;
                                readable.set(v, true)?;
                            }
                        }
                    }
                    let waited = timeout_of(timeout).is_some_and(|d| start.elapsed() >= d);
                    if readable.raw_len() > 0 || writable.raw_len() > 0 || waited {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                let none = readable.raw_len() == 0 && writable.raw_len() == 0;
                (
                    readable,
                    writable,
                    if none { Some("timeout") } else { None },
                )
                    .into_lua_multi(lua)
            },
        )?,
    )?;
    t.set("dns", dns(lua)?)?;
    loaded.set("socket.core", t.clone())?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use mlua::Lua;

    fn eval(code: &str) -> String {
        let lua = Lua::new();
        crate::mimelib::install(&lua).unwrap();
        super::install(&lua).unwrap();
        lua.load(code).eval::<String>().unwrap()
    }

    // The expected values are texlua's (LuaTeX 1.22).
    #[test]
    fn tcp_as_texlua() {
        assert_eq!(
            eval(
                r##"local s = require("socket")
                local srv = s.bind("127.0.0.1", 0)
                local _, port = srv:getsockname()
                local c = s.connect("127.0.0.1", port)
                local a = srv:accept()
                local r = {tostring(srv):match("^tcp{%a+}"), type(port), tostring(a):match("^tcp{%a+}"),
                  tostring(c:send("line1\r\nline2\nrest", 1)), tostring(c:send("xyz", 2, 3))}
                c:close()
                for _, p in ipairs({"*l", "*l", 2, "*a"}) do r[#r + 1] = a:receive(p) end
                local d, e, partial = a:receive()
                r[#r + 1] = tostring(d) .. "," .. e .. "," .. partial
                local _, e2, last = c:send("x")
                r[#r + 1] = e2 .. "," .. tostring(last)
                a:settimeout(0)
                r[#r + 1] = table.concat({a:gettimeout()}, ",")
                return table.concat(r, "|")"##
            ),
            "tcp{server}|string|tcp{client}|17.0|3.0|line1|line2|re|styz|nil,closed,|closed,0.0|0.0,-1.0"
        );
    }

    #[test]
    fn try_and_protect_as_texlua() {
        assert_eq!(
            eval(
                r##"local s = require("socket")
                local fin = {}
                local tr = s.newtry(function() fin[1] = "fin" end)
                local ok, e = pcall(tr, nil, "boom")
                local a, b = s.protect(function() s.try(nil, "x") end)()
                local _, _, sel = s.select({}, {}, 0)
                return table.concat({tostring(ok), type(e), e[1], fin[1], tostring(a), b,
                  select("#", s.skip(5, 1)), (s.skip(1, "a", "b")), sel, type(socket),
                  tostring(socket == s), math.type(s.gettime())}, "|")"##
            ),
            "false|table|boom|fin|nil|x|0|b|timeout|table|true|float"
        );
    }

    #[test]
    fn url_as_texlua() {
        assert_eq!(
            eval(
                r##"local url = require("socket.url")
                local p = url.parse("http://u:p@host:81/a/b;x?q=1#f")
                local k = {} for n, v in pairs(p) do k[#k + 1] = n .. "=" .. v end table.sort(k)
                return table.concat({table.concat(k, " "), url.escape("a b/c~é-_."),
                  url.unescape("%41%zz%4"), url.absolute("http://a/b/c/d", "../e"),
                  url.absolute("http://a/b/c/d;p?q", "g?y"), url.absolute("http://a/b/c/d;p?q", "//g"),
                  url.absolute("http://a/b/c/d;p?q", "#s"),
                  url.build{scheme="http", user="u", password="p", host="h", port=8, path="/x",
                    params="y", query="q", fragment="f"},
                  url.build_path({"a", "b c", is_absolute=1, is_directory=1}),
                  url.build_path({"a b"}, 1), tostring(url.parse(""))}, "|")"##
            ),
            "authority=u:p@host:81 fragment=f host=host params=x password=p path=/a/b port=81 \
             query=q=1 scheme=http user=u userinfo=u:p|a%20b%2fc%7e%c3%a9%2d_%2e|A%zz%4|\
             http://a/b/e|http://a/b/c/g?y|http://g|http://a/b/c/d;p?q#s|\
             http://u:p@h:8/x;y?q#f|/a/b%20c/|a b|nil"
        );
    }
}
