//! The in-window half of the browser tools: a private Unix socket whose requests run on the
//! frame thread, where the only `BrowserHost` lives. `lumo-rune browser …` connects here when
//! the window is open and drives the pane the person sees.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rune::Waker;
use serde_json::Value;

use super::dir;

const REPLY_TIMEOUT: Duration = Duration::from_secs(120);

/// One request read off the socket, waiting for the frame thread to run it.
pub struct Job {
    pub cmd: String,
    pub args: Value,
    reply: Sender<String>,
}

impl Job {
    pub fn reply(self, answer: Result<Value, String>) {
        let line = match answer {
            Ok(value) => serde_json::json!({ "ok": true, "result": value }).to_string(),
            Err(why) => serde_json::json!({ "ok": false, "error": why }).to_string(),
        };
        let _ = self.reply.send(line);
    }
}

/// The socket's address, and the queue between its reader threads and the frame thread.
#[derive(Default)]
pub struct Bridge {
    queue: Option<Arc<Mutex<VecDeque<Job>>>>,
}

impl Bridge {
    pub fn start(&mut self, waker: Waker) {
        if self.queue.is_some() {
            return;
        }
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        self.queue = Some(queue.clone());
        let path = dir().join("app.sock");
        std::thread::spawn(move || serve(&path, queue, waker));
    }

    /// One job per frame: commands run on the frame thread, so draining a backlog in a single
    /// poll would hold the UI for their combined time. The rest stay queued for later frames.
    pub fn take(&self) -> Option<Job> {
        let queue = self.queue.as_ref()?;
        let mut pending = queue.lock().unwrap_or_else(PoisonError::into_inner);
        pending.pop_front()
    }
}

fn serve(path: &Path, queue: Arc<Mutex<VecDeque<Job>>>, waker: Waker) {
    let Some(listener) = bind(path) else {
        return;
    };
    for stream in listener.incoming().flatten() {
        let queue = queue.clone();
        let waker = waker.clone();
        std::thread::spawn(move || handle(stream, &queue, &waker));
    }
}

/// Binds the socket, unless another window already answers on it.
fn bind(path: &Path) -> Option<UnixListener> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if UnixStream::connect(path).is_ok() {
        return None;
    }
    let _ = std::fs::remove_file(path);
    UnixListener::bind(path).ok()
}

fn handle(stream: UnixStream, queue: &Arc<Mutex<VecDeque<Job>>>, waker: &Waker) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    if BufReader::new(stream).read_line(&mut line).is_err() {
        return;
    }
    let Ok(request) = serde_json::from_str::<Value>(&line) else {
        let _ = writer.write_all(b"{\"ok\":false,\"error\":\"bad request\"}\n");
        return;
    };
    let cmd = request["cmd"].as_str().unwrap_or_default().to_string();
    if cmd.is_empty() {
        let _ = writer.write_all(b"{\"ok\":false,\"error\":\"cmd is required\"}\n");
        return;
    }
    let (reply, answer) = channel();
    queue
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push_back(Job { cmd, args: request["args"].clone(), reply });
    waker();
    if let Ok(answer) = answer.recv_timeout(REPLY_TIMEOUT) {
        let _ = writer.write_all(answer.as_bytes());
        let _ = writer.write_all(b"\n");
    }
}
