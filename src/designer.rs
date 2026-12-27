//! The designer: the real window, with a layer on top that moves things around.
use crate::design::{Doc, Element};
use crate::editor::{replace, text};
use crate::elements::{edits, looks, make, Edit, KINDS};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use satchel::ui::{adw, gtk, Canvas, Design};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What the designer wants from the rest of Atelier.
pub enum Ask {
    /// Show the code of this element.
    Code(Element),
    Renamed(String, String),
    Say(String),
}

const EDGE: f64 = 36.0;
const NEAR: f64 = 6.0;

#[derive(Clone, Debug)]
enum Drag {
    None,
    Move(Vec<(usize, [i32; 4])>),
    /// Which sides move: -1, 0 or 1 across and down.
    Size(usize, [i32; 4], [i32; 2]),
    Window([i32; 2]),
    Band(f64, f64),
}

pub struct Designer {
    pub root: gtk::Box,
    buffer: sourceview5::Buffer,
    ask: Box<dyn Fn(Ask)>,
    resources: PathBuf,
    doc: RefCell<Doc>,
    /// The text that `doc` stands for.
    known: RefCell<String>,
    frame: gtk::Box,
    canvas: RefCell<Option<Canvas>>,
    layer: gtk::DrawingArea,
    pages: gtk::Stack,
    broken: adw::StatusPage,
    inspector: gtk::Box,
    chosen: RefCell<Vec<usize>>,
    drag: RefCell<Drag>,
    moved: Cell<bool>,
    lines: RefCell<Vec<(usize, i32)>>,
    band: Cell<Option<[f64; 4]>>,
    ghost: Cell<Option<[i32; 4]>>,
    copied: RefCell<Vec<Element>>,
}

fn hit([x, y, w, h]: [i32; 4], px: f64, py: f64) -> bool {
    px >= x as f64 && py >= y as f64 && px <= (x + w) as f64 && py <= (y + h) as f64
}

/// The eight grips: their place and the sides they move.
fn grips([x, y, w, h]: [i32; 4]) -> impl Iterator<Item = (f64, f64, [i32; 2])> {
    let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
    (-1..=1).flat_map(move |a| (-1..=1).filter(move |b| (a, *b) != (0, 0)).map(move |b| (x + w * (a + 1) as f64 / 2.0, y + h * (b + 1) as f64 / 2.0, [a, b])))
}

impl Designer {
    pub fn new(buffer: &sourceview5::Buffer, resources: PathBuf, ask: impl Fn(Ask) + 'static) -> Rc<Self> {
        let frame = gtk::Box::builder().orientation(gtk::Orientation::Vertical).halign(gtk::Align::Center).valign(gtk::Align::Center).css_classes(["mock"]).overflow(gtk::Overflow::Hidden).build();
        for (m, v) in [("margin-top", EDGE), ("margin-bottom", EDGE), ("margin-start", EDGE), ("margin-end", EDGE)] {
            frame.set_property(m, v as i32);
        }
        let layer = gtk::DrawingArea::builder().focusable(true).build();
        layer.update_property(&[gtk::accessible::Property::Label("Window design")]);
        let stage = gtk::Overlay::builder().child(&frame).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        stage.add_overlay(&layer);
        let scroll = gtk::ScrolledWindow::builder().child(&stage).hexpand(true).vexpand(true).css_classes(["stage"]).build();
        let broken = adw::StatusPage::builder().icon_name("dialog-warning-symbolic").title("The design cannot be shown").build();
        let pages = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
        pages.add_named(&scroll, Some("stage"));
        pages.add_named(&broken, Some("broken"));
        let inspector = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(14).margin_top(12).margin_bottom(12).margin_start(12).margin_end(12).build();
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let side = |w: &gtk::Widget, width: i32, class: &str| gtk::ScrolledWindow::builder().child(w).hscrollbar_policy(gtk::PolicyType::Never).width_request(width).hexpand(false).css_classes(["side", class]).build();
        let me = Rc::new(Self {
            root: root.clone(), buffer: buffer.clone(), ask: Box::new(ask), resources, doc: RefCell::default(), known: RefCell::default(), frame, canvas: RefCell::default(), layer, pages, broken, inspector,
            chosen: RefCell::default(), drag: RefCell::new(Drag::None), moved: Cell::new(false), lines: RefCell::default(), band: Cell::new(None), ghost: Cell::new(None), copied: RefCell::default(),
        });
        root.append(&side(me.library().upcast_ref(), 202, "library"));
        root.append(&me.pages);
        root.append(&side(me.inspector.upcast_ref(), 268, "inspector"));
        me.pages.set_hexpand(true);
        me.listen();
        let w = Rc::downgrade(&me);
        buffer.connect_changed(move |_| {
            // Text changes come in halves: look when they are done.
            let w = w.clone();
            glib::idle_add_local_once(move || if let Some(m) = w.upgrade() { m.read(); });
        });
        me.read();
        me
    }

    // ── the library on the left ──

    fn library(self: &Rc<Self>) -> gtk::Box {
        let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(10).margin_bottom(10).margin_start(8).margin_end(8).build();
        let search = gtk::SearchEntry::builder().placeholder_text("Elements").margin_start(3).margin_end(3).build();
        all.append(&search);
        // Each group: its name, its tiles and what they are called.
        let mut groups: Vec<(gtk::Label, gtk::FlowBox, Vec<String>)> = Vec::new();
        for k in KINDS {
            if groups.last().is_none_or(|(l, ..)| l.label() != k.group) {
                let l = gtk::Label::builder().label(k.group).xalign(0.0).css_classes(["group"]).build();
                let f = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).min_children_per_line(2).max_children_per_line(2).homogeneous(true).css_classes(["kinds"]).build();
                all.append(&l);
                all.append(&f);
                groups.push((l, f, Vec::new()));
            }
            let face = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).valign(gtk::Align::Center).build();
            face.append(&gtk::Image::from_icon_name(k.icon));
            face.append(&gtk::Label::new(Some(k.name)));
            let b = gtk::Button::builder().child(&face).css_classes(["flat", "kind"]).tooltip_text("Drag it into the window, or click").build();
            let drag = gtk::DragSource::builder().actions(gdk::DragAction::COPY).content(&gdk::ContentProvider::for_value(&format!("atelier:{}", k.name).to_value())).build();
            let shown = b.clone();
            drag.connect_drag_begin(move |d, _| d.set_icon(Some(&gtk::WidgetPaintable::new(Some(&shown))), 40, 30));
            b.add_controller(drag);
            let w = Rc::downgrade(self);
            b.connect_clicked(move |_| if let Some(m) = w.upgrade() { m.add(k.name, None) });
            let (_, f, names) = groups.last_mut().unwrap();
            f.append(&b);
            names.push(k.name.to_lowercase());
        }
        search.connect_search_changed(move |s| {
            let t = s.text().to_lowercase();
            for (l, f, names) in &groups {
                let shown = names.iter().enumerate().filter(|(i, n)| {
                    let yes = n.contains(&t);
                    f.child_at_index(*i as i32).unwrap().set_visible(yes);
                    yes
                }).count();
                l.set_visible(shown > 0);
                f.set_visible(shown > 0);
            }
        });
        all
    }

    // ── text ↔ window ──

    fn read(self: &Rc<Self>) {
        let t = text(&self.buffer);
        if *self.known.borrow() == t && self.canvas.borrow().is_some() {
            return;
        }
        match Doc::parse(&t) {
            Ok(d) => {
                self.doc.replace(d);
                self.known.replace(t);
                let n = self.doc.borrow().elements.len();
                self.chosen.borrow_mut().retain(|i| *i < n);
                self.build(None);
                self.inspect();
            }
            Err(e) => self.fail(&e),
        }
    }

    fn fail(&self, why: &str) {
        self.canvas.take();
        self.broken.set_description(Some(&format!("{}\n\nOpen “Code” above to put it right, or undo.", glib::markup_escape_text(why))));
        self.pages.set_visible_child_name("broken");
    }

    /// Writes the design into the text: one step to undo.
    fn write(self: &Rc<Self>, build: bool) {
        let t = self.doc.borrow().xml();
        self.known.replace(t.clone());
        replace(&self.buffer, &t);
        if build {
            self.build(None);
        }
    }

    /// Makes the real window parts again; `new` springs in.
    fn build(self: &Rc<Self>, new: Option<usize>) {
        let d = match Design::read(&self.known.borrow(), &self.resources) {
            Ok(d) => d,
            Err(e) => return self.fail(&e),
        };
        while let Some(c) = self.frame.first_child() {
            self.frame.remove(&c);
        }
        // The app's window as it will look, with its name.
        let project = self.resources.parent();
        let read = |f: &str| project.and_then(|p| std::fs::read_to_string(p.join(f)).ok()).unwrap_or_default();
        let name = read("satchel.toml").parse::<toml_edit::DocumentMut>().ok().and_then(|d| d.get("name")?.as_str().map(str::to_owned)).unwrap_or_default();
        if read("src/main.rs").contains("always_navy()") {
            self.frame.add_css_class("navy");
        } else {
            self.frame.remove_css_class("navy");
        }
        let bar = gtk::CenterBox::builder().height_request(40).build();
        bar.set_center_widget(Some(&gtk::Label::builder().label(name).css_classes(["mock-title"]).build()));
        bar.set_end_widget(Some(&gtk::Image::builder().icon_name("window-close-symbolic").margin_end(14).css_classes(["mock-close"]).build()));
        let c: Canvas = d.get("content");
        c.set_can_focus(false);
        c.set_can_target(false);
        let doc = self.doc.borrow();
        c.set_size_request(doc.size[0], doc.size[1]);
        self.frame.append(&bar);
        self.frame.append(&c);
        if let Some(w) = new.and_then(|i| std::iter::successors(c.first_child(), |c| c.next_sibling()).nth(i)) {
            w.add_css_class("spring-in");
        }
        // Empty text is hard to find again.
        self.canvas.replace(Some(c));
        self.pages.set_visible_child_name("stage");
        self.layer.queue_draw();
    }

    fn origin(&self) -> (f64, f64) {
        self.canvas.borrow().as_ref().and_then(|c| c.compute_point(&self.layer, &gtk::graphene::Point::new(0.0, 0.0))).map_or((EDGE, EDGE + 38.0), |p| (p.x() as f64, p.y() as f64))
    }

    // ── what can be done ──

    fn choose(self: &Rc<Self>, which: Vec<usize>) {
        if *self.chosen.borrow() != which {
            self.chosen.replace(which);
            self.inspect();
        }
        self.layer.queue_draw();
    }

    /// Keeps near a side: things on the right stay on the right.
    fn anchors(&self, [x, y, w, h]: [i32; 4]) -> [i32; 2] {
        let s = self.doc.borrow().size;
        let one = |at: i32, len: i32, all: i32| match () {
            _ if len * 10 > all * 7 => 2,
            _ if (at + len / 2 - all / 2).abs() <= all / 12 => 3,
            _ if at + len / 2 > all / 2 => 1,
            _ => 0,
        };
        let v = if h * 10 > s[1] * 7 { 2 } else { match one(y, h, s[1]) { 2 => 0, a => a } };
        [one(x, w, s[0]), v]
    }

    pub fn add(self: &Rc<Self>, name: &str, at: Option<(f64, f64)>) {
        let Some(e) = make(name, &self.doc.borrow()) else { return };
        self.put(e, at);
    }

    fn put(self: &Rc<Self>, mut e: Element, at: Option<(f64, f64)>) {
        let r = self.settle(e.rect, at);
        e.rect = r;
        e.anchor = self.anchors(r);
        let n = {
            let mut d = self.doc.borrow_mut();
            // Glass goes behind what is already there: words stay in front of it.
            let back = e.class == "AdwBin";
            let i = if back { d.elements.iter().position(|o| o.class != "AdwBin" && o.class != "GtkPicture").unwrap_or(d.elements.len()) } else { d.elements.len() };
            d.elements.insert(i, e);
            i
        };
        self.write(false);
        self.build(Some(n));
        self.chosen.replace(vec![n]);
        self.inspect();
        self.layer.grab_focus();
    }

    /// The place for something dropped with its middle at `at`, or a free one.
    fn settle(&self, r: [i32; 4], at: Option<(f64, f64)>) -> [i32; 4] {
        let d = self.doc.borrow();
        let (w, h) = (r[2].min(d.size[0]), r[3].min(d.size[1]));
        let mut r = match at {
            Some((x, y)) => [x as i32 - w / 2, y as i32 - h / 2, w, h],
            None => [(d.size[0] - w) / 2, (d.size[1] - h) / 2, w, h],
        };
        while at.is_none() && d.elements.iter().any(|e| e.rect[..2] == r[..2]) {
            r[0] += 16;
            r[1] += 16;
        }
        drop(d);
        if at.is_some() {
            r = self.snap(r, &[], [0, 0]).0;
        }
        let s = self.doc.borrow().size;
        [r[0].clamp(0, (s[0] - w).max(0)), r[1].clamp(0, (s[1] - h).max(0)), w, h]
    }

    /// Lines up with the others, the middle and the margins; also says with which lines.
    fn snap(&self, r: [i32; 4], but: &[usize], grip: [i32; 2]) -> ([i32; 4], Vec<(usize, i32)>) {
        let d = self.doc.borrow();
        let (mut r, mut lines) = (r, Vec::new());
        for i in 0..2 {
            let all = d.size[i];
            let mut goals = vec![0, 20, all / 2, all - 20, all];
            for (n, e) in d.elements.iter().enumerate().filter(|(n, _)| !but.contains(n)) {
                let _ = n;
                goals.extend([e.rect[i], e.rect[i] + e.rect[i + 2] / 2, e.rect[i] + e.rect[i + 2]]);
            }
            let mine: &[i32] = match grip[i] {
                0 if grip != [0, 0] => continue,
                -1 => &[0],
                1 => &[2],
                _ => &[1, 0, 2],
            };
            let best = mine.iter().flat_map(|p| goals.iter().map(move |g| (*g, g - (r[i] + r[i + 2] * p / 2)))).min_by_key(|(_, by)| by.abs()).filter(|(_, by)| by.abs() as f64 <= NEAR);
            if let Some((g, by)) = best {
                match grip[i] {
                    -1 => { r[i] += by; r[i + 2] -= by; }
                    1 => r[i + 2] += by,
                    _ => r[i] += by,
                }
                lines.push((i, g));
            }
        }
        (r, lines)
    }

    pub fn delete(self: &Rc<Self>) {
        let gone = self.chosen.take();
        if gone.is_empty() {
            return;
        }
        let mut n = 0;
        self.doc.borrow_mut().elements.retain(|_| { n += 1; !gone.contains(&(n - 1)) });
        self.write(true);
        self.inspect();
    }

    pub fn copy(&self) {
        let d = self.doc.borrow();
        self.copied.replace(self.chosen.borrow().iter().filter_map(|i| d.elements.get(*i).cloned()).collect());
    }

    pub fn paste(self: &Rc<Self>) {
        let all = self.copied.borrow().clone();
        if all.is_empty() {
            return;
        }
        let first = self.doc.borrow().elements.len();
        for mut e in all.clone() {
            let mut d = self.doc.borrow_mut();
            e.id = d.name(e.id.trim_end_matches(|c: char| c.is_ascii_digit()));
            e.rect[0] += 16;
            e.rect[1] += 16;
            d.elements.push(e);
        }
        self.write(true);
        self.chosen.replace((first..first + all.len()).collect());
        self.copy();
        self.inspect();
        self.layer.queue_draw();
    }

    pub fn duplicate(self: &Rc<Self>) {
        self.copy();
        self.paste();
    }

    pub fn select_all(self: &Rc<Self>) {
        let n = self.doc.borrow().elements.len();
        self.choose((0..n).collect());
    }

    pub fn order(self: &Rc<Self>, front: bool) {
        let mut c = self.chosen.borrow().clone();
        c.sort();
        let total = {
            let mut d = self.doc.borrow_mut();
            let mut taken: Vec<Element> = c.iter().rev().map(|i| d.elements.remove(*i)).collect();
            taken.reverse();
            let at = if front { d.elements.len() } else { 0 };
            d.elements.splice(at..at, taken);
            at
        };
        self.write(true);
        self.choose((total..total + c.len()).collect());
    }

    /// Lines up what is chosen; one alone lines up with the window. `side` 0, 1 or 2 is
    /// start, middle or end; `axis` 0 is across.
    pub fn align(self: &Rc<Self>, axis: usize, side: i32) {
        let c = self.chosen.borrow().clone();
        {
            let mut d = self.doc.borrow_mut();
            let (mut a, mut b) = (20, d.size[axis] - 20);
            if c.len() > 1 {
                a = c.iter().map(|i| d.elements[*i].rect[axis]).min().unwrap_or(0);
                b = c.iter().map(|i| d.elements[*i].rect[axis] + d.elements[*i].rect[axis + 2]).max().unwrap_or(0);
            }
            for i in &c {
                let r = &mut d.elements[*i].rect;
                r[axis] = a + (b - a - r[axis + 2]) * side / 2;
            }
        }
        self.reanchor(&c);
        self.write(true);
        self.inspect();
    }

    fn reanchor(&self, which: &[usize]) {
        for i in which {
            let a = self.anchors(self.doc.borrow().elements[*i].rect);
            self.doc.borrow_mut().elements[*i].anchor = a;
        }
    }

    pub fn show_code(&self) {
        let e = self.chosen.borrow().first().and_then(|i| self.doc.borrow().elements.get(*i).cloned());
        match e {
            Some(e) => (self.ask)(Ask::Code(e)),
            None => (self.ask)(Ask::Say("Choose an element first.".into())),
        }
    }

    /// Opens the design as a real window.
    pub fn try_it(&self) {
        let Ok(d) = Design::read(&self.known.borrow(), &self.resources) else { return };
        let s = self.doc.borrow().size;
        let v = adw::ToolbarView::new();
        v.add_top_bar(&adw::HeaderBar::new());
        v.set_content(Some(&d.content()));
        let w = adw::Window::builder().title("Try It").default_width(s[0]).default_height(s[1] + 47).content(&v).build();
        if let Some(p) = self.root.root().and_downcast::<gtk::Window>() {
            w.set_transient_for(Some(&p));
        }
        w.present();
    }

    // ── mouse and keys ──

    fn listen(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.layer.set_draw_func({ let w = w.clone(); move |_, c, _, _| if let Some(m) = w.upgrade() { m.draw(c) } });

        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin({ let w = w.clone(); move |g, x, y| if let Some(m) = w.upgrade() { m.press(x, y, g.current_event_state().intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK)) } });
        drag.connect_drag_update({ let w = w.clone(); move |g, x, y| if let Some(m) = w.upgrade() { m.pull(x, y, g.current_event_state().contains(gdk::ModifierType::ALT_MASK)) } });
        drag.connect_drag_end({ let w = w.clone(); move |_, _, _| if let Some(m) = w.upgrade() { m.release() } });
        self.layer.add_controller(drag);

        let click = gtk::GestureClick::new();
        click.connect_released({ let w = w.clone(); move |_, n, _, _| if let Some(m) = w.upgrade().filter(|m| n == 2 && !m.chosen.borrow().is_empty()) { m.show_code() } });
        self.layer.add_controller(click);

        let menu = gio::Menu::new();
        for part in [&[("Show Code", "win.show-code"), ("Duplicate", "win.duplicate"), ("Delete", "win.delete")][..], &[("Bring to Front", "win.front"), ("Send to Back", "win.back")], &[("Middle Across", "win.middle-across"), ("Middle Down", "win.middle-down")]] {
            let s = gio::Menu::new();
            part.iter().for_each(|(t, a)| s.append(Some(t), Some(a)));
            menu.append_section(None, &s);
        }
        let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        right.connect_pressed({
            let w = w.clone();
            move |_, _, x, y| {
                let Some(m) = w.upgrade() else { return };
                m.press(x, y, false);
                m.drag.replace(Drag::None);
                let p = gtk::PopoverMenu::from_model(Some(&menu));
                p.set_parent(&m.layer);
                p.set_has_arrow(false);
                p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                p.connect_closed(|p| { let p = p.clone(); glib::idle_add_local_once(move || p.unparent()); });
                p.popup();
            }
        });
        self.layer.add_controller(right);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion({ let w = w.clone(); move |_, x, y| if let Some(m) = w.upgrade() { m.layer.set_cursor_from_name(Some(m.cursor(x, y))) } });
        self.layer.add_controller(motion);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let w = w.clone();
            move |_, k, _, state| {
                let Some(m) = w.upgrade() else { return glib::Propagation::Proceed };
                let by = if state.contains(gdk::ModifierType::SHIFT_MASK) { 10 } else { 1 };
                if state.contains(gdk::ModifierType::CONTROL_MASK) {
                    match k {
                        gdk::Key::a => m.select_all(),
                        gdk::Key::c => m.copy(),
                        gdk::Key::x => { m.copy(); m.delete() }
                        gdk::Key::v => m.paste(),
                        _ => return glib::Propagation::Proceed,
                    }
                    return glib::Propagation::Stop;
                }
                let go = match k {
                    gdk::Key::Left => (-by, 0),
                    gdk::Key::Right => (by, 0),
                    gdk::Key::Up => (0, -by),
                    gdk::Key::Down => (0, by),
                    gdk::Key::Delete | gdk::Key::BackSpace => { m.delete(); return glib::Propagation::Stop }
                    gdk::Key::Return => { m.show_code(); return glib::Propagation::Stop }
                    gdk::Key::Escape => { m.choose(vec![]); return glib::Propagation::Stop }
                    _ => return glib::Propagation::Proceed,
                };
                let c = m.chosen.borrow().clone();
                if c.is_empty() {
                    return glib::Propagation::Proceed;
                }
                for i in c {
                    let r = &mut m.doc.borrow_mut().elements[i].rect;
                    r[0] += go.0;
                    r[1] += go.1;
                }
                m.write(true);
                m.inspect();
                glib::Propagation::Stop
            }
        });
        self.layer.add_controller(keys);

        let drop = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::COPY);
        drop.set_types(&[glib::Type::STRING, gdk::FileList::static_type()]);
        drop.set_preload(true);
        drop.connect_motion({
            let w = w.clone();
            move |t, x, y| {
                let Some(m) = w.upgrade() else { return gdk::DragAction::empty() };
                let e = t.value().and_then(|v| v.get::<String>().ok()).and_then(|s| make(s.strip_prefix("atelier:")?, &m.doc.borrow()));
                let o = m.origin();
                m.ghost.set(Some(m.settle(e.map_or([0, 0, 200, 150], |e| e.rect), Some((x - o.0, y - o.1)))));
                m.layer.queue_draw();
                gdk::DragAction::COPY
            }
        });
        drop.connect_leave({ let w = w.clone(); move |_| if let Some(m) = w.upgrade() { m.ghost.set(None); m.layer.queue_draw(); } });
        drop.connect_drop({
            let w = w.clone();
            move |_, v, x, y| {
                let Some(m) = w.upgrade() else { return false };
                m.ghost.set(None);
                let o = m.origin();
                let at = Some((x - o.0, y - o.1));
                if let Ok(files) = v.get::<gdk::FileList>() {
                    for f in files.files().iter().filter_map(|f| f.path()) {
                        m.add_picture(&f, at);
                    }
                    return true;
                }
                let Some(name) = v.get::<String>().ok().and_then(|s| s.strip_prefix("atelier:").map(str::to_owned)) else { return false };
                m.add(&name, at);
                true
            }
        });
        self.layer.add_controller(drop);
    }

    /// Copies a picture into the project and shows it.
    fn add_picture(self: &Rc<Self>, from: &std::path::Path, at: Option<(f64, f64)>) {
        match self.take_picture(from) {
            Ok(name) => {
                let Some(mut e) = make("Picture", &self.doc.borrow()) else { return };
                e.set("file", &format!("satchel-resource:{name}"));
                self.put(e, at);
            }
            Err(e) => (self.ask)(Ask::Say(e)),
        }
    }

    fn take_picture(&self, from: &std::path::Path) -> Result<String, String> {
        gdk::Texture::from_filename(from).map_err(|_| "This is not a picture that can be shown.".to_owned())?;
        // Only simple letters: the name goes into an address.
        let name: String = from.file_name().unwrap_or_default().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
        let name = name.trim_start_matches('.').to_owned();
        let to = self.resources.join(&name);
        if to != from {
            std::fs::create_dir_all(&self.resources).and_then(|_| std::fs::copy(from, &to)).map_err(|e| format!("The picture was not copied: {e}."))?;
        }
        Ok(name)
    }

    fn grip(&self, x: f64, y: f64) -> Option<(usize, [i32; 2])> {
        let c = self.chosen.borrow();
        let [i] = c[..] else { return None };
        let r = self.doc.borrow().elements.get(i)?.rect;
        grips(r).find(|g| (g.0 - x).abs() < 7.0 && (g.1 - y).abs() < 7.0).map(|g| (i, g.2))
    }

    fn at_corner(&self, x: f64, y: f64) -> bool {
        let s = self.doc.borrow().size;
        (x - s[0] as f64 - 6.0).abs() < 12.0 && (y - s[1] as f64 - 6.0).abs() < 12.0
    }

    fn cursor(&self, x: f64, y: f64) -> &'static str {
        let o = self.origin();
        let (x, y) = (x - o.0, y - o.1);
        if self.at_corner(x, y) {
            return "nwse-resize";
        }
        match self.grip(x, y) {
            Some((_, [a, b])) if a == b => "nwse-resize",
            Some((_, [_, 0])) => "ew-resize",
            Some((_, [0, _])) => "ns-resize",
            Some(_) => "nesw-resize",
            None if self.doc.borrow().elements.iter().any(|e| hit(e.rect, x, y)) => "move",
            None => "default",
        }
    }

    fn press(self: &Rc<Self>, x: f64, y: f64, more: bool) {
        self.layer.grab_focus();
        let o = self.origin();
        let (x, y) = (x - o.0, y - o.1);
        self.moved.set(false);
        if let Some((i, g)) = self.grip(x, y) {
            let r = self.doc.borrow().elements[i].rect;
            self.drag.replace(Drag::Size(i, r, g));
            return;
        }
        if self.at_corner(x, y) {
            self.drag.replace(Drag::Window(self.doc.borrow().size));
            return;
        }
        let found = self.doc.borrow().elements.iter().rposition(|e| hit(e.rect, x, y));
        let Some(i) = found else {
            if !more {
                self.choose(vec![]);
            }
            self.drag.replace(Drag::Band(x, y));
            return;
        };
        let mut c = self.chosen.borrow().clone();
        match (c.contains(&i), more) {
            (true, true) => c.retain(|n| *n != i),
            (false, true) => c.push(i),
            (false, false) => c = vec![i],
            _ => {}
        }
        self.choose(c.clone());
        let d = self.doc.borrow();
        self.drag.replace(Drag::Move(c.iter().map(|i| (*i, d.elements[*i].rect)).collect()));
    }

    fn pull(self: &Rc<Self>, dx: f64, dy: f64, free: bool) {
        if !self.moved.get() && dx.abs() + dy.abs() < 4.0 {
            return;
        }
        self.moved.set(true);
        let drag = self.drag.borrow().clone();
        let mut lines = Vec::new();
        let mut now: Vec<(usize, [i32; 4])> = Vec::new();
        match drag {
            Drag::None => return,
            Drag::Move(all) => {
                // The chosen ones move together, lined up as one box.
                let but: Vec<usize> = all.iter().map(|a| a.0).collect();
                let Some((x, y)) = all.iter().map(|a| (a.1[0], a.1[1])).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1))) else { return };
                let (r, b) = all.iter().map(|a| (a.1[0] + a.1[2], a.1[1] + a.1[3])).reduce(|a, b| (a.0.max(b.0), a.1.max(b.1))).unwrap();
                let goal = [x + dx as i32, y + dy as i32, r - x, b - y];
                let (to, l) = if free { (goal, vec![]) } else { self.snap(goal, &but, [0, 0]) };
                lines = l;
                now = all.iter().map(|(i, r)| (*i, [r[0] + to[0] - x, r[1] + to[1] - y, r[2], r[3]])).collect();
            }
            Drag::Size(i, r, g) => {
                let mut to = r;
                for (n, by) in [dx as i32, dy as i32].into_iter().enumerate() {
                    match g[n] {
                        -1 => { let by = by.min(r[n + 2] - 8); to[n] += by; to[n + 2] -= by; }
                        1 => to[n + 2] = (r[n + 2] + by).max(8),
                        _ => {}
                    }
                }
                if !free {
                    (to, lines) = self.snap(to, &[i], g);
                }
                to[2] = to[2].max(8);
                to[3] = to[3].max(8);
                now.push((i, to));
            }
            Drag::Window(s) => {
                let to = [(s[0] + dx as i32 * 2).clamp(120, 4000), (s[1] + dy as i32 * 2).clamp(80, 4000)];
                self.doc.borrow_mut().resize(to);
                let d = self.doc.borrow();
                now = d.elements.iter().enumerate().map(|(i, e)| (i, e.rect)).collect();
                if let Some(c) = &*self.canvas.borrow() {
                    c.set_design_width(to[0]);
                    c.set_design_height(to[1]);
                    c.set_size_request(to[0], to[1]);
                }
            }
            Drag::Band(x, y) => {
                let b = [x.min(x + dx), y.min(y + dy), dx.abs(), dy.abs()];
                self.band.set(Some(b));
                let inside = self.doc.borrow().elements.iter().enumerate().filter(|(_, e)| { let [x, y, w, h] = e.rect.map(f64::from); x < b[0] + b[2] && x + w > b[0] && y < b[1] + b[3] && y + h > b[1] }).map(|(i, _)| i).collect();
                self.chosen.replace(inside);
            }
        }
        if let Some(c) = &*self.canvas.borrow() {
            for (i, r) in &now {
                self.doc.borrow_mut().elements[*i].rect = *r;
                if let Some(w) = std::iter::successors(c.first_child(), |c| c.next_sibling()).nth(*i) {
                    c.place_of(&w).set_properties(&[("x", &r[0]), ("y", &r[1]), ("width", &r[2]), ("height", &r[3])]);
                }
            }
        }
        self.lines.replace(lines);
        self.layer.queue_draw();
    }

    fn release(self: &Rc<Self>) {
        let drag = self.drag.replace(Drag::None);
        self.lines.take();
        self.band.set(None);
        if self.moved.replace(false) {
            match drag {
                Drag::Move(all) => {
                    self.reanchor(&all.iter().map(|a| a.0).collect::<Vec<_>>());
                    self.write(true);
                }
                Drag::Band(..) | Drag::None => {}
                _ => self.write(true),
            }
            self.inspect();
        }
        self.layer.queue_draw();
    }

    fn draw(&self, c: &gtk::cairo::Context) {
        let (ox, oy) = self.origin();
        c.translate(ox, oy);
        let doc = self.doc.borrow();
        let s = doc.size;
        let blue = |a| c.set_source_rgba(0.28, 0.56, 1.0, a);
        let ink = self.layer.color();
        let rect = |r: [i32; 4]| c.rectangle(r[0] as f64 - 0.5, r[1] as f64 - 0.5, r[2] as f64 + 1.0, r[3] as f64 + 1.0);
        // The corner that changes the window's size.
        c.set_line_width(2.0);
        c.set_source_rgba(ink.red() as f64, ink.green() as f64, ink.blue() as f64, 0.5);
        for d in [6.0, 11.0] {
            c.move_to(s[0] as f64 + 8.0, s[1] as f64 + 8.0 - d);
            c.line_to(s[0] as f64 + 8.0 - d, s[1] as f64 + 8.0);
        }
        let _ = c.stroke();
        let chosen = self.chosen.borrow();
        for i in chosen.iter() {
            let Some(e) = doc.elements.get(*i) else { continue };
            blue(1.0);
            c.set_line_width(1.5);
            rect(e.rect);
            let _ = c.stroke();
            if chosen.len() == 1 {
                for (x, y, _) in grips(e.rect) {
                    c.arc(x, y, 4.5, 0.0, std::f64::consts::TAU);
                    c.set_source_rgb(1.0, 1.0, 1.0);
                    let _ = c.fill_preserve();
                    blue(1.0);
                    let _ = c.stroke();
                }
            }
        }
        c.set_source_rgba(1.0, 0.45, 0.72, 0.95);
        c.set_line_width(1.0);
        for (axis, at) in self.lines.borrow().iter() {
            let at = *at as f64 + 0.5;
            if *axis == 0 {
                c.move_to(at, 0.0);
                c.line_to(at, s[1] as f64);
            } else {
                c.move_to(0.0, at);
                c.line_to(s[0] as f64, at);
            }
            let _ = c.stroke();
        }
        if let (true, [i]) = (self.moved.get(), &chosen[..]) {
            let r = doc.elements[*i].rect;
            let t = if matches!(*self.drag.borrow(), Drag::Size(..)) { format!("{} × {}", r[2], r[3]) } else { format!("{}, {}", r[0], r[1]) };
            c.set_font_size(12.0);
            let w = c.text_extents(&t).map_or(50.0, |e| e.width());
            let (x, y) = (r[0] as f64 + r[2] as f64 / 2.0 - w / 2.0, (r[1] + r[3]) as f64 + 24.0);
            blue(0.95);
            c.rectangle(x - 8.0, y - 14.0, w + 16.0, 20.0);
            let _ = c.fill();
            c.set_source_rgb(1.0, 1.0, 1.0);
            c.move_to(x, y);
            let _ = c.show_text(&t);
        }
        for r in self.ghost.get().map(|g| g.map(f64::from)).into_iter().chain(self.band.get()) {
            c.rectangle(r[0], r[1], r[2], r[3]);
            blue(0.18);
            let _ = c.fill_preserve();
            blue(0.9);
            let _ = c.stroke();
        }
    }

    // ── the inspector on the right ──

    fn change(self: &Rc<Self>, i: usize, f: impl FnOnce(&mut Element)) {
        if let Some(e) = self.doc.borrow_mut().elements.get_mut(i) {
            f(e);
        }
        self.write(true);
    }

    fn inspect(self: &Rc<Self>) {
        while let Some(c) = self.inspector.first_child() {
            self.inspector.remove(&c);
        }
        let chosen = self.chosen.borrow().clone();
        let group = |title: &str| {
            let g = adw::PreferencesGroup::builder().title(title).build();
            self.inspector.append(&g);
            g
        };
        let spin = |title: &str, v: f64, (from, to, step): (f64, f64, f64), f: Box<dyn Fn(f64)>| {
            let r = adw::SpinRow::with_range(from, to, step);
            r.set_title(title);
            r.set_value(v);
            r.connect_value_notify(move |r| f(r.value()));
            r
        };
        let pick = |title: &str, names: &[&str], now: usize, f: Box<dyn Fn(usize)>| {
            let r = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(names)).selected(now as u32).build();
            r.connect_selected_notify(move |r| f(r.selected() as usize));
            r
        };
        let weak = Rc::downgrade(self);
        let [i] = chosen[..] else {
            if chosen.is_empty() {
                let g = group("Window");
                let size = self.doc.borrow().size;
                for (n, title) in ["Width", "Height"].into_iter().enumerate() {
                    let w = weak.clone();
                    g.add(&spin(title, size[n] as f64, (80., 4000., 10.), Box::new(move |v| if let Some(m) = w.upgrade() {
                        let mut s = m.doc.borrow().size;
                        s[n] = v as i32;
                        m.doc.borrow_mut().resize(s);
                        m.write(true);
                    })));
                }
                let hint = gtk::Label::builder().label("Drag elements from the left into the window.\n\nDouble-click one to write what it does.\n\nHold Alt while moving to ignore the pink lines.").css_classes(["hint"]).wrap(true).xalign(0.0).build();
                self.inspector.append(&hint);
            } else {
                let g = group(&format!("{} elements", chosen.len()));
                for (title, icon, action) in [("Left", "format-justify-left-symbolic", "win.left"), ("Middle", "format-justify-center-symbolic", "win.middle-across"), ("Right", "format-justify-right-symbolic", "win.right"), ("Top", "go-top-symbolic", "win.top"), ("Middle Down", "object-flip-vertical-symbolic", "win.middle-down"), ("Bottom", "go-bottom-symbolic", "win.bottom")] {
                    g.add(&adw::ButtonRow::builder().title(title).start_icon_name(icon).action_name(action).build());
                }
            }
            return;
        };
        let Some(e) = self.doc.borrow().elements.get(i).cloned() else { return };

        let g = group(&KINDS.iter().filter(|k| make(k.name, &Doc::default()).is_some_and(|m| m.class == e.class && m.styles == e.styles)).map(|k| k.name.to_owned()).next().unwrap_or_else(|| e.class.trim_start_matches("Gtk").trim_start_matches("Adw").to_owned()));
        let name = adw::EntryRow::builder().title("Name in the code").text(&e.id).show_apply_button(true).build();
        name.connect_apply({
            let w = weak.clone();
            move |r| {
                let (Some(m), new) = (w.upgrade(), r.text().trim().to_owned()) else { return };
                let taken = m.doc.borrow().elements.iter().enumerate().any(|(n, e)| n != i && e.id == new) || new == "content";
                if taken || !crate::code::good_name(&new) {
                    r.add_css_class("error");
                    return (m.ask)(Ask::Say(if taken { "Another element has this name.".into() } else { "Use small letters, numbers and _, and start with a letter.".into() }));
                }
                r.remove_css_class("error");
                let old = std::mem::replace(&mut m.doc.borrow_mut().elements[i].id, new.clone());
                m.write(true);
                (m.ask)(Ask::Renamed(old, new));
            }
        });
        g.add(&name);
        if crate::elements::event(&e.class).is_some() {
            g.add(&adw::ButtonRow::builder().title("What It Does…").start_icon_name("atelier-code-symbolic").action_name("win.show-code").build());
        }

        let g = group("");
        for (prop, title, edit) in edits(&e.class) {
            let w = weak.clone();
            let now = e.get(prop).to_owned();
            let set = move |v: &str| if let Some(m) = w.upgrade() { m.change(i, |e| e.set(prop, v)) };
            match edit {
                Edit::Text | Edit::Icon => {
                    let r = adw::EntryRow::builder().title(title).text(&now).build();
                    let icon = matches!(edit, Edit::Icon).then(|| gtk::Image::from_icon_name(&now));
                    if let Some(p) = &icon {
                        r.add_suffix(p);
                    }
                    r.connect_changed(move |r| {
                        if let Some(p) = &icon {
                            p.set_icon_name(Some(&r.text()));
                        }
                        set(&r.text());
                    });
                    g.add(&r);
                }
                Edit::Switch => {
                    let r = adw::SwitchRow::builder().title(title).active(now == "true" || now.is_empty() && prop == "editable").build();
                    r.connect_active_notify(move |r| set(if r.is_active() { "true" } else { "false" }));
                    g.add(&r);
                }
                Edit::Number(a, b, step) => {
                    let r = spin(title, now.parse().unwrap_or(a), (a, b, step), Box::new(move |v| set(&if step < 1.0 { format!("{v:.2}") } else { format!("{v:.0}") })));
                    if step < 1.0 {
                        r.set_digits(2);
                    }
                    g.add(&r);
                }
                Edit::Inner => {
                    let w = weak.clone();
                    let v = e.inner(prop).and_then(|v| v.parse().ok()).unwrap_or(0.0);
                    g.add(&spin(title, v, (-1e6, 1e6, 1.0), Box::new(move |v| if let Some(m) = w.upgrade() { m.change(i, |e| e.set_inner(prop, &format!("{v:.0}"))) })));
                }
                Edit::Items => {
                    let r = adw::EntryRow::builder().title(title).text(e.items().unwrap_or_default().join(", ")).build();
                    let w = weak.clone();
                    r.connect_changed(move |r| if let Some(m) = w.upgrade() {
                        let t = r.text();
                        m.change(i, |e| e.set_items(&t.split(',').map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>()));
                    });
                    g.add(&r);
                }
                Edit::Pick(all) => {
                    let n = all.iter().position(|a| a.0 == now).unwrap_or(if prop == "xalign" { 1 } else { 0 });
                    g.add(&pick(title, &all.iter().map(|a| a.1).collect::<Vec<_>>(), n, Box::new(move |n| if let Some(a) = all.get(n) { set(a.0) })));
                }
                Edit::File => {
                    let r = adw::ActionRow::builder().title(title).subtitle(now.trim_start_matches("satchel-resource:")).activatable(true).build();
                    r.add_suffix(&gtk::Image::from_icon_name("document-open-symbolic"));
                    let w = weak.clone();
                    r.connect_activated(move |r| {
                        let (w, r) = (w.clone(), r.clone());
                        let f = gtk::FileFilter::new();
                        f.add_mime_type("image/*");
                        let win = r.root().and_downcast::<gtk::Window>();
                        let done = move |p: Option<PathBuf>| {
                            let (Some(m), Some(p)) = (w.upgrade(), p) else { return };
                            match m.take_picture(&p) {
                                Ok(name) => {
                                    r.set_subtitle(&name);
                                    m.change(i, |e| e.set("file", &format!("satchel-resource:{name}")));
                                }
                                Err(e) => (m.ask)(Ask::Say(e)),
                            }
                        };
                        if crate::host::satchel() {
                            return satchel::ui::background(picture_from_outside, done);
                        }
                        gtk::FileDialog::builder().title("Choose a Picture").default_filter(&f).build().open(win.as_ref(), gio::Cancellable::NONE, move |f| done(f.ok().and_then(|f| f.path())));
                    });
                    g.add(&r);
                }
            }
        }

        let all = looks(&e.class);
        if !all.is_empty() {
            let g = group("Look");
            let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(4).row_spacing(6).column_spacing(6).build();
            for (class, title) in all {
                let b = gtk::ToggleButton::builder().label(*title).active(e.styles.iter().any(|s| s == class)).css_classes(["chip"]).build();
                let w = weak.clone();
                b.connect_toggled(move |b| if let Some(m) = w.upgrade() {
                    m.change(i, |e| {
                        e.styles.retain(|s| s != class);
                        if b.is_active() {
                            e.styles.push(class.to_string());
                        }
                    });
                });
                flow.insert(&b, -1);
            }
            g.add(&flow);
        }

        let g = group("Place");
        for (n, title) in ["Left", "Top", "Width", "Height"].into_iter().enumerate() {
            let w = weak.clone();
            g.add(&spin(title, e.rect[n] as f64, (if n < 2 { -4000. } else { 1. }, 4000., 1.), Box::new(move |v| if let Some(m) = w.upgrade() { m.change(i, |e| e.rect[n] = v as i32) })));
        }
        let g = group("When the window grows");
        for (n, title, names) in [(0, "Across", ["Stays left", "Stays right", "Stretches", "Stays in the middle"]), (1, "Down", ["Stays at the top", "Stays at the bottom", "Stretches", "Stays in the middle"])] {
            let w = weak.clone();
            g.add(&pick(title, &names, e.anchor[n].clamp(0, 3) as usize, Box::new(move |v| if let Some(m) = w.upgrade() { m.change(i, |e| e.anchor[n] = v as i32) })));
        }
    }
}

/// MAN lets the user choose a picture and hands over only that file; its copy gets the name.
fn picture_from_outside() -> Option<PathBuf> {
    let mut f = satchel::open_file(&["png", "jpg", "jpeg", "svg", "webp", "gif"]).ok()??;
    let dir = std::env::temp_dir().join("atelier");
    std::fs::create_dir_all(&dir).ok()?;
    let to = dir.join(Path::new(&f.name).file_name()?);
    std::io::copy(&mut f.file, &mut std::fs::File::create(&to).ok()?).ok()?;
    Some(to)
}
