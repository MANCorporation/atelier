//! A window design: reads and writes the part of GTK's .ui files that the designer edits.
//! Everything it does not know is kept as it was written.

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Prop {
    pub name: String,
    pub value: String,
    /// Other attributes, as written: ` translatable="yes"`.
    pub attrs: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Element {
    pub class: String,
    pub id: String,
    pub props: Vec<Prop>,
    pub styles: Vec<String>,
    /// x, y, width, height
    pub rect: [i32; 4],
    /// 0 start, 1 end, 2 both, 3 middle; across and down.
    pub anchor: [i32; 2],
    /// Children and other parts, as written.
    pub more: Vec<String>,
}

impl Element {
    pub fn get(&self, name: &str) -> &str {
        self.props.iter().find(|p| p.name == name).map_or("", |p| &p.value)
    }
    pub fn set(&mut self, name: &str, value: &str) {
        match self.props.iter_mut().find(|p| p.name == name) {
            Some(p) => p.value = value.into(),
            None => self.props.push(Prop { name: name.into(), value: value.into(), attrs: String::new() }),
        }
    }
    /// A property of something inside, like the highest value of a slider.
    pub fn inner(&self, name: &str) -> Option<&str> {
        let key = format!("<property name=\"{name}\">");
        self.more.iter().find_map(|m| m.split_once(&key)?.1.split_once("</property>").map(|v| v.0))
    }
    pub fn set_inner(&mut self, name: &str, value: &str) {
        let key = format!("<property name=\"{name}\">");
        for m in &mut self.more {
            if let Some(a) = m.find(&key).map(|i| i + key.len()) {
                if let Some(n) = m[a..].find("</property>") {
                    m.replace_range(a..a + n, &escape(value));
                    return;
                }
            }
        }
    }
    pub fn items(&self) -> Option<Vec<String>> {
        let m = self.more.iter().find(|m| m.contains("GtkStringList"))?;
        let d = roxmltree::Document::parse(m).ok()?;
        Some(d.descendants().filter(|n| n.has_tag_name("item")).map(|n| n.text().unwrap_or("").into()).collect())
    }
    pub fn set_items(&mut self, items: &[&str]) {
        self.more.retain(|m| !m.contains("GtkStringList"));
        self.more.push(string_list(items));
    }
}

pub fn string_list(items: &[&str]) -> String {
    let items: String = items.iter().map(|i| format!("<item>{}</item>", escape(i))).collect();
    format!("<property name=\"model\"><object class=\"GtkStringList\"><items>{items}</items></object></property>")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub size: [i32; 2],
    /// Back to front.
    pub elements: Vec<Element>,
    /// Other parts of the window, as written.
    pub more: Vec<String>,
}

impl Default for Doc {
    fn default() -> Self {
        Self { size: [480, 360], elements: vec![], more: vec![] }
    }
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl Doc {
    pub fn parse(text: &str) -> Result<Self, String> {
        let d = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
        let root = d.root_element().children().find(|n| n.is_element() && n.attribute("id") == Some("content")).ok_or("There is no part with the id “content”.")?;
        if root.attribute("class") != Some("SatchelCanvas") {
            return Err("This file was not drawn in Atelier; it can be changed as text.".into());
        }
        let mut doc = Self::default();
        for n in root.children().filter(|n| n.is_element()) {
            let value = || n.text().unwrap_or("").trim();
            match (n.tag_name().name(), n.attribute("name")) {
                ("property", Some("design-width" | "design_width")) => doc.size[0] = value().parse().unwrap_or(480),
                ("property", Some("design-height" | "design_height")) => doc.size[1] = value().parse().unwrap_or(360),
                ("child", _) => match n.children().find(|c| c.has_tag_name("object")) {
                    Some(o) => doc.elements.push(element(text, o)),
                    None => doc.more.push(text[n.range()].into()),
                },
                _ => doc.more.push(text[n.range()].into()),
            }
        }
        Ok(doc)
    }

    pub fn xml(&self) -> String {
        let mut s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<interface>\n  <object class=\"SatchelCanvas\" id=\"content\">\n    <property name=\"design-width\">{}</property>\n    <property name=\"design-height\">{}</property>\n", self.size[0], self.size[1]);
        for m in &self.more {
            s += &format!("    {m}\n");
        }
        for e in &self.elements {
            s += &format!("    <child>\n      <object class=\"{}\" id=\"{}\">\n", escape(&e.class), escape(&e.id));
            for p in &e.props {
                s += &format!("        <property name=\"{}\"{}>{}</property>\n", p.name, p.attrs, escape(&p.value));
            }
            for m in &e.more {
                s += &format!("        {m}\n");
            }
            if !e.styles.is_empty() {
                s += "        <style>\n";
                for c in &e.styles {
                    s += &format!("          <class name=\"{}\"/>\n", escape(c));
                }
                s += "        </style>\n";
            }
            s += "        <layout>\n";
            for (n, v) in ["x", "y", "width", "height"].iter().zip(e.rect).chain(["anchor-h", "anchor-v"].iter().zip(e.anchor)) {
                if !(n.starts_with("anchor") && v == 0) {
                    s += &format!("          <property name=\"{n}\">{v}</property>\n");
                }
            }
            s += "        </layout>\n      </object>\n    </child>\n";
        }
        s + "  </object>\n</interface>\n"
    }

    /// A free name like "button2".
    pub fn name(&self, base: &str) -> String {
        let taken = |n: &str| n == "content" || self.elements.iter().any(|e| e.id == n);
        std::iter::once(base.to_owned()).chain((2..).map(|i| format!("{base}{i}"))).find(|n| !taken(n)).unwrap()
    }

    /// Makes the window another size; everything keeps to its sides.
    pub fn resize(&mut self, size: [i32; 2]) {
        for e in &mut self.elements {
            for i in 0..2 {
                let more = size[i] - self.size[i];
                match e.anchor[i] {
                    1 => e.rect[i] += more,
                    2 => e.rect[i + 2] = (e.rect[i + 2] + more).max(8),
                    3 => e.rect[i] += more / 2,
                    _ => {}
                }
            }
        }
        self.size = size;
    }
}

fn element(text: &str, o: roxmltree::Node) -> Element {
    let mut e = Element { class: o.attribute("class").unwrap_or("GtkLabel").into(), id: o.attribute("id").unwrap_or("").into(), rect: [0, 0, 120, 40], ..Default::default() };
    for n in o.children().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "property" if n.children().all(|c| c.is_text()) => e.props.push(Prop {
                name: n.attribute("name").unwrap_or("").into(),
                value: n.text().unwrap_or("").into(),
                attrs: n.attributes().filter(|a| a.name() != "name").map(|a| format!(" {}=\"{}\"", a.name(), escape(a.value()))).collect(),
            }),
            "style" => e.styles.extend(n.children().filter_map(|c| c.attribute("name")).map(Into::into)),
            "layout" => {
                for p in n.children().filter(|c| c.is_element()) {
                    let v = p.text().unwrap_or("").trim().parse().unwrap_or(0);
                    match p.attribute("name").unwrap_or("").replace('_', "-").as_str() {
                        "x" => e.rect[0] = v,
                        "y" => e.rect[1] = v,
                        "width" => e.rect[2] = v,
                        "height" => e.rect[3] = v,
                        "anchor-h" => e.anchor[0] = v,
                        "anchor-v" => e.anchor[1] = v,
                        _ => {}
                    }
                }
            }
            _ => e.more.push(text[n.range()].into()),
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_comes_back_the_same() {
        let t = include_str!("../../satchel-sdk/templates/window/src/window.ui");
        assert_eq!(Doc::parse(t).unwrap().xml(), t);
    }

    #[test]
    fn unknown_parts_are_kept() {
        let t = r#"<interface><object class="SatchelCanvas" id="content"><child><object class="GtkBox" id="b"><property name="tooltip-text" translatable="yes">A &amp; B</property><child><object class="GtkLabel"/></child></object></child></object></interface>"#;
        let d = Doc::parse(t).unwrap();
        assert_eq!(d.elements[0].get("tooltip-text"), "A & B");
        let x = d.xml();
        assert!(x.contains(r#"translatable="yes">A &amp; B<"#) && x.contains(r#"<child><object class="GtkLabel"/></child>"#));
        assert_eq!(Doc::parse(&x).unwrap(), d);
    }

    #[test]
    fn inner_parts_and_sizes() {
        let mut d = Doc { elements: vec![crate::elements::make("Slider", &Doc::default()).unwrap(), crate::elements::make("Choice", &Doc::default()).unwrap()], ..Doc::default() };
        d.elements[0].set_inner("upper", "7");
        d.elements[1].set_items(&["a<b", "c"]);
        let mut d = Doc::parse(&d.xml()).unwrap();
        assert_eq!(d.elements[0].inner("upper"), Some("7"));
        assert_eq!(d.elements[1].items().unwrap(), ["a<b", "c"]);
        d.elements[0].anchor = [2, 1];
        let r = d.elements[0].rect;
        d.resize([580, 400]);
        assert_eq!(d.elements[0].rect, [r[0], r[1] + 40, r[2] + 100, r[3]]);
    }
}
