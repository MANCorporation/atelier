//! Plugins: Satchels that add commands. Each runs in MAN's sandbox and gets a file only
//! when the user uses one of its commands on it.
use crate::host::{self, Running};
use satchel::ui::gtk::glib;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::rc::Rc;

pub struct Plugin {
    pub name: String,
    child: RefCell<Running>,
    out: std::sync::mpsc::Sender<String>,
    waiting: RefCell<VecDeque<async_channel::Sender<Value>>>,
}

/// Starts every installed plugin; `ready` gets each one with its commands.
pub fn start(ready: impl Fn(&Rc<Plugin>, &[Value]) + 'static) {
    let ready = Rc::new(ready);
    satchel::ui::background(host::plugins, move |all| {
        for (id, name) in all {
            if let Some(p) = run(&id, &name) {
                hear(p, ready.clone());
            }
        }
    });
}

fn run(id: &str, name: &str) -> Option<(Rc<Plugin>, async_channel::Receiver<Value>)> {
    let (child, mut stdin, stdout) = host::plugin(id)?;
    let (out, lines) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || lines.iter().try_for_each(|l| writeln!(stdin, "{l}").and_then(|_| stdin.flush())));
    let (send, heard) = async_channel::unbounded();
    std::thread::spawn(move || {
        // A plugin cannot fill the memory with one endless line.
        let mut r = BufReader::new(stdout);
        loop {
            let mut l = Vec::new();
            if r.by_ref().take(16 << 20).read_until(b'\n', &mut l).unwrap_or(0) == 0 {
                return;
            }
            if let Ok(v) = serde_json::from_slice(&l) {
                if send.send_blocking(v).is_err() {
                    return;
                }
            }
        }
    });
    Some((Rc::new(Plugin { name: name.into(), child: RefCell::new(child), out, waiting: RefCell::default() }), heard))
}

fn hear((p, heard): (Rc<Plugin>, async_channel::Receiver<Value>), ready: Rc<impl Fn(&Rc<Plugin>, &[Value]) + 'static>) {
    glib::spawn_future_local(async move {
        while let Ok(v) = heard.recv().await {
            if let Some(c) = v["commands"].as_array() {
                ready(&p, c);
            } else if let Some(w) = { let w = p.waiting.borrow_mut().pop_front(); w } {
                let _ = w.try_send(v["answers"].clone());
            }
        }
        // It ended: nobody waits for its answers any more.
        p.waiting.borrow_mut().clear();
    });
}

impl Plugin {
    pub async fn ask(&self, command: &str, file: &str, text: &str, selection: (usize, usize)) -> Option<Value> {
        let (w, answer) = async_channel::bounded(1);
        self.waiting.borrow_mut().push_back(w);
        self.out.send(json!({ "command": command, "file": file, "text": text, "selection": [selection.0, selection.1] }).to_string()).ok()?;
        glib::future_with_timeout(std::time::Duration::from_secs(20), answer.recv()).await.ok()?.ok()
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.child.get_mut().stop();
    }
}
