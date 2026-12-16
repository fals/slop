//! Test support: a scripted fake OpenAI-compatible server and an isolated
//! environment (HOME, XDG dirs) for running the real `slop` binary.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Serves `/v1/chat/completions` as SSE, one scripted reply per request.
/// When the script runs out it answers "done.". Request bodies are recorded.
pub struct FakeModel {
    pub url: String,
    pub requests: Arc<Mutex<Vec<serde_json::Value>>>,
}

impl FakeModel {
    pub fn start(replies: &[&str]) -> FakeModel {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let replies: Arc<Mutex<Vec<String>>> =
            Arc::new(Mutex::new(replies.iter().rev().map(|s| s.to_string()).collect()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let replies = replies.clone();
                let reqs = reqs.clone();
                std::thread::spawn(move || serve(stream, replies, reqs));
            }
        });
        FakeModel { url, requests }
    }

    /// Text of the last user message of request `i`.
    pub fn last_user(&self, i: usize) -> String {
        let r = self.requests.lock().unwrap();
        let msgs = r[i]["messages"].as_array().unwrap();
        msgs.iter().rev().find(|m| m["role"] == "user").unwrap()["content"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    pub fn system(&self, i: usize) -> String {
        let r = self.requests.lock().unwrap();
        r[i]["messages"][0]["content"].as_str().unwrap_or_default().to_string()
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn serve(mut stream: TcpStream, replies: Arc<Mutex<Vec<String>>>, reqs: Arc<Mutex<Vec<serde_json::Value>>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut len = 0usize;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    reqs.lock().unwrap().push(serde_json::from_slice(&body).unwrap_or_default());
    let reply = replies.lock().unwrap().pop().unwrap_or_else(|| "done.".into());
    let mut sse = String::new();
    // stream in a few chunks to exercise delta handling
    let chars: Vec<char> = reply.chars().collect();
    for chunk in chars.chunks(7) {
        let s: String = chunk.iter().collect();
        let ev = serde_json::json!({"choices":[{"index":0,"delta":{"content":s}}]});
        sse.push_str(&format!("data: {ev}\n\n"));
    }
    // usage chunk, as OpenAI sends with stream_options.include_usage
    let usage = serde_json::json!({"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":10,"prompt_tokens_details":{"cached_tokens":40}}});
    sse.push_str(&format!("data: {usage}\n\n"));
    sse.push_str("data: [DONE]\n\n");
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        sse.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(sse.as_bytes());
}

/// Isolated HOME / XDG dirs and a project dir (git-initialised).
pub struct Env {
    pub root: tempfile::TempDir,
}

impl Env {
    pub fn new() -> Env {
        let root = tempfile::tempdir().unwrap();
        for d in ["home", "runtime", "data", "config", "project/.git"] {
            std::fs::create_dir_all(root.path().join(d)).unwrap();
        }
        std::fs::set_permissions(
            root.path().join("runtime"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        Env { root }
    }
    pub fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }
    pub fn project(&self) -> PathBuf {
        self.root.path().join("project")
    }
    pub fn runtime(&self) -> PathBuf {
        self.root.path().join("runtime")
    }
    pub fn write(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, content).unwrap();
        p
    }
    /// Env vars that point slop at the fake model and the temp dirs.
    pub fn vars(&self, model: &FakeModel) -> Vec<(String, String)> {
        let p = |x: &Path| x.display().to_string();
        vec![
            ("HOME".into(), p(&self.home())),
            ("XDG_RUNTIME_DIR".into(), p(&self.runtime())),
            ("XDG_DATA_HOME".into(), p(&self.root.path().join("data"))),
            ("XDG_CONFIG_HOME".into(), p(&self.root.path().join("config"))),
            ("SLOP_PROVIDER".into(), "openai".into()),
            ("SLOP_MODEL".into(), "fake".into()),
            ("SLOP_BASE_URL".into(), model.url.clone()),
            ("OPENAI_API_KEY".into(), "test".into()),
            ("TERM".into(), "xterm-256color".into()),
        ]
    }
    pub fn command(&self, model: &FakeModel) -> std::process::Command {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_slop"));
        c.env_clear().env("PATH", std::env::var("PATH").unwrap());
        c.envs(self.vars(model));
        c.current_dir(self.project());
        c
    }
}
