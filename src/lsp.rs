//! Talks to rust-analyzer, which knows the code: what fits here, what is this, where is it.
use satchel::ui::gtk::glib;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::rc::Rc;

pub struct Lsp {
    out: std::sync::mpsc::Sender<String>,
    next: Cell<u64>,
    waiting: RefCell<HashMap<u64, async_channel::Sender<Value>>>,
    child: RefCell<Child>,
}

pub fn uri(p: &Path) -> String {
    glib::filename_to_uri(p, None).map(Into::into).unwrap_or_default()
}

pub fn path(uri: &str) -> Option<PathBuf> {
    glib::filename_from_uri(uri).ok().map(|p| p.0)
}

fn read(r: &mut impl BufRead) -> Option<Value> {
    let mut len = 0;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? == 0 {
            return None;
        }
        match l.trim() {
            "" => break,
            l => {
                if let Some(n) = l.strip_prefix("Content-Length: ") {
                    len = n.parse().ok()?;
                }
            }
        }
    }
    let mut b = vec![0; len];
    r.read_exact(&mut b).ok()?;
    serde_json::from_slice(&b).ok()
}

impl Lsp {
    /// `heard` gets rust-analyzer's own messages. `None`: it is not installed.
    pub fn start(root: &Path, heard: impl Fn(&str, &Value) + 'static) -> Option<Rc<Self>> {
        // Inside rustup, rust-analyzer can be a stub that only says it is missing.
        if !satchel_build::has("rust-analyzer") {
            return None;
        }
        let mut c = satchel_build::tool("rust-analyzer");
        let mut child = c.current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let (mut stdin, stdout) = (child.stdin.take()?, child.stdout.take()?);
        let (out, texts) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for t in texts {
                if write!(stdin, "Content-Length: {}\r\n\r\n{t}", t.len()).and_then(|_| stdin.flush()).is_err() {
                    return;
                }
            }
        });
        let (send, messages) = async_channel::unbounded();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Some(v) = read(&mut r) {
                if send.send_blocking(v).is_err() {
                    return;
                }
            }
        });
        let me = Rc::new(Self { out, next: Cell::new(1), waiting: RefCell::default(), child: RefCell::new(child) });
        let weak = Rc::downgrade(&me);
        glib::spawn_future_local(async move {
            while let Ok(v) = messages.recv().await {
                let Some(me) = weak.upgrade() else { return };
                match (v["method"].as_str(), &v["id"]) {
                    (Some(m), Value::Null) => heard(m, &v["params"]),
                    // It asks for settings or permission to register: nothing to add.
                    (Some(m), id) => {
                        let n = v["params"]["items"].as_array().map_or(0, Vec::len);
                        let answer = if m == "workspace/configuration" { json!(vec![Value::Null; n]) } else { Value::Null };
                        me.send(json!({ "jsonrpc": "2.0", "id": id, "result": answer }));
                    }
                    (None, id) => {
                        let w = me.waiting.borrow_mut().remove(&id.as_u64().unwrap_or(0));
                        if let Some(w) = w {
                            let _ = w.try_send(v["result"].clone());
                        }
                    }
                }
            }
        });
        let start = json!({
            "processId": std::process::id(),
            "rootUri": uri(root),
            "workspaceFolders": [{ "uri": uri(root), "name": "app" }],
            // Atelier checks with cargo itself when a file is saved.
            "initializationOptions": { "checkOnSave": false, "cargo": { "targetDir": true } },
            "capabilities": {
                "general": { "positionEncodings": ["utf-8"] },
                "window": { "workDoneProgress": true },
                "experimental": { "serverStatusNotification": true },
                "textDocument": {
                    "completion": { "completionItem": { "snippetSupport": true, "labelDetailsSupport": true, "resolveSupport": { "properties": ["additionalTextEdits", "documentation"] } } },
                    "hover": { "contentFormat": ["plaintext"] },
                    "publishDiagnostics": {},
                    "rename": {}, "definition": {}, "formatting": {}
                }
            }
        });
        let ready = me.clone();
        glib::spawn_future_local(async move {
            ready.ask("initialize", start).await;
            ready.tell("initialized", json!({}));
        });
        Some(me)
    }

    fn send(&self, v: Value) {
        let _ = self.out.send(v.to_string());
    }

    pub fn tell(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub async fn ask(&self, method: &str, params: Value) -> Option<Value> {
        let id = self.next.replace(self.next.get() + 1);
        let (w, answer) = async_channel::bounded(1);
        self.waiting.borrow_mut().insert(id, w);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        answer.recv().await.ok().filter(|v| !v.is_null())
    }
}

impl Drop for Lsp {
    fn drop(&mut self) {
        let c = self.child.get_mut();
        let _ = c.kill();
        let _ = c.wait();
    }
}
