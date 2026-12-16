//! Per-session control socket (ADR 0003) and `slop ctl` client.
use crate::agent::SessionHandle;
use crate::types::{Command, Event};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast::error::RecvError;

const MAX_LINE: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(1);

fn dir_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d).join("slop"),
        // SAFETY: getuid has no preconditions and cannot fail.
        _ => PathBuf::from(format!("/tmp/slop-{}", unsafe { libc::getuid() })),
    }
}

/// $XDG_RUNTIME_DIR/slop or /tmp/slop-$UID.
pub fn socket_dir() -> PathBuf {
    dir_path()
}

/// Create (0700) or verify the socket dir: must be ours and inaccessible to others.
fn ensure_dir() -> Result<PathBuf> {
    let d = dir_path();
    ensure_dir_at(&d)?;
    Ok(d)
}

fn ensure_dir_at(d: &Path) -> Result<()> {
    if !d.exists() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
    }
    let md = std::fs::symlink_metadata(d)?;
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    if !md.is_dir() || md.uid() != uid || md.permissions().mode() & 0o077 != 0 {
        bail!("refusing insecure socket dir {} (must be a directory owned by uid {uid}, mode 0700)", d.display());
    }
    Ok(())
}

/// Bind `<dir>/<id>.sock` (0600), serve forever in a task, return its path.
/// Removes the socket file when the session ends.
pub async fn serve(handle: SessionHandle) -> Result<PathBuf> {
    let dir = ensure_dir()?;
    serve_at(handle, &dir).await
}

async fn serve_at(handle: SessionHandle, dir: &Path) -> Result<PathBuf> {
    ensure_dir_at(dir)?;
    let path = dir.join(format!("{}.sock", handle.id));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).with_context(|| format!("bind {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let mut ended = handle.subscribe();
    let sock = path.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                r = listener.accept() => match r {
                    Ok((s, _)) => { tokio::spawn(conn(s, handle.clone(), sock.clone())); }
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                },
                e = ended.recv() => match e {
                    Ok(Event::SessionEnded) | Err(RecvError::Closed) => break,
                    _ => {}
                },
            }
        }
        let _ = std::fs::remove_file(&sock);
    });
    Ok(path)
}

/// Read one line of at most MAX_LINE bytes. Ok(None) on EOF.
async fn read_line<R: AsyncBufReadExt + AsyncRead + Unpin>(r: &mut R) -> Result<Option<String>> {
    let mut buf = Vec::new();
    let n = r.take(MAX_LINE as u64 + 1).read_until(b'\n', &mut buf).await?;
    if n == 0 {
        return Ok(None);
    }
    if buf.last() != Some(&b'\n') && buf.len() > MAX_LINE {
        bail!("request line too long");
    }
    Ok(Some(String::from_utf8_lossy(&buf).trim().to_string()))
}

async fn write_json<W: AsyncWriteExt + Unpin>(w: &mut W, v: &Value) -> std::io::Result<()> {
    let mut s = v.to_string();
    s.push('\n');
    w.write_all(s.as_bytes()).await
}

fn err(msg: impl std::fmt::Display) -> Value {
    json!({"ok": false, "error": msg.to_string()})
}

async fn conn(stream: UnixStream, h: SessionHandle, sock: PathBuf) {
    let mut child = None;
    serve_conn(stream, &h, &sock, &mut child).await;
    // a child holds its connection open: closed without child_done, it was killed
    if let Some(id) = child {
        let _ = h.events.send(Event::ChildDone { id, ok: false });
    }
}

/// `child` is the nested agent registered on this connection and not done yet.
async fn serve_conn(stream: UnixStream, h: &SessionHandle, sock: &Path, child: &mut Option<String>) {
    let (r, mut w) = stream.into_split();
    let mut r = BufReader::new(r);
    loop {
        let line = match read_line(&mut r).await {
            Ok(Some(l)) => l,
            Ok(None) => return,
            Err(e) => {
                let _ = write_json(&mut w, &err(e)).await;
                return;
            }
        };
        if line.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                if write_json(&mut w, &err(format!("bad json: {e}"))).await.is_err() {
                    return;
                }
                continue;
            }
        };
        if req["op"] == "subscribe" {
            let mut rx = h.subscribe();
            if write_json(&mut w, &json!({"ok": true})).await.is_err() {
                return;
            }
            let mut sink = [0u8; 256];
            loop {
                tokio::select! {
                    ev = rx.recv() => match ev {
                        Ok(ev) => {
                            let end = ev == Event::SessionEnded;
                            let v = serde_json::to_value(&ev).unwrap_or(Value::Null);
                            if write_json(&mut w, &v).await.is_err() || end { return; }
                        }
                        Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => return,
                    },
                    n = r.read(&mut sink) => if matches!(n, Ok(0) | Err(_)) { return; },
                }
            }
        }
        let reply = if req["op"] == "child_done" {
            match child.take() {
                Some(id) => {
                    let _ = h.events.send(Event::ChildDone { id, ok: req["success"] == true });
                    json!({"ok": true})
                }
                None => err("child_done requires register_child on the same connection"),
            }
        } else {
            handle_op(h, sock, &req)
        };
        if req["op"] == "register_child" && reply["ok"] == true {
            *child = req["id"].as_str().map(str::to_string);
        }
        if write_json(&mut w, &reply).await.is_err() {
            return;
        }
    }
}

fn handle_op(h: &SessionHandle, sock: &Path, req: &Value) -> Value {
    let Some(op) = req["op"].as_str() else {
        return err("missing op");
    };
    let str_field = |k: &str| req[k].as_str().map(str::to_string);
    match op {
        "status" => {
            let s = h.state.lock().unwrap();
            let children: Vec<Value> =
                s.children.iter().map(|(id, socket)| json!({"id": id, "socket": socket})).collect();
            json!({"ok": true, "id": h.id, "cwd": h.cwd, "model": s.model, "busy": s.busy,
                   "socket": sock, "parent": s.parent_socket, "children": children})
        }
        "inject" => match str_field("text") {
            Some(t) => {
                h.send(Command::User(t));
                json!({"ok": true, "queued": true})
            }
            None => err("inject requires text"),
        },
        "interrupt" => {
            h.interrupt();
            json!({"ok": true})
        }
        "clear" => {
            h.send(Command::Clear);
            json!({"ok": true})
        }
        "compact" => {
            h.send(Command::Compact);
            json!({"ok": true})
        }
        "model" => match str_field("model") {
            Some(m) => {
                h.send(Command::SetModel(m));
                json!({"ok": true})
            }
            None => err("model requires model"),
        },
        "register_child" => match (str_field("id"), str_field("socket")) {
            (Some(id), Some(socket)) => {
                h.state.lock().unwrap().children.push((id.clone(), socket.clone()));
                let _ =
                    h.events.send(Event::ChildRegistered { id, socket, task: str_field("task").unwrap_or_default() });
                json!({"ok": true})
            }
            _ => err("register_child requires id and socket"),
        },
        other => err(format!("unknown op: {other}")),
    }
}

type Reader = BufReader<tokio::net::unix::OwnedReadHalf>;
type Writer = tokio::net::unix::OwnedWriteHalf;

/// Send one request line, return the one reply line.
async fn request(socket: &Path, req: &str) -> Result<Value> {
    let (mut r, mut w) = connect(socket).await?;
    exchange(&mut r, &mut w, req).await
}

async fn exchange(r: &mut Reader, w: &mut Writer, req: &str) -> Result<Value> {
    w.write_all(req.trim_end().as_bytes()).await?;
    w.write_all(b"\n").await?;
    let line = tokio::time::timeout(Duration::from_secs(10), read_line(r))
        .await
        .map_err(|_| anyhow!("timed out waiting for reply"))??
        .ok_or_else(|| anyhow!("connection closed without reply"))?;
    Ok(serde_json::from_str(&line)?)
}

async fn connect(socket: &Path) -> Result<(Reader, Writer)> {
    let s = tokio::time::timeout(TIMEOUT, UnixStream::connect(socket))
        .await
        .map_err(|_| anyhow!("connect timeout: {}", socket.display()))??;
    let (r, w) = s.into_split();
    Ok((BufReader::new(r), w))
}

/// The connection to the parent session, open while this one runs.
pub struct Parent(Reader, Writer);

/// If SLOP_SOCKET (parent) is set, send register_child. Best effort.
pub async fn register_with_parent(id: &str, my_socket: &str, task: &str) -> Option<Parent> {
    let parent = std::env::var("SLOP_SOCKET").ok().filter(|p| !p.is_empty() && p != my_socket)?;
    let task: String = task.chars().take(4000).collect();
    let req = json!({"op": "register_child", "id": id, "socket": my_socket, "task": task}).to_string();
    tokio::time::timeout(TIMEOUT, async {
        let (mut r, mut w) = connect(Path::new(&parent)).await?;
        exchange(&mut r, &mut w, &req).await?;
        anyhow::Ok(Parent(r, w))
    })
    .await
    .ok()?
    .ok()
}

impl Parent {
    /// Tell the parent how the task ended. Best effort.
    pub async fn done(mut self, success: bool) {
        let req = json!({"op": "child_done", "success": success}).to_string();
        let _ = tokio::time::timeout(TIMEOUT, exchange(&mut self.0, &mut self.1, &req)).await;
    }
}

const USAGE: &str = "usage: slop ctl list\n       slop ctl <id|socket> status|interrupt|clear|compact|subscribe\n       slop ctl <id|socket> model <name>\n       slop ctl <id|socket> inject <text...|->\n       slop ctl <id|socket> raw '<json>'";

/// `slop ctl list | <id|socket> status|interrupt|subscribe|inject <text>`
pub async fn ctl(args: &[String]) -> Result<()> {
    match args {
        [l] if l == "list" => list().await,
        [] | [_] => Err(crate::Usage(USAGE.into()).into()),
        [target, op, rest @ ..] => {
            let socket =
                if target.contains('/') { PathBuf::from(target) } else { socket_dir().join(format!("{target}.sock")) };
            run_op(target, &socket, op, rest).await
        }
    }
}

async fn list() -> Result<()> {
    let dir = socket_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else {
        eprintln!("no live sessions");
        return Ok(());
    };
    let mut paths: Vec<PathBuf> =
        rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "sock")).collect();
    paths.sort();
    let mut live = 0;
    for p in paths {
        match request(&p, r#"{"op":"status"}"#).await {
            Ok(v) => {
                live += 1;
                println!(
                    "{}  {}  {}  {}",
                    v["id"].as_str().unwrap_or("?"),
                    if v["busy"] == true { "busy" } else { "idle" },
                    v["model"].as_str().unwrap_or("?"),
                    v["cwd"].as_str().unwrap_or("?")
                )
            }
            Err(e) => {
                let refused = e.downcast_ref::<std::io::Error>().is_some_and(|e| {
                    matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::NotFound)
                });
                if refused {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    if live == 0 {
        // stderr, so a script reading the ids from stdout sees none
        eprintln!("no live sessions");
    }
    Ok(())
}

/// Fails, pointing to `slop ctl list`, when the target has no socket.
fn live(target: &str, socket: &Path) -> Result<()> {
    if !socket.exists() {
        bail!("no live session `{target}` (no socket {})\nnext: slop ctl list", socket.display());
    }
    Ok(())
}

async fn run_op(target: &str, socket: &Path, op: &str, rest: &[String]) -> Result<()> {
    let req = match op {
        "status" | "interrupt" | "clear" | "compact" | "subscribe" => json!({"op": op}),
        "model" => match rest.first() {
            Some(m) => json!({"op": "model", "model": m}),
            None => return Err(crate::Usage(format!("model requires a name\n{USAGE}")).into()),
        },
        "inject" => {
            if rest.is_empty() {
                return Err(crate::Usage(format!("inject requires text\n{USAGE}")).into());
            }
            let text = if rest == ["-"] {
                let mut s = String::new();
                tokio::io::stdin().read_to_string(&mut s).await?;
                s
            } else {
                rest.join(" ")
            };
            json!({"op": "inject", "text": text})
        }
        "raw" => match rest.first() {
            Some(j) => {
                live(target, socket)?;
                let reply = request(socket, j).await?;
                println!("{reply}");
                return Ok(());
            }
            None => return Err(crate::Usage(format!("raw requires json\n{USAGE}")).into()),
        },
        _ => return Err(crate::Usage(format!("unknown op `{op}`\n{USAGE}")).into()),
    };
    live(target, socket)?;
    if op == "subscribe" {
        let (mut r, mut w) = connect(socket).await?;
        w.write_all(format!("{req}\n").as_bytes()).await?;
        while let Some(line) = read_line(&mut r).await? {
            println!("{line}");
        }
        return Ok(());
    }
    let reply = request(socket, &req.to_string()).await?;
    if reply["ok"] != true {
        bail!("{}", reply["error"].as_str().unwrap_or("request failed"));
    }
    if op == "status" {
        println!("{}", serde_json::to_string_pretty(&reply)?);
    } else {
        println!("{reply}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::SessionState;
    use std::sync::{Arc, Mutex};
    use tokio::sync::{broadcast, mpsc};
    use tokio_util::sync::CancellationToken;

    struct T {
        h: SessionHandle,
        rx: mpsc::UnboundedReceiver<Command>,
        sock: PathBuf,
        _dir: tempfile::TempDir,
    }

    async fn setup(id: &str) -> T {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let (cmd, rx) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(64);
        let h = SessionHandle {
            id: id.into(),
            cwd: "/work".into(),
            cmd,
            events,
            state: Arc::new(Mutex::new(SessionState { model: "m1".into(), ..Default::default() })),
            current: Arc::new(Mutex::new(CancellationToken::new())),
        };
        let sock = serve_at(h.clone(), dir.path()).await.unwrap();
        T { h, rx, sock, _dir: dir }
    }

    async fn req(t: &T, j: Value) -> Value {
        request(&t.sock, &j.to_string()).await.unwrap()
    }

    #[tokio::test]
    async fn status_and_mode() {
        let t = setup("s1").await;
        let v = req(&t, json!({"op": "status"})).await;
        assert_eq!(v["ok"], true);
        assert_eq!(v["id"], "s1");
        assert_eq!(v["cwd"], "/work");
        assert_eq!(v["model"], "m1");
        assert_eq!(v["busy"], false);
        assert_eq!(v["children"], json!([]));
        assert_eq!(v["socket"], t.sock.display().to_string());
        let mode = std::fs::metadata(&t.sock).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[tokio::test]
    async fn commands_flow() {
        let mut t = setup("s2").await;
        assert_eq!(req(&t, json!({"op": "inject", "text": "hi"})).await, json!({"ok": true, "queued": true}));
        assert_eq!(t.rx.recv().await, Some(Command::User("hi".into())));
        req(&t, json!({"op": "clear"})).await;
        req(&t, json!({"op": "compact"})).await;
        req(&t, json!({"op": "model", "model": "x"})).await;
        assert_eq!(t.rx.recv().await, Some(Command::Clear));
        assert_eq!(t.rx.recv().await, Some(Command::Compact));
        assert_eq!(t.rx.recv().await, Some(Command::SetModel("x".into())));
        let tok = t.h.current.lock().unwrap().clone();
        assert!(!tok.is_cancelled());
        req(&t, json!({"op": "interrupt"})).await;
        assert!(tok.is_cancelled());
    }

    #[tokio::test]
    async fn errors() {
        let t = setup("s3").await;
        let v = request(&t.sock, "not json").await.unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(req(&t, json!({"op": "nope"})).await["ok"], false);
        assert_eq!(req(&t, json!({"op": "inject"})).await["ok"], false);
    }

    #[tokio::test]
    async fn register_child_updates_state() {
        let t = setup("s4").await;
        let mut rx = t.h.subscribe();
        let v = req(&t, json!({"op": "register_child", "id": "c1", "socket": "/x/c1.sock"})).await;
        assert_eq!(v["ok"], true);
        assert_eq!(t.h.state.lock().unwrap().children, vec![("c1".to_string(), "/x/c1.sock".to_string())]);
        assert_eq!(
            rx.recv().await.unwrap(),
            Event::ChildRegistered { id: "c1".into(), socket: "/x/c1.sock".into(), task: String::new() }
        );
        let v = req(&t, json!({"op": "status"})).await;
        assert_eq!(v["children"][0]["id"], "c1");
    }

    #[tokio::test]
    async fn child_end_is_reported_or_noticed() {
        let t = setup("s4b").await;
        for (report, ok) in [(Some(true), true), (Some(false), false), (None, false)] {
            let mut rx = t.h.subscribe();
            let (mut r, mut w) = connect(&t.sock).await.unwrap();
            let reg = json!({"op": "register_child", "id": "c", "socket": "/x", "task": "count"}).to_string();
            exchange(&mut r, &mut w, &reg).await.unwrap();
            assert!(matches!(rx.recv().await.unwrap(), Event::ChildRegistered { task, .. } if task == "count"));
            if let Some(success) = report {
                let done = json!({"op": "child_done", "success": success}).to_string();
                assert_eq!(exchange(&mut r, &mut w, &done).await.unwrap()["ok"], true);
            }
            drop((r, w));
            assert_eq!(rx.recv().await.unwrap(), Event::ChildDone { id: "c".into(), ok });
            assert!(rx.try_recv().is_err(), "reported once");
        }
    }

    #[tokio::test]
    async fn subscribe_streams_and_cleans_up() {
        let t = setup("s5").await;
        let (mut r, mut w) = connect(&t.sock).await.unwrap();
        w.write_all(b"{\"op\":\"subscribe\"}\n").await.unwrap();
        assert_eq!(read_line(&mut r).await.unwrap().unwrap(), r#"{"ok":true}"#);
        t.h.events.send(Event::Info { text: "yo".into() }).unwrap();
        let l = read_line(&mut r).await.unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Event>(&l).unwrap(), Event::Info { text: "yo".into() });
        t.h.events.send(Event::SessionEnded).unwrap();
        let l = read_line(&mut r).await.unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Event>(&l).unwrap(), Event::SessionEnded);
        assert!(read_line(&mut r).await.unwrap().is_none());
        for _ in 0..50 {
            if !t.sock.exists() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("socket file not removed");
    }

    #[test]
    fn dir_security() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a");
        ensure_dir_at(&p).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_dir_at(&p).is_err());
    }
}
