//! The app's page: satchel.toml as a form. The text keeps its comments.
use crate::editor::{replace, text};
use adw::prelude::*;
use gtk::glib;
use satchel::ui::{adw, gtk};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use toml_edit::{value, Array, DocumentMut, Item, Table};

pub struct Info {
    pub root: gtk::ScrolledWindow,
    page: gtk::Box,
    buffer: sourceview5::Buffer,
    folder: PathBuf,
    known: RefCell<String>,
}

const PERMISSIONS: [(&str, &str, &str, &str); 5] = [
    ("internet", "Internet", "network-wireless-symbolic", "To load the weather"),
    ("notifications", "Notifications", "preferences-system-notifications-symbolic", "To tell you when it is done"),
    ("microphone", "Microphone", "audio-input-microphone-symbolic", "To record your voice"),
    ("camera", "Camera", "camera-photo-symbolic", "To take pictures"),
    ("shortcuts", "Keyboard Shortcuts", "input-keyboard-symbolic", "To start it from anywhere"),
];
const CATEGORIES: [&str; 7] = ["", "social", "creativity", "productivity", "games", "utilities", "development"];

impl Info {
    pub fn new(buffer: &sourceview5::Buffer, folder: PathBuf) -> Rc<Self> {
        let page = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(22).margin_top(26).margin_bottom(40).margin_start(20).margin_end(20).build();
        let root = gtk::ScrolledWindow::builder().child(&adw::Clamp::builder().maximum_size(680).child(&page).build()).vexpand(true).hexpand(true).build();
        let me = Rc::new(Self { root, page, buffer: buffer.clone(), folder, known: RefCell::default() });
        let w = Rc::downgrade(&me);
        buffer.connect_changed(move |_| {
            let w = w.clone();
            glib::idle_add_local_once(move || if let Some(m) = w.upgrade() { if *m.known.borrow() != text(&m.buffer) { m.show() } });
        });
        me.show();
        me
    }

    fn change(&self, f: impl FnOnce(&mut DocumentMut)) {
        let Ok(mut d) = text(&self.buffer).parse::<DocumentMut>() else { return };
        f(&mut d);
        self.known.replace(d.to_string());
        replace(&self.buffer, &d.to_string());
    }

    fn show(self: &Rc<Self>) {
        while let Some(c) = self.page.first_child() {
            self.page.remove(&c);
        }
        let t = text(&self.buffer);
        self.known.replace(t.clone());
        let d = match t.parse::<DocumentMut>() {
            Ok(d) => d,
            Err(e) => {
                self.page.append(&adw::StatusPage::builder().icon_name("dialog-warning-symbolic").title("satchel.toml cannot be read").description(glib::markup_escape_text(&format!("{}\n\nOpen “Code” above to put it right.", e.message()))).build());
                return;
            }
        };
        let head = gtk::Box::builder().spacing(18).build();
        let picture = crate::app_icon(&self.folder, 96);
        head.append(&picture);
        let names = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).build();
        names.append(&gtk::Label::builder().label(d["name"].as_str().unwrap_or("")).xalign(0.0).css_classes(["title-1"]).build());
        names.append(&gtk::Label::builder().label("The icon is icon.png or icon.svg in the project.").xalign(0.0).css_classes(["dim-label"]).build());
        head.append(&names);
        self.page.append(&head);

        let g = adw::PreferencesGroup::builder().title("App").build();
        for (key, title) in [("name", "Name"), ("version", "Version, like 1.0"), ("summary", "What it does, in one line"), ("developer", "Made by"), ("id", "Id, its own for ever")] {
            let r = adw::EntryRow::builder().title(title).text(d.get(key).and_then(Item::as_str).unwrap_or("")).build();
            let w = Rc::downgrade(self);
            r.connect_changed(move |r| if let Some(m) = w.upgrade() { m.change(|d| d[key] = value(r.text().as_str())) });
            g.add(&r);
        }
        let now = d.get("category").and_then(Item::as_str).unwrap_or("");
        let c = adw::ComboRow::builder().title("Kind of App").model(&gtk::StringList::new(&["Other", "Social", "Creativity", "Productivity", "Games", "Utilities", "Development"])).selected(CATEGORIES.iter().position(|c| *c == now).unwrap_or(0) as u32).build();
        let w = Rc::downgrade(self);
        c.connect_selected_notify(move |c| if let Some(m) = w.upgrade() {
            m.change(|d| match CATEGORIES[c.selected() as usize] {
                "" => drop(d.remove("category")),
                k => d["category"] = value(k),
            });
        });
        g.add(&c);
        let list = |d: &DocumentMut, k: &str| d.get(k).and_then(Item::as_array).map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        for (key, title) in [("keywords", "Also found as, with commas"), ("opens", "Opens files ending in, like txt, md")] {
            let r = adw::EntryRow::builder().title(title).text(list(&d, key)).build();
            let w = Rc::downgrade(self);
            r.connect_changed(move |r| if let Some(m) = w.upgrade() {
                let a: Array = r.text().split(',').map(|s| s.trim().trim_start_matches('.')).filter(|s| !s.is_empty()).collect();
                m.change(|d| if a.is_empty() { drop(d.remove(key)) } else { d[key] = value(a) });
            });
            g.add(&r);
        }
        self.page.append(&g);

        let g = adw::PreferencesGroup::builder().title("What It May Ask For").description("MAN asks the user the first time your app uses it, with your reason.").build();
        for (key, title, icon, example) in PERMISSIONS {
            let old = d.get("permissions").and_then(|p| p.get(key));
            let on = old.is_some();
            let why = old.and_then(|p| p.get("reason")).and_then(Item::as_str).unwrap_or(example);
            let r = adw::ExpanderRow::builder().title(title).show_enable_switch(true).enable_expansion(on).expanded(on).build();
            r.add_prefix(&gtk::Image::from_icon_name(icon));
            let reason = adw::EntryRow::builder().title("Why").text(why).build();
            r.add_row(&reason);
            let w = Rc::downgrade(self);
            reason.connect_changed(move |r| if let Some(m) = w.upgrade() { m.change(|d| d["permissions"][key]["reason"] = value(r.text().as_str())) });
            if key == "internet" {
                let hosts = old.and_then(|p| p.get("hosts")).and_then(Item::as_array).map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                let h = adw::EntryRow::builder().title("Only these addresses (empty: all)").text(hosts).build();
                let w = Rc::downgrade(self);
                h.connect_changed(move |r| if let Some(m) = w.upgrade() {
                    let a: Array = r.text().split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
                    m.change(|d| if a.is_empty() { if let Some(t) = d["permissions"][key].as_table_like_mut() { t.remove("hosts"); } } else { d["permissions"][key]["hosts"] = value(a) });
                });
                r.add_row(&h);
            }
            let w = Rc::downgrade(self);
            r.connect_enable_expansion_notify(move |r| {
                let Some(m) = w.upgrade() else { return };
                let on = r.enables_expansion();
                m.change(|d| {
                    let p = d.entry("permissions").or_insert_with(|| { let mut t = Table::new(); t.set_implicit(true); Item::Table(t) });
                    if on {
                        let mut t = Table::new();
                        t["reason"] = value(reason.text().as_str());
                        p[key] = Item::Table(t);
                    } else if let Some(p) = p.as_table_like_mut() {
                        p.remove(key);
                    }
                });
            });
            g.add(&r);
        }
        self.page.append(&g);

        for (key, title, about, third) in [("shortcuts", "Keys That Work Everywhere", "Needs the permission Keyboard Shortcuts.", true), ("actions", "Actions in the Launcher", "What people can start directly, like “New Note”.", false)] {
            let g = adw::PreferencesGroup::builder().title(title).description(about).build();
            let add = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("Add").css_classes(["flat"]).valign(gtk::Align::Center).build();
            g.set_header_suffix(Some(&add));
            let w = Rc::downgrade(self);
            add.connect_clicked(move |_| if let Some(m) = w.upgrade() {
                m.change(|d| {
                    let a = d.entry(key).or_insert_with(|| Item::ArrayOfTables(Default::default()));
                    if let Some(a) = a.as_array_of_tables_mut() {
                        let mut t = Table::new();
                        t["id"] = value(format!("{}{}", &key[..key.len() - 1], a.len() + 1));
                        t["name"] = value("New");
                        if third {
                            t["keys"] = value("<Super><Shift>x");
                        }
                        a.push(t);
                    }
                });
                m.show();
            });
            for (n, t) in d.get(key).and_then(Item::as_array_of_tables).into_iter().flatten().enumerate() {
                let r = adw::ExpanderRow::builder().title(t.get("name").and_then(Item::as_str).unwrap_or("")).build();
                for (k, title) in [("name", "Name"), ("id", "Id in the code"), ("keys", "Keys, like <Super><Shift>x")].into_iter().take(if third { 3 } else { 2 }) {
                    let e = adw::EntryRow::builder().title(glib::markup_escape_text(title)).text(t.get(k).and_then(Item::as_str).unwrap_or("")).build();
                    let w = Rc::downgrade(self);
                    e.connect_changed(move |e| if let Some(m) = w.upgrade() { m.change(|d| if let Some(t) = d[key].as_array_of_tables_mut().and_then(|a| a.get_mut(n)) { t[k] = value(e.text().as_str()) }) });
                    r.add_row(&e);
                }
                let gone = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text("Remove").css_classes(["flat"]).valign(gtk::Align::Center).build();
                let w = Rc::downgrade(self);
                gone.connect_clicked(move |_| if let Some(m) = w.upgrade() {
                    m.change(|d| if let Some(a) = d[key].as_array_of_tables_mut() { a.remove(n); if a.is_empty() { d.remove(key); } });
                    m.show();
                });
                r.add_suffix(&gone);
                g.add(&r);
            }
            self.page.append(&g);
        }
    }
}
