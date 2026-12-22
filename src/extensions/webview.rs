use std::collections::BTreeMap;

use eframe::egui::{self, RichText, Stroke};
use serde_json::{Value, json};

use crate::Palette;

#[derive(Debug, Clone)]
enum Node {
    Text(String),
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
        children: Vec<Node>,
    },
}

struct Frame {
    tag: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

#[derive(Clone, Copy)]
struct InlineStyle {
    size: f32,
    strong: bool,
    italics: bool,
    code: bool,
    strike: bool,
    muted: bool,
}

impl Default for InlineStyle {
    fn default() -> Self {
        Self {
            size: 13.0,
            strong: false,
            italics: false,
            code: false,
            strike: false,
            muted: false,
        }
    }
}

struct Run {
    text: String,
    strong: bool,
    italics: bool,
    code: bool,
    strike: bool,
    muted: bool,
}

enum InlineItem {
    Run(Run),
    Link { label: String, target: String },
    Image(String),
    Action(ActionItem),
    Checkbox(CheckboxItem),
    TextInput(TextInputItem),
}

struct ActionItem {
    label: String,
    id: String,
    message: Option<Value>,
    tab: Option<(String, String)>,
    goto_tab: Option<(String, String)>,
    scroll_to: Option<String>,
    active: bool,
    disabled: bool,
    style_link: bool,
}

struct CheckboxItem {
    name: String,
    checked: bool,
    message: Option<Value>,
    disabled: bool,
}

struct TextInputItem {
    name: String,
    value: String,
    placeholder: String,
    width: f32,
    message: Option<Value>,
    disabled: bool,
}

struct RenderState {
    counter: u64,
}

impl RenderState {
    fn next_id(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InputValue {
    Text(String),
    Checked(bool),
}

impl InputValue {
    fn to_json(&self) -> Value {
        match self {
            InputValue::Text(value) => Value::String(value.clone()),
            InputValue::Checked(value) => Value::Bool(*value),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WebviewUiState {
    active_tabs: BTreeMap<String, String>,
    inputs: BTreeMap<String, InputValue>,
    input_baselines: BTreeMap<String, InputValue>,
    actions: Vec<Value>,
    pending_scroll: Option<String>,
}

impl WebviewUiState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take_actions(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.actions)
    }

    fn prepare(&mut self, nodes: &[Node]) {
        let mut tabs: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut panels: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut explicit: BTreeMap<String, String> = BTreeMap::new();
        let mut defaults: BTreeMap<String, InputValue> = BTreeMap::new();
        scan_ui_defaults(nodes, &mut tabs, &mut panels, &mut explicit, &mut defaults);
        for (group, list) in &tabs {
            let valid = self.active_tabs.get(group).is_some_and(|active| list.contains(active));
            if !valid {
                let chosen = explicit
                    .get(group)
                    .filter(|active| list.contains(active))
                    .cloned()
                    .or_else(|| list.first().cloned());
                if let Some(chosen) = chosen {
                    self.active_tabs.insert(group.clone(), chosen);
                } else {
                    self.active_tabs.remove(group);
                }
            }
        }
        for (group, list) in &panels {
            if tabs.contains_key(group) {
                continue;
            }
            let valid = self.active_tabs.get(group).is_some_and(|active| list.contains(active));
            if !valid {
                let chosen = explicit
                    .get(group)
                    .filter(|active| list.contains(active))
                    .cloned()
                    .or_else(|| list.first().cloned());
                if let Some(chosen) = chosen {
                    self.active_tabs.insert(group.clone(), chosen);
                } else {
                    self.active_tabs.remove(group);
                }
            }
        }
        let known_groups: Vec<String> = tabs
            .keys()
            .chain(panels.keys())
            .cloned()
            .collect();
        self.active_tabs.retain(|group, _| known_groups.contains(group));
        for (name, default) in &defaults {
            if self.input_baselines.get(name) != Some(default) || !self.inputs.contains_key(name) {
                self.inputs.insert(name.clone(), default.clone());
            }
        }
        self.inputs.retain(|name, _| defaults.contains_key(name));
        self.input_baselines = defaults;
    }

    fn active_tab(&self, group: &str, tab: &str) -> bool {
        self.active_tabs
            .get(group)
            .is_some_and(|active| active == tab)
    }

    fn panel_visible(&self, attrs: &[(String, String)]) -> bool {
        let Some(panel) = attr(attrs, "data-nova-tab-panel") else {
            return true;
        };
        let group = attr(attrs, "data-nova-tab-group").unwrap_or("main");
        match self.active_tabs.get(group) {
            Some(active) => active == panel,
            None => true,
        }
    }

    fn input_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        for (name, value) in &self.inputs {
            map.insert(name.clone(), value.to_json());
        }
        Value::Object(map)
    }

    fn emit_action(&mut self, message: Option<Value>, label: &str, id: &str) {
        let mut value = match message {
            Some(value) => value,
            None => json!({ "type": "click", "label": label, "id": id }),
        };
        if let Value::Object(map) = &mut value {
            map.insert("inputs".to_owned(), self.input_json());
        }
        self.actions.push(value);
    }
}

fn scan_ui_defaults(
    nodes: &[Node],
    tabs: &mut BTreeMap<String, Vec<String>>,
    panels: &mut BTreeMap<String, Vec<String>>,
    explicit: &mut BTreeMap<String, String>,
    defaults: &mut BTreeMap<String, InputValue>,
) {
    for node in nodes {
        let Node::Element {
            tag,
            attrs,
            children,
        } = node
        else {
            continue;
        };
        let group = attr(attrs, "data-nova-tab-group")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("main")
            .to_owned();
        if let Some(tab) = attr(attrs, "data-nova-tab").map(str::trim).filter(|value| !value.is_empty()) {
            let list = tabs.entry(group.clone()).or_default();
            if !list.iter().any(|candidate| candidate == tab) {
                list.push(tab.to_owned());
            }
            if is_truthy(attr(attrs, "data-nova-active")) || attr(attrs, "aria-selected") == Some("true") {
                explicit.entry(group.clone()).or_insert_with(|| tab.to_owned());
            }
        }
        if let Some(panel) = attr(attrs, "data-nova-tab-panel").map(str::trim).filter(|value| !value.is_empty()) {
            let list = panels.entry(group.clone()).or_default();
            if !list.iter().any(|candidate| candidate == panel) {
                list.push(panel.to_owned());
            }
            if is_truthy(attr(attrs, "data-nova-active")) {
                explicit.entry(group.clone()).or_insert_with(|| panel.to_owned());
            }
        }
        if tag == "input"
            && let Some(name) = attr(attrs, "data-nova-input")
                .or_else(|| attr(attrs, "name"))
                .map(str::trim)
                .filter(|value| !value.is_empty())
        {
            let input_type = attr(attrs, "type").unwrap_or("text").to_ascii_lowercase();
            let value = if input_type == "checkbox" {
                InputValue::Checked(has_attr(attrs, "checked") || is_truthy(attr(attrs, "data-nova-checked")))
            } else {
                InputValue::Text(attr(attrs, "value").unwrap_or("").to_owned())
            };
            defaults.entry(name.to_owned()).or_insert(value);
        }
        scan_ui_defaults(children, tabs, panels, explicit, defaults);
    }
}

pub fn render_interactive(
    ui: &mut egui::Ui,
    html: &str,
    palette: &Palette,
    ui_state: &mut WebviewUiState,
) -> Vec<Value> {
    let nodes = parse_html(html);
    ui_state.prepare(&nodes);
    let mut state = RenderState { counter: 0 };
    let style = InlineStyle::default();
    render_flow(ui, &nodes, palette, &mut state, style, ui_state);
    ui_state.take_actions()
}

#[cfg(test)]
pub fn html_text(html: &str) -> String {
    let nodes = parse_html(html);
    let mut out = String::new();
    collect_block_text(&nodes, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
fn collect_block_text(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => {
                out.push_str(text);
                out.push(' ');
            }
            Node::Element { tag, children, .. } => {
                if matches!(tag.as_str(), "script" | "style" | "noscript" | "template" | "svg") {
                    continue;
                }
                collect_block_text(children, out);
                if is_block_tag(tag) {
                    out.push('\n');
                }
            }
        }
    }
}

fn parse_html(input: &str) -> Vec<Node> {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut stack = vec![Frame {
        tag: String::new(),
        attrs: Vec::new(),
        children: Vec::new(),
    }];
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        let Some(offset) = find_byte(bytes, cursor, b'<') else {
            push_text(&mut stack, decode_entities(&input[cursor..]));
            break;
        };
        if offset > cursor {
            push_text(&mut stack, decode_entities(&input[cursor..offset]));
        }
        if input[offset..].starts_with("<!--") {
            cursor = input[offset + 4..]
                .find("-->")
                .map(|end| offset + 4 + end + 3)
                .unwrap_or(bytes.len());
            continue;
        }
        if offset + 1 >= bytes.len() {
            push_text(&mut stack, "<".to_owned());
            break;
        }
        if bytes[offset + 1] == b'!' || bytes[offset + 1] == b'?' {
            cursor = find_byte(bytes, offset + 2, b'>')
                .map(|end| end + 1)
                .unwrap_or(bytes.len());
            continue;
        }
        if bytes[offset + 1] == b'/' {
            let Some(end) = find_byte(bytes, offset + 2, b'>') else {
                break;
            };
            let tag = lower[offset + 2..end]
                .trim()
                .trim_end_matches('/')
                .trim()
                .to_ascii_lowercase();
            cursor = end + 1;
            if let Some(position) = stack
                .iter()
                .rposition(|frame| !frame.tag.is_empty() && frame.tag == tag)
            {
                while stack.len() > position {
                    let frame = stack.pop().expect("frame exists");
                    let element = Node::Element {
                        tag: frame.tag,
                        attrs: frame.attrs,
                        children: frame.children,
                    };
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(element);
                    }
                }
            }
            continue;
        }
        let Some(end) = find_tag_end(bytes, offset + 1) else {
            push_text(&mut stack, decode_entities(&input[offset..]));
            break;
        };
        let (tag, attrs, self_closing) = parse_start_tag(&input[offset + 1..end]);
        cursor = end + 1;
        if tag.is_empty() {
            continue;
        }
        if matches!(
            tag.as_str(),
            "script" | "style" | "noscript" | "template" | "svg"
        ) {
            let close = format!("</{tag}");
            if let Some(found) = lower[cursor..].find(&close) {
                let closing_end = find_byte(bytes, cursor + found, b'>')
                    .map(|end| end + 1)
                    .unwrap_or(bytes.len());
                cursor = closing_end;
            } else {
                break;
            }
            continue;
        }
        if self_closing || is_void_tag(&tag) {
            stack.last_mut().expect("root").children.push(Node::Element {
                tag,
                attrs,
                children: Vec::new(),
            });
        } else {
            stack.push(Frame {
                tag,
                attrs,
                children: Vec::new(),
            });
        }
    }
    while stack.len() > 1 {
        let frame = stack.pop().expect("frame exists");
        let element = Node::Element {
            tag: frame.tag,
            attrs: frame.attrs,
            children: frame.children,
        };
        stack.last_mut().expect("root").children.push(element);
    }
    stack.pop().expect("root").children
}

fn find_byte(bytes: &[u8], start: usize, needle: u8) -> Option<usize> {
    bytes
        .get(start..)?
        .iter()
        .position(|byte| *byte == needle)
        .map(|offset| start + offset)
}

fn find_tag_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        match quote {
            Some(active) => {
                if byte == active {
                    quote = None;
                }
            }
            None => {
                if byte == b'"' || byte == b'\'' {
                    quote = Some(byte);
                } else if byte == b'>' {
                    return Some(index);
                }
            }
        }
        index += 1;
    }
    None
}

fn parse_start_tag(raw: &str) -> (String, Vec<(String, String)>, bool) {
    let trimmed = raw.trim();
    let self_closing = trimmed.ends_with('/');
    let body = trimmed.trim_end_matches('/').trim();
    let tag_end = body
        .find(|ch: char| ch.is_whitespace())
        .unwrap_or(body.len());
    let tag = body[..tag_end].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut rest = &body[tag_end..];
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let Some(eq) = rest.find('=') else {
            let name = rest.trim().to_ascii_lowercase();
            if !name.is_empty() {
                attrs.push((name, String::new()));
            }
            break;
        };
        let name = rest[..eq].trim().to_ascii_lowercase();
        let after = rest[eq + 1..].trim_start();
        let (value, consumed) = if let Some(stripped) = after.strip_prefix('"') {
            let end = stripped.find('"').unwrap_or(stripped.len());
            (stripped[..end].to_owned(), end + 2)
        } else if let Some(stripped) = after.strip_prefix('\'') {
            let end = stripped.find('\'').unwrap_or(stripped.len());
            (stripped[..end].to_owned(), end + 2)
        } else {
            let end = after
                .find(|ch: char| ch.is_whitespace())
                .unwrap_or(after.len());
            (after[..end].to_owned(), end)
        };
        if !name.is_empty() {
            attrs.push((name, decode_entities(&value)));
        }
        let offset = rest.len() - after.len() + consumed;
        rest = &rest[offset.min(rest.len())..];
    }
    (tag, attrs, self_closing)
}

fn push_text(stack: &mut [Frame], text: String) {
    if text.is_empty() {
        return;
    }
    if let Some(frame) = stack.last_mut() {
        match frame.children.last_mut() {
            Some(Node::Text(existing)) => existing.push_str(&text),
            _ => frame.children.push(Node::Text(text)),
        }
    }
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        rest = &rest[index..];
        let Some(end) = rest[..rest.len().min(16)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = if let Some(number) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
            u32::from_str_radix(number, 16).ok().and_then(char::from_u32)
        } else if let Some(number) = entity.strip_prefix('#') {
            number.parse::<u32>().ok().and_then(char::from_u32)
        } else {
            match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                "hellip" => Some('…'),
                "copy" => Some('©'),
                "reg" => Some('®'),
                "trade" => Some('™'),
                "laquo" => Some('«'),
                "raquo" => Some('»'),
                "lsquo" => Some('‘'),
                "rsquo" => Some('’'),
                "ldquo" => Some('“'),
                "rdquo" => Some('”'),
                "bull" => Some('•'),
                "times" => Some('×'),
                "divide" => Some('÷'),
                "minus" => Some('−'),
                "rarr" => Some('→'),
                "larr" => Some('←'),
                "uarr" => Some('↑'),
                "darr" => Some('↓'),
                "check" => Some('✓'),
                _ => None,
            }
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "dd"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "html"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "ul"
    )
}

fn render_flow(
    ui: &mut egui::Ui,
    nodes: &[Node],
    palette: &Palette,
    state: &mut RenderState,
    style: InlineStyle,
    ui_state: &mut WebviewUiState,
) {
    let mut inline: Vec<&Node> = Vec::new();
    for node in nodes {
        let block = matches!(node, Node::Element { tag, .. } if is_block_tag(tag));
        if block {
            if !inline.is_empty() {
                render_inline_nodes(ui, &inline, palette, style, ui_state);
                inline.clear();
            }
            if let Node::Element {
                tag,
                attrs,
                children,
            } = node
            {
                if !ui_state.panel_visible(attrs) {
                    continue;
                }
                let scroll_here = ui_state.pending_scroll.as_deref().is_some_and(|target| {
                    attr(attrs, "id") == Some(target) || attr(attrs, "name") == Some(target)
                });
                if scroll_here {
                    let response = ui
                        .scope(|ui| {
                            render_block(ui, tag, attrs, children, palette, state, style, ui_state);
                        })
                        .response;
                    response.scroll_to_me(Some(egui::Align::TOP));
                    ui_state.pending_scroll = None;
                } else {
                    render_block(ui, tag, attrs, children, palette, state, style, ui_state);
                }
            }
        } else {
            if let Node::Element { attrs, .. } = node
                && !ui_state.panel_visible(attrs)
            {
                continue;
            }
            inline.push(node);
        }
    }
    if !inline.is_empty() {
        render_inline_nodes(ui, &inline, palette, style, ui_state);
    }
}

fn render_block(
    ui: &mut egui::Ui,
    tag: &str,
    attrs: &[(String, String)],
    children: &[Node],
    palette: &Palette,
    state: &mut RenderState,
    style: InlineStyle,
    ui_state: &mut WebviewUiState,
) {
    match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let size = match tag {
                "h1" => 26.0,
                "h2" => 22.0,
                "h3" => 18.5,
                "h4" => 16.0,
                "h5" => 14.5,
                _ => 13.5,
            };
            let mut heading = style;
            heading.size = size;
            heading.strong = true;
            render_inline_nodes(ui, &refs(children), palette, heading, ui_state);
            ui.add_space(4.0);
        }
        "p" => {
            render_inline_nodes(ui, &refs(children), palette, style, ui_state);
            ui.add_space(5.0);
        }
        "pre" => {
            let mut text = collect_raw_text(children);
            if text.starts_with('\n') {
                text.remove(0);
            }
            let language = code_block_language(attrs, children);
            render_code_block(ui, &text, language.as_deref(), palette, state);
            ui.add_space(5.0);
        }
        "blockquote" => {
            let mut quote = style;
            quote.muted = true;
            egui::Frame::new()
                .fill(palette.surface)
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(egui::CornerRadius::same(4))
                .inner_margin(8.0)
                .show(ui, |ui| {
                    render_flow(ui, children, palette, state, quote, ui_state);
                });
            ui.add_space(4.0);
        }
        "ul" | "ol" => {
            let mut counter = 1usize;
            for child in children {
                let Node::Element {
                    tag: child_tag,
                    children: child_children,
                    ..
                } = child
                else {
                    continue;
                };
                if child_tag != "li" {
                    continue;
                }
                let marker = if tag == "ol" {
                    let marker = format!("{counter}.");
                    counter += 1;
                    marker
                } else {
                    "•".to_owned()
                };
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(marker).color(palette.accent));
                    ui.vertical(|ui| render_flow(ui, child_children, palette, state, style, ui_state));
                });
            }
            ui.add_space(3.0);
        }
        "li" => {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new("•").color(palette.accent));
                ui.vertical(|ui| render_flow(ui, children, palette, state, style, ui_state));
            });
        }
        "table" => render_table(ui, children, palette, state, style, ui_state),
        "hr" => {
            ui.separator();
        }
        "summary" => {
            let mut strong = style;
            strong.strong = true;
            render_inline_nodes(ui, &refs(children), palette, strong, ui_state);
            ui.add_space(2.0);
        }
        "dt" => {
            let mut strong = style;
            strong.strong = true;
            render_inline_nodes(ui, &refs(children), palette, strong, ui_state);
        }
        "dd" => {
            ui.indent(("webview-dd", state.next_id()), |ui| {
                render_flow(ui, children, palette, state, style, ui_state);
            });
        }
        "figcaption" => {
            let mut muted = style;
            muted.muted = true;
            muted.size = 11.5;
            render_inline_nodes(ui, &refs(children), palette, muted, ui_state);
            ui.add_space(3.0);
        }
        _ => {
            if is_horizontal_container(attrs) {
                render_inline_nodes(ui, &refs(children), palette, style, ui_state);
                ui.add_space(4.0);
            } else {
                render_flow(ui, children, palette, state, style, ui_state);
            }
        }
    }
}

fn is_horizontal_container(attrs: &[(String, String)]) -> bool {
    has_class(attrs, "nova-toolbar")
        || has_class(attrs, "nova-tabs")
        || has_attr(attrs, "data-nova-toolbar")
}

fn code_block_language(attrs: &[(String, String)], children: &[Node]) -> Option<String> {
    if let Some(language) = attr(attrs, "data-language").map(str::trim).filter(|value| !value.is_empty()) {
        return Some(language.to_owned());
    }
    for child in children {
        if let Node::Element { tag, attrs, .. } = child {
            if tag != "code" {
                continue;
            }
            if let Some(language) = attr(attrs, "data-language").map(str::trim).filter(|value| !value.is_empty()) {
                return Some(language.to_owned());
            }
            if let Some(class) = attr(attrs, "class") {
                for token in class.split_whitespace() {
                    if let Some(language) = token.strip_prefix("language-")
                        && !language.is_empty()
                    {
                        return Some(language.to_owned());
                    }
                }
            }
        }
    }
    None
}

fn refs(nodes: &[Node]) -> Vec<&Node> {
    nodes.iter().collect()
}

fn render_code_block(
    ui: &mut egui::Ui,
    text: &str,
    language: Option<&str>,
    palette: &Palette,
    state: &mut RenderState,
) {
    let id = state.next_id();
    egui::Frame::new()
        .fill(palette.surface)
        .stroke(Stroke::new(1.0, palette.border))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(8.0)
        .show(ui, |ui| {
            if let Some(language) = language {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(language.to_ascii_uppercase())
                            .monospace()
                            .size(10.0)
                            .color(palette.muted),
                    );
                });
                ui.separator();
            }
            egui::ScrollArea::horizontal()
                .id_salt(("webview-code-block", id))
                .show(ui, |ui| {
                    if text.is_empty() {
                        ui.label(RichText::new(" ").monospace().color(palette.text));
                        return;
                    }
                    for line in text.lines() {
                        let shown = if line.is_empty() { " " } else { line };
                        ui.add(
                            egui::Label::new(
                                RichText::new(shown).monospace().color(palette.text),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    }
                });
        });
}

fn render_table(
    ui: &mut egui::Ui,
    children: &[Node],
    palette: &Palette,
    state: &mut RenderState,
    style: InlineStyle,
    ui_state: &mut WebviewUiState,
) {
    let mut rows: Vec<Vec<&[Node]>> = Vec::new();
    let mut headers: Vec<&[Node]> = Vec::new();
    collect_table_rows(children, &mut headers, &mut rows);
    if headers.is_empty() && rows.is_empty() {
        return;
    }
    let id = state.next_id();
    egui::Grid::new(("webview-table", id))
        .striped(true)
        .spacing([14.0, 4.0])
        .show(ui, |ui| {
            if !headers.is_empty() {
                let mut head_style = style;
                head_style.strong = true;
                for cell in &headers {
                    ui.vertical(|ui| render_inline_nodes(ui, &refs(cell), palette, head_style, ui_state));
                }
                ui.end_row();
            }
            for row in &rows {
                for cell in row {
                    ui.vertical(|ui| render_inline_nodes(ui, &refs(cell), palette, style, ui_state));
                }
                ui.end_row();
            }
        });
    ui.add_space(5.0);
}

fn collect_table_rows<'a>(
    nodes: &'a [Node],
    headers: &mut Vec<&'a [Node]>,
    rows: &mut Vec<Vec<&'a [Node]>>,
) {
    for node in nodes {
        let Node::Element { tag, children, .. } = node else {
            continue;
        };
        match tag.as_str() {
            "thead" | "tbody" | "tfoot" => collect_table_rows(children, headers, rows),
            "tr" => {
                let mut cells = Vec::new();
                let mut is_header = false;
                for child in children {
                    let Node::Element {
                        tag: cell_tag,
                        children: cell_children,
                        ..
                    } = child
                    else {
                        continue;
                    };
                    if cell_tag == "th" || cell_tag == "td" {
                        if cell_tag == "th" {
                            is_header = true;
                        }
                        cells.push(cell_children.as_slice());
                    }
                }
                if is_header && headers.is_empty() {
                    headers.extend(cells);
                } else {
                    rows.push(cells);
                }
            }
            _ => {}
        }
    }
}

fn collect_raw_text(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element { tag, children, .. } => {
                if tag == "br" {
                    out.push('\n');
                } else if !matches!(tag.as_str(), "script" | "style" | "noscript" | "template") {
                    out.push_str(&collect_raw_text(children));
                }
            }
        }
    }
    out
}

fn render_inline_nodes(
    ui: &mut egui::Ui,
    nodes: &[&Node],
    palette: &Palette,
    style: InlineStyle,
    ui_state: &mut WebviewUiState,
) {
    let mut items: Vec<InlineItem> = Vec::new();
    for node in nodes {
        collect_inline(node, style, palette, &mut items, ui_state);
    }
    trim_inline(&mut items);
    if items.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut pending: Vec<Run> = Vec::new();
        let flush = |ui: &mut egui::Ui, pending: &mut Vec<Run>| {
            if pending.is_empty() {
                return;
            }
            let mut job = egui::text::LayoutJob::default();
            for run in pending.drain(..) {
                let font_id = if run.code {
                    egui::FontId::monospace(style.size)
                } else {
                    egui::FontId::proportional(style.size)
                };
                let color = if run.muted {
                    palette.muted
                } else if run.strong {
                    ui.visuals().strong_text_color()
                } else {
                    palette.text
                };
                let mut format = egui::TextFormat {
                    font_id,
                    color,
                    italics: run.italics,
                    ..Default::default()
                };
                if run.code {
                    format.background = palette.bg;
                    format.background_corner_radius = egui::CornerRadius::same(3);
                    format.color = palette.type_color;
                }
                if run.strike {
                    format.strikethrough = Stroke::new(1.0, color);
                }
                job.append(&run.text, 0.0, format);
            }
            ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Wrap));
        };
        for item in items {
            match item {
                InlineItem::Run(run) => pending.push(run),
                InlineItem::Link { label, target } => {
                    flush(ui, &mut pending);
                    let text = RichText::new(label).color(palette.accent).underline();
                    if target.starts_with("https://") || target.starts_with("http://") {
                        ui.hyperlink_to(text, target);
                    } else {
                        ui.label(text).on_hover_text(target);
                    }
                }
                InlineItem::Image(alt) => {
                    flush(ui, &mut pending);
                    let label = if alt.is_empty() {
                        "[Image]".to_owned()
                    } else {
                        format!("[Image: {alt}]")
                    };
                    ui.label(RichText::new(label).italics().color(palette.muted));
                }
                InlineItem::Action(item) => {
                    flush(ui, &mut pending);
                    ui.add_space(4.0);
                    let clicked = if item.style_link {
                        let response = ui.add_enabled(
                            !item.disabled,
                            egui::Link::new(
                                RichText::new(&item.label)
                                    .color(palette.accent)
                                    .underline(),
                            ),
                        );
                        response.clicked()
                    } else {
                        let fill = if item.active { palette.accent } else { palette.surface };
                        let text_color = if item.active { palette.bg } else { palette.text };
                        let button = egui::Button::new(RichText::new(&item.label).color(text_color))
                            .fill(fill)
                            .stroke(Stroke::new(1.0, palette.border));
                        ui.add_enabled(!item.disabled, button).clicked()
                    };
                    if clicked {
                        let mut handled = false;
                        if let Some((group, tab)) = &item.tab {
                            ui_state.active_tabs.insert(group.clone(), tab.clone());
                            handled = true;
                        }
                        if let Some((group, tab)) = &item.goto_tab {
                            ui_state.active_tabs.insert(group.clone(), tab.clone());
                            handled = true;
                        }
                        if let Some(target) = &item.scroll_to {
                            ui_state.pending_scroll = Some(target.clone());
                            handled = true;
                        }
                        if handled {
                            ui.ctx().request_repaint();
                        }
                        if item.message.is_some() || !handled {
                            ui_state.emit_action(item.message.clone(), &item.label, &item.id);
                        }
                    }
                    ui.add_space(4.0);
                }
                InlineItem::Checkbox(item) => {
                    flush(ui, &mut pending);
                    ui.add_space(4.0);
                    let mut checked = ui_state
                        .inputs
                        .get(&item.name)
                        .map(|value| matches!(value, InputValue::Checked(true)))
                        .unwrap_or(item.checked);
                    let response = ui.add_enabled(!item.disabled, egui::Checkbox::new(&mut checked, ""));
                    if response.changed() {
                        if !item.name.is_empty() {
                            ui_state
                                .inputs
                                .insert(item.name.clone(), InputValue::Checked(checked));
                        }
                        if let Some(message) = &item.message {
                            let mut message = message.clone();
                            if let Value::Object(map) = &mut message {
                                map.insert("value".to_owned(), Value::Bool(checked));
                                map.insert("inputs".to_owned(), ui_state.input_json());
                            }
                            ui_state.actions.push(message);
                        }
                    }
                    ui.add_space(4.0);
                }
                InlineItem::TextInput(item) => {
                    flush(ui, &mut pending);
                    ui.add_space(4.0);
                    let mut value = if item.name.is_empty() {
                        item.value.clone()
                    } else {
                        match ui_state.inputs.get(&item.name) {
                            Some(InputValue::Text(value)) => value.clone(),
                            _ => item.value.clone(),
                        }
                    };
                    let edit = egui::TextEdit::singleline(&mut value)
                        .desired_width(item.width)
                        .hint_text(&item.placeholder);
                    let response = ui.add_enabled(!item.disabled, edit);
                    if response.changed() && !item.name.is_empty() {
                        ui_state
                            .inputs
                            .insert(item.name.clone(), InputValue::Text(value.clone()));
                    }
                    let submitted =
                        response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    if submitted && let Some(message) = &item.message {
                        let mut message = message.clone();
                        if let Value::Object(map) = &mut message {
                            map.insert("value".to_owned(), Value::String(value.clone()));
                            map.insert("inputs".to_owned(), ui_state.input_json());
                        }
                        ui_state.actions.push(message);
                    }
                    ui.add_space(4.0);
                }
            }
        }
        flush(ui, &mut pending);
    });
}

fn collect_inline(
    node: &Node,
    style: InlineStyle,
    palette: &Palette,
    items: &mut Vec<InlineItem>,
    ui_state: &WebviewUiState,
) {
    match node {
        Node::Text(text) => {
            let collapsed = collapse_whitespace(text);
            if collapsed.is_empty() {
                return;
            }
            if matches!(items.last(), Some(InlineItem::Run(run)) if run.text.ends_with(' ')) {
                let trimmed = collapsed.trim_start();
                if trimmed.is_empty() {
                    return;
                }
                push_run(items, trimmed, style, palette);
            } else {
                push_run(items, &collapsed, style, palette);
            }
        }
        Node::Element {
            tag,
            attrs,
            children,
        } => match tag.as_str() {
            "br" => push_run(items, "\n", style, palette),
            "img" => {
                let alt = attr(attrs, "alt").unwrap_or_default().to_owned();
                items.push(InlineItem::Image(alt));
            }
            "a" => {
                let label = raw_plain_text(children);
                let label = collapse_whitespace(&label).trim().to_owned();
                if label.is_empty() {
                    return;
                }
                if attr(attrs, "data-nova-message").is_some()
                    || attr(attrs, "data-nova-tab").is_some()
                    || attr(attrs, "data-nova-goto-tab").is_some()
                    || attr(attrs, "data-nova-scroll-to").is_some()
                {
                    items.push(InlineItem::Action(action_item(label, attrs, ui_state, true)));
                } else if let Some(href) = attr(attrs, "href") {
                    if let Some(anchor) = href.strip_prefix('#') {
                        items.push(InlineItem::Action(ActionItem {
                            label,
                            id: anchor.to_owned(),
                            message: None,
                            tab: None,
                            goto_tab: None,
                            scroll_to: Some(anchor.to_owned()),
                            active: false,
                            disabled: false,
                            style_link: true,
                        }));
                    } else {
                        items.push(InlineItem::Link {
                            label,
                            target: href.to_owned(),
                        });
                    }
                } else {
                    push_run(items, &label, style, palette);
                }
            }
            "button" => {
                let label = raw_plain_text(children);
                let label = collapse_whitespace(&label).trim().to_owned();
                items.push(InlineItem::Action(action_item(label, attrs, ui_state, false)));
            }
            "input" => {
                let input_type = attr(attrs, "type").unwrap_or("text").to_ascii_lowercase();
                let name = attr(attrs, "data-nova-input")
                    .or_else(|| attr(attrs, "name"))
                    .map(str::trim)
                    .unwrap_or("")
                    .to_owned();
                let disabled = has_attr(attrs, "disabled") || is_truthy(attr(attrs, "data-nova-disabled"));
                let message = attr(attrs, "data-nova-message").map(parse_message_attr);
                if input_type == "checkbox" {
                    let checked = ui_state
                        .inputs
                        .get(&name)
                        .map(|value| matches!(value, InputValue::Checked(true)))
                        .unwrap_or_else(|| has_attr(attrs, "checked") || is_truthy(attr(attrs, "data-nova-checked")));
                    items.push(InlineItem::Checkbox(CheckboxItem {
                        name,
                        checked,
                        message,
                        disabled,
                    }));
                } else {
                    let value = match ui_state.inputs.get(&name) {
                        Some(InputValue::Text(value)) => value.clone(),
                        _ => attr(attrs, "value").unwrap_or("").to_owned(),
                    };
                    let placeholder = attr(attrs, "placeholder").unwrap_or("").to_owned();
                    let width = attr(attrs, "size")
                        .and_then(|value| value.trim().parse::<f32>().ok())
                        .map(|size| (size * 8.0).clamp(64.0, 480.0))
                        .unwrap_or(180.0);
                    items.push(InlineItem::TextInput(TextInputItem {
                        name,
                        value,
                        placeholder,
                        width,
                        message,
                        disabled,
                    }));
                }
            }
            "strong" | "b" => {
                let mut next = style;
                next.strong = true;
                for child in children {
                    collect_inline(child, next, palette, items, ui_state);
                }
            }
            "em" | "i" => {
                let mut next = style;
                next.italics = true;
                for child in children {
                    collect_inline(child, next, palette, items, ui_state);
                }
            }
            "code" | "kbd" | "samp" | "tt" => {
                let mut next = style;
                next.code = true;
                for child in children {
                    collect_inline(child, next, palette, items, ui_state);
                }
            }
            "s" | "del" | "strike" => {
                let mut next = style;
                next.strike = true;
                for child in children {
                    collect_inline(child, next, palette, items, ui_state);
                }
            }
            "mark" => {
                let mut next = style;
                next.strong = true;
                for child in children {
                    collect_inline(child, next, palette, items, ui_state);
                }
            }
            "script" | "style" | "noscript" | "template" | "svg" => {}
            _ => {
                let mut next = style;
                if has_class(attrs, "nova-muted") {
                    next.muted = true;
                }
                for child in children {
                    collect_inline(child, next, palette, items, ui_state);
                }
            }
        },
    }
}

fn parse_message_attr(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::String(String::new());
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| Value::String(trimmed.to_owned()))
}

fn action_item(
    label: String,
    attrs: &[(String, String)],
    ui_state: &WebviewUiState,
    style_link: bool,
) -> ActionItem {
    let group = attr(attrs, "data-nova-tab-group")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("main")
        .to_owned();
    let tab = attr(attrs, "data-nova-tab")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|tab| (group.clone(), tab.to_owned()));
    let goto_group = attr(attrs, "data-nova-goto-group")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(&group)
        .to_owned();
    let goto_tab = attr(attrs, "data-nova-goto-tab")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|tab| (goto_group, tab.to_owned()));
    let scroll_to = attr(attrs, "data-nova-scroll-to")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.trim_start_matches('#').to_owned());
    let active = tab
        .as_ref()
        .is_some_and(|(group, tab)| ui_state.active_tab(group, tab));
    let disabled = has_attr(attrs, "disabled") || is_truthy(attr(attrs, "data-nova-disabled"));
    let message = attr(attrs, "data-nova-message").map(parse_message_attr);
    let id = attr(attrs, "data-nova-id")
        .or_else(|| attr(attrs, "id"))
        .or_else(|| attr(attrs, "name"))
        .unwrap_or("")
        .to_owned();
    ActionItem {
        label,
        id,
        message,
        tab,
        goto_tab,
        scroll_to,
        active,
        disabled,
        style_link,
    }
}

fn has_attr(attrs: &[(String, String)], name: &str) -> bool {
    attrs.iter().any(|(key, _)| key == name)
}

fn has_class(attrs: &[(String, String)], name: &str) -> bool {
    attr(attrs, "class").is_some_and(|class| class.split_whitespace().any(|token| token == name))
}

fn is_truthy(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        let value = value.trim();
        value.is_empty() || value.eq_ignore_ascii_case("true") || value == "1"
    })
}

fn push_run(items: &mut Vec<InlineItem>, text: &str, style: InlineStyle, _palette: &Palette) {
    if let Some(InlineItem::Run(last)) = items.last_mut()
        && last.strong == style.strong
        && last.italics == style.italics
        && last.code == style.code
        && last.strike == style.strike
        && last.muted == style.muted
    {
        last.text.push_str(text);
        return;
    }
    items.push(InlineItem::Run(Run {
        text: text.to_owned(),
        strong: style.strong,
        italics: style.italics,
        code: style.code,
        strike: style.strike,
        muted: style.muted,
    }));
}

fn trim_inline(items: &mut Vec<InlineItem>) {
    if let Some(InlineItem::Run(first)) = items.first_mut() {
        first.text = first.text.trim_start_matches([' ', '\n']).to_owned();
    }
    if matches!(items.first(), Some(InlineItem::Run(run)) if run.text.is_empty()) {
        items.remove(0);
    }
    if let Some(InlineItem::Run(last)) = items.last_mut() {
        last.text = last.text.trim_end_matches(' ').to_owned();
    }
    if matches!(items.last(), Some(InlineItem::Run(run)) if run.text.is_empty()) {
        items.pop();
    }
}

fn raw_plain_text(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element { tag, children, .. } => {
                if tag == "br" {
                    out.push(' ');
                } else if !matches!(tag.as_str(), "script" | "style" | "noscript" | "template") {
                    out.push_str(&raw_plain_text(children));
                }
            }
        }
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_whitespace = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !in_whitespace {
                out.push(' ');
                in_whitespace = true;
            }
        } else {
            out.push(ch);
            in_whitespace = false;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_drops_script_and_style_contents() {
        let nodes = parse_html(
            "<html><head><style>body{color:red}</style><script>alert('x')</script></head><body><h1>Title &amp; More</h1><p>Hello <b>world</b></p></body></html>",
        );
        let text = collect_raw_text(&nodes);
        assert!(!text.contains("alert"));
        assert!(!text.contains("color:red"));
        assert!(text.contains("Title & More"));
    }

    #[test]
    fn html_text_returns_readable_content() {
        let text = html_text("<h1>Hello</h1><p>World &lt;3 <code>x()</code></p>");
        assert_eq!(text, "Hello World <3 x()");
    }

    #[test]
    fn entities_decode_numeric_and_named() {
        assert_eq!(decode_entities("&#65;&#x42;&nbsp;&mdash;"), "AB —");
    }

    #[test]
    fn malformed_markup_is_tolerated() {
        let nodes = parse_html("<div><p>one<b>two</div><p>three");
        let text = html_text("<div><p>one<b>two</div><p>three");
        assert!(text.contains("one"));
        assert!(text.contains("three"));
        assert!(!nodes.is_empty());
    }

    #[test]
    fn interactive_state_tracks_tabs_and_input_defaults() {
        let html = r#"
            <div class="nova-toolbar">
              <button data-nova-tab="preview" data-nova-active="true">Preview</button>
              <button data-nova-tab="outline">Outline</button>
            </div>
            <div data-nova-tab-panel="preview"><input data-nova-input="query" value="hello"></div>
            <div data-nova-tab-panel="outline"></div>
        "#;
        let nodes = parse_html(html);
        let mut state = WebviewUiState::new();
        state.prepare(&nodes);
        assert!(state.active_tab("main", "preview"));
        assert_eq!(
            state.inputs.get("query"),
            Some(&InputValue::Text("hello".to_owned()))
        );
        state
            .inputs
            .insert("query".to_owned(), InputValue::Text("edited".to_owned()));
        state.prepare(&nodes);
        assert_eq!(
            state.inputs.get("query"),
            Some(&InputValue::Text("edited".to_owned()))
        );
        state.active_tabs.insert("main".to_owned(), "outline".to_owned());
        state.prepare(&nodes);
        assert!(state.active_tab("main", "outline"));
        let outline_panel = parse_html(r#"<div data-nova-tab-panel="outline"></div>"#);
        let Node::Element { attrs, .. } = &outline_panel[0] else {
            panic!("missing panel");
        };
        assert!(state.panel_visible(attrs));
        let preview_panel = parse_html(r#"<div data-nova-tab-panel="preview"></div>"#);
        let Node::Element { attrs, .. } = &preview_panel[0] else {
            panic!("missing panel");
        };
        assert!(!state.panel_visible(attrs));
    }

    #[test]
    fn messages_parse_json_and_attach_named_inputs() {
        assert_eq!(parse_message_attr("refresh"), Value::String("refresh".to_owned()));
        assert_eq!(
            parse_message_attr(r#"{"type":"search"}"#),
            json!({ "type": "search" })
        );
        let mut state = WebviewUiState::new();
        state
            .inputs
            .insert("query".to_owned(), InputValue::Text("markdown".to_owned()));
        state.emit_action(Some(json!({ "type": "search" })), "Search", "");
        state.emit_action(None, "Refresh", "refresh");
        let actions = state.take_actions();
        assert_eq!(
            actions[0],
            json!({
                "type": "search",
                "inputs": { "query": "markdown" }
            })
        );
        assert_eq!(
            actions[1],
            json!({
                "type": "click",
                "label": "Refresh",
                "id": "refresh",
                "inputs": { "query": "markdown" }
            })
        );
    }
}
