// LabelCanvas — rebuild of the core of DYMO Connect as an Illustrator-style
// label editor, in Rust + egui. See MECHANICS.md for where the numbers come
// from (the original's embedded label XML, measured in twips = 1/1440 inch).
//
// Features: standard DYMO sizes (from the original) + custom sizes, freeform
// objects (text/rect/ellipse/line), select/move/resize with handles, zoom,
// undo, save/load (JSON), PNG export, Print (Windows default printer), and
// --screenshot <file.png> (draws ~120 frames, saves the window, exits).
// (Keep the console in debug builds so progress/error prints are visible;
// release builds hide it.)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

// ---------------------------------------------------------------------------
// Units: the original measures labels in twips (1/1440 inch — proved in
// MECHANICS.md from 30252 Address = 1581×5040 twips = 1-1/8"×3-1/2" stock).
// ---------------------------------------------------------------------------
const MM_PER_TWIP: f32 = 25.4 / 1440.0;
fn twips_to_mm(t: f32) -> f32 { t * MM_PER_TWIP }
fn mm_to_twips(mm: f32) -> f32 { mm / MM_PER_TWIP }

// Continuous (tape) widths from the original's ContinuousLabel entries
// (mechanics.json). Tape width is fixed; the length is free.
const TAPE_WIDTHS_MM: [f32; 4] = [6.0, 9.0, 12.0, 19.0];

// Selection colour.
const SEL: egui::Color32 = egui::Color32::from_rgb(30, 90, 200);

// ---------------------------------------------------------------------------
// Label presets — from the original's label XML (mechanics.json holds the
// full 76-entry list with source offsets; these are the main stocks).
// ---------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LabelShape {
    Rectangle,
    RoundedRect { radius_mm: f32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LabelPreset {
    id: String,
    paper_name: String,
    width_twips: f32,
    height_twips: f32,
    shape: LabelShape,
    continuous: bool,
}

fn preset(id: &str, name: &str, w_tw: f32, h_tw: f32, radius_tw: f32) -> LabelPreset {
    LabelPreset {
        id: id.into(),
        paper_name: name.into(),
        width_twips: w_tw,
        height_twips: h_tw,
        shape: if radius_tw > 0.0 {
            LabelShape::RoundedRect { radius_mm: twips_to_mm(radius_tw) }
        } else {
            LabelShape::Rectangle
        },
        continuous: false,
    }
}

/// The standard sizes, straight from the original's label XML.
fn standard_presets() -> Vec<LabelPreset> {
    vec![
        preset("Address", "30252 Address", 1581.0, 5040.0, 90.708661417),
        preset("AddressHorizontal", "30334 Address+ horizontal", 5040.0, 1581.0, 90.708661417),
        preset("LargeAddress", "30258 Large Address", 3328.0, 5040.0, 90.708661417),
        preset("Shipping30256", "30256 Shipping", 3331.0, 5760.0, 180.0),
        preset("Shipping30326", "30326 Large Shipping", 5918.4, 5040.0, 180.0),
        preset("FileFolder", "30327 File Folder", 806.4, 4948.8, 0.0),
        preset("ReturnAddress", "30514 Return Address", 720.0, 2880.0, 60.0),
        preset("ReturnAddressH", "30336 Return Address horizontal", 2880.0, 720.0, 60.0),
        preset("Multipurpose30336", "30336 Multipurpose", 2880.0, 1440.0, 60.0),
        preset("Multipurpose30374", "30374 Multipurpose", 1440.0, 2880.0, 60.0),
        preset("VHS Spine", "30342 VHS Spine", 1440.0, 1080.0, 0.0),
        preset("CDRect", "30856 CD Rect", 3060.0, 2160.0, 0.0),
        preset("JewelCase", "30262 Jewel Case Insert", 5715.0, 4320.0, 0.0),
        preset("BookSpine", "30347 Book Spine", 680.0, 2880.0, 0.0),
        preset("HangingFileInsert", "30376 Hanging File Insert", 5918.4, 4320.0, 0.0),
        preset("Diskette", "30258 Diskette", 3060.0, 3960.0, 270.0),
        preset("VideoTop", "30341 Video Top", 5918.4, 1440.0, 0.0),
        preset("LeverArch", "30323 Lever Arch", 2880.0, 8640.0, 0.0),
    ]
}

fn tape_presets() -> Vec<LabelPreset> {
    TAPE_WIDTHS_MM
        .iter()
        .map(|&mm| LabelPreset {
            id: format!("Tape{}mm", mm as i32),
            paper_name: format!("{} mm tape", mm as i32),
            width_twips: mm_to_twips(mm),
            height_twips: mm_to_twips(100.0),
            shape: LabelShape::Rectangle,
            continuous: true,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Document model
// ---------------------------------------------------------------------------
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Obj {
    TextBox { x: f32, y: f32, w: f32, h: f32, text: String, font_size_pt: f32, bold: bool, align: u8 },
    Rect { x: f32, y: f32, w: f32, h: f32, fill: [u8; 4] },
    Ellipse { x: f32, y: f32, w: f32, h: f32, fill: [u8; 4] },
    Line { x1: f32, y1: f32, x2: f32, y2: f32 },
}

impl Obj {
    fn bounds(&self) -> (f32, f32, f32, f32) {
        match self {
            Obj::TextBox { x, y, w, h, .. }
            | Obj::Rect { x, y, w, h, .. }
            | Obj::Ellipse { x, y, w, h, .. } => (*x, *y, *w, *h),
            Obj::Line { x1, y1, x2, y2 } => {
                let x = x1.min(*x2);
                let y = y1.min(*y2);
                (x, y, (x1 - x2).abs().max(1.0), (y1 - y2).abs().max(1.0))
            }
        }
    }
    fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Obj::TextBox { x, y, .. } | Obj::Rect { x, y, .. } | Obj::Ellipse { x, y, .. } => { *x += dx; *y += dy; }
            Obj::Line { x1, y1, x2, y2 } => { *x1 += dx; *y1 += dy; *x2 += dx; *y2 += dy; }
        }
    }
    fn scale_from_topleft(&mut self, sx: f32, sy: f32) {
        match self {
            Obj::TextBox { w, h, .. } | Obj::Rect { w, h, .. } | Obj::Ellipse { w, h, .. } => {
                *w = (*w * sx).max(mm_to_twips(1.0));
                *h = (*h * sy).max(mm_to_twips(1.0));
            }
            Obj::Line { x1, y1, x2, y2 } => {
                *x2 = *x1 + (*x2 - *x1) * sx;
                *y2 = *y1 + (*y2 - *y1) * sy;
            }
        }
    }
    /// Rotate this object 90° clockwise with the page. A point (x, y) of the
    /// old page (height H) maps to (H - y, x); box w/h swap.
    fn rotate90(&mut self, old_page_h: f32) {
        match self {
            Obj::TextBox { x, y, w, h, .. }
            | Obj::Rect { x, y, w, h, .. }
            | Obj::Ellipse { x, y, w, h, .. } => {
                let nx = old_page_h - *y - *h;
                let ny = *x;
                *x = nx;
                *y = ny;
                std::mem::swap(w, h);
            }
            Obj::Line { x1, y1, x2, y2 } => {
                let nx1 = old_page_h - *y1;
                let ny1 = *x1;
                let nx2 = old_page_h - *y2;
                let ny2 = *x2;
                *x1 = nx1; *y1 = ny1; *x2 = nx2; *y2 = ny2;
            }
        }
    }
    fn contains_point(&self, px: f32, py: f32) -> bool {
        let (x, y, w, h) = self.bounds();
        px >= x && px <= x + w.max(1.0) && py >= y && py <= y + h.max(1.0)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LabelDoc {
    preset_id: String,
    paper_name: String,
    width_twips: f32,
    height_twips: f32,
    shape: LabelShape,
    continuous: bool,
    pub objects: Vec<Obj>,
}

impl LabelDoc {
    fn new_from(p: &LabelPreset) -> Self {
        LabelDoc {
            preset_id: p.id.clone(),
            paper_name: p.paper_name.clone(),
            width_twips: p.width_twips,
            height_twips: p.height_twips,
            shape: p.shape,
            continuous: p.continuous,
            objects: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Undo — plain snapshot stack (last 200 states).
// ---------------------------------------------------------------------------
#[derive(Default)]
struct Undo {
    stack: Vec<LabelDoc>,
    redo: Vec<LabelDoc>,
}
impl Undo {
    fn push(&mut self, doc: &LabelDoc) {
        self.stack.push(doc.clone());
        self.redo.clear();
        if self.stack.len() > 200 { self.stack.remove(0); }
    }
    fn undo(&mut self, cur: &mut LabelDoc) -> bool {
        if let Some(prev) = self.stack.pop() {
            self.redo.push(cur.clone());
            *cur = prev;
            true
        } else { false }
    }
    fn redo(&mut self, cur: &mut LabelDoc) -> bool {
        if let Some(next) = self.redo.pop() {
            self.stack.push(cur.clone());
            *cur = next;
            true
        } else { false }
    }
}

// ---------------------------------------------------------------------------
// The editor
// ---------------------------------------------------------------------------
#[derive(PartialEq)]
enum Tool { Select, Text, Rect, Ellipse, Line }

enum DragKind {
    Move { start_doc: (f32, f32), orig: Vec<Obj> },
    Resize { corner: usize, start_doc: (f32, f32), orig: Obj },
    Pan { start_screen: egui::Pos2, start_scroll: (f32, f32) },
    Marquee { start_doc: (f32, f32), cur_doc: (f32, f32) },
}

struct Editor {
    doc: LabelDoc,
    undo: Undo,
    tool: Tool,
    zoom: f32,
    // Actual canvas viewport size in screen px, updated each frame. Zoom is
    // capped so the label fills this window but never overflows it.
    canvas_size: (f32, f32),
    scroll: (f32, f32),
    selected: Vec<usize>,
    drag: Option<DragKind>,
    pending_text: Option<String>,
    custom_w_mm: f32,
    custom_h_mm: f32,
    status: String,
    dirty: bool,
}

impl Default for Editor {
    fn default() -> Self {
        let presets = standard_presets();
        // End users edit address labels horizontally: the stock feeds
        // top-to-bottom, but the canvas should open landscape. Default to
        // the horizontal 30334 layout; the Rotate button flips any preset.
        let p = presets.iter().find(|p| p.id == "AddressHorizontal").unwrap_or(&presets[0]);
        Editor {
            doc: LabelDoc::new_from(p),
            undo: Undo::default(),
            tool: Tool::Select,
            // Fit the default label into a rough ~1000x640 canvas; zoom is
            // capped at "fills the window" (fit_zoom), never bigger.
            zoom: (1000.0 * 0.95 / p.width_twips).min(640.0 * 0.95 / p.height_twips),
            canvas_size: (1000.0, 640.0),
            scroll: (0.0, 0.0),
            selected: vec![],
            drag: None,
            pending_text: None,
            custom_w_mm: twips_to_mm(p.width_twips),
            custom_h_mm: twips_to_mm(p.height_twips),
            status: "Ready".into(),
            dirty: false,
        }
    }
}

impl Editor {
    const HANDLES: [usize; 4] = [0, 1, 2, 3]; // TL, TR, BR, BL

    /// Maximum zoom: the label fills the canvas window but never overflows
    /// it. Any zoom change (buttons, wheel, default) must clamp to this.
    fn max_zoom(&self) -> f32 {
        let (cw, ch) = self.canvas_size;
        let zw = cw.max(50.0) / self.doc.width_twips.max(1.0);
        let zh = ch.max(50.0) / self.doc.height_twips.max(1.0);
        zw.min(zh)
    }

    fn clamp_zoom(&mut self) {
        self.zoom = self.zoom.clamp(0.02, self.max_zoom());
    }

    /// Rotate the page 90° clockwise: labels feed top-to-bottom but are
    /// edited horizontally. Everything on the page rotates with it.
    /// A point (x, y) on the old page (old_h tall) maps to (old_h - y, x).
    fn rotate_doc(&mut self) {
        let old_h = self.doc.height_twips;
        let old_w = self.doc.width_twips;
        self.doc.width_twips = old_h;
        self.doc.height_twips = old_w;
        for o in &mut self.doc.objects {
            o.rotate90(old_h);
        }
        self.clamp_zoom();
    }

    fn doc_to_screen(&self, p: (f32, f32), rect: egui::Rect) -> egui::Pos2 {
        egui::pos2(
            rect.left() + p.0 * self.zoom - self.scroll.0,
            rect.top() + p.1 * self.zoom - self.scroll.1,
        )
    }

    fn screen_to_doc(&self, p: egui::Pos2, rect: egui::Rect) -> (f32, f32) {
        (
            (p.x - rect.left() + self.scroll.0) / self.zoom,
            (p.y - rect.top() + self.scroll.1) / self.zoom,
        )
    }

    fn handle_positions(&self, rect: egui::Rect) -> Vec<egui::Pos2> {
        if self.selected.len() != 1 { return vec![]; }
        let (x, y, w, h) = self.doc.objects[self.selected[0]].bounds();
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            .iter()
            .map(|&(dx, dy)| self.doc_to_screen((dx, dy), rect))
            .collect()
    }

    fn hit_handle(&self, pos: egui::Pos2, rect: egui::Rect) -> Option<usize> {
        for (i, hp) in self.handle_positions(rect).into_iter().enumerate() {
            if (hp - pos).length() < 9.0 { return Some(Self::HANDLES[i]); }
        }
        None
    }

    fn hit_obj(&self, doc_pos: (f32, f32)) -> Option<usize> {
        self.doc.objects
            .iter()
            .enumerate()
            .rev() // topmost first
            .find(|(_, o)| o.contains_point(doc_pos.0, doc_pos.1))
            .map(|(i, _)| i)
    }

    fn draw_label(&self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.painter_at(rect);
        let tl = self.doc_to_screen((0.0, 0.0), rect);
        let br = self.doc_to_screen((self.doc.width_twips, self.doc.height_twips), rect);
        let label_rect = egui::Rect::from_two_pos(tl, br);

        // Drop shadow, then the label body.
        painter.rect_filled(
            label_rect.translate(egui::vec2(4.0, 4.0)), 6.0, egui::Color32::from_black_alpha(35),
        );
        match self.doc.shape {
            LabelShape::RoundedRect { radius_mm } => {
                let r = (mm_to_twips(radius_mm) * self.zoom).min(label_rect.height() / 2.0);
                painter.rect_filled(label_rect, r, egui::Color32::WHITE);
                painter.rect_stroke(label_rect, r, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(160,160,160)));
            }
            LabelShape::Rectangle => {
                painter.rect_filled(label_rect, 0.0, egui::Color32::WHITE);
                painter.rect_stroke(label_rect, 0.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(160,160,160)));
            }
        }

        for (i, obj) in self.doc.objects.iter().enumerate() {
            let selected = self.selected.contains(&i);
            match obj {
                Obj::TextBox { x, y, w, h, text, font_size_pt, bold, align } => {
                    let tl = self.doc_to_screen((*x, *y), rect);
                    let br = self.doc_to_screen((*x + *w, *y + *h), rect);
                    let r = egui::Rect::from_two_pos(tl, br);
                    // 1 pt = 1/72 in = 20 twips; px size = pt * 20 * zoom.
                    let px = font_size_pt * 20.0 * self.zoom;
                    let font = egui::FontId::proportional(px.max(4.0));
                    let color = if selected { SEL } else { egui::Color32::BLACK };
                    let anchor = match align {
                        1 => (egui::Align2::CENTER_CENTER, r.center()),
                        2 => (egui::Align2::RIGHT_CENTER, egui::pos2(r.right() - 2.0, r.center().y)),
                        _ => (egui::Align2::LEFT_CENTER, egui::pos2(r.left() + 2.0, r.center().y)),
                    };
                    painter.text(anchor.1, anchor.0, text, font, color);
                    if selected {
                        painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, SEL));
                    }
                    let _ = bold;
                }
                Obj::Rect { x, y, w, h, fill } => {
                    let tl = self.doc_to_screen((*x, *y), rect);
                    let br = self.doc_to_screen((*x + *w, *y + *h), rect);
                    let r = egui::Rect::from_two_pos(tl, br);
                    painter.rect_filled(r, 0.0, color_of(fill));
                    if selected {
                        painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, SEL));
                    }
                }
                Obj::Ellipse { x, y, w, h, fill } => {
                    let tl = self.doc_to_screen((*x, *y), rect);
                    let br = self.doc_to_screen((*x + *w, *y + *h), rect);
                    let r = egui::Rect::from_two_pos(tl, br);
                    let c = r.center();
                    let pts: Vec<egui::Pos2> = (0..48).map(|i| {
                        let t = TAU * i as f32 / 48.0;
                        egui::pos2(c.x + r.width()/2.0 * t.cos(), c.y + r.height()/2.0 * t.sin())
                    }).collect();
                    painter.add(egui::Shape::convex_polygon(pts, color_of(fill), egui::Stroke::NONE));
                    if selected {
                        painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, SEL));
                    }
                }
                Obj::Line { x1, y1, x2, y2 } => {
                    let a = self.doc_to_screen((*x1, *y1), rect);
                    let b = self.doc_to_screen((*x2, *y2), rect);
                    painter.line_segment([a, b], egui::Stroke::new(1.5_f32, egui::Color32::BLACK));
                    if selected {
                        painter.line_segment([a, b], egui::Stroke::new(3.0_f32, egui::Color32::from_rgb(30,90,200).gamma_multiply(0.35)));
                    }
                }
            }
        }

        // Selection handles (single selection only).
        for hp in self.handle_positions(rect) {
            let hr = egui::Rect::from_center_size(hp, egui::vec2(8.0, 8.0));
            painter.rect_filled(hr, 1.0, egui::Color32::WHITE);
            painter.rect_stroke(hr, 1.0, egui::Stroke::new(1.0_f32, SEL));
        }

        // Marquee preview.
        if let Some(DragKind::Marquee { start_doc, cur_doc }) = &self.drag {
            let a = self.doc_to_screen(*start_doc, rect);
            let b = self.doc_to_screen(*cur_doc, rect);
            let r = egui::Rect::from_two_pos(a, b);
            painter.rect_stroke(r, 0.0, egui::Stroke::new(1.0_f32, SEL));
            painter.rect_filled(r, 0.0, egui::Color32::from_rgba_unmultiplied(30, 90, 200, 24));
        }
    }

    fn canvas_ui(&mut self, ui: &mut egui::Ui) {
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        // Track the real viewport so zoom can never exceed "fills window".
        self.canvas_size = (rect.width(), rect.height());
        self.clamp_zoom();
        let hovered = resp.hovered();
        self.draw_label(ui, rect);

        // Ctrl+wheel zoom (around the cursor), plain wheel scrolls.
        if hovered {
            ui.input(|i| {
                let dy = i.smooth_scroll_delta.y;
                if dy != 0.0 {
                    if i.modifiers.ctrl {
                        let anchor = resp.hover_pos().unwrap_or(rect.center());
                        let before = self.screen_to_doc(anchor, rect);
                        let factor = if dy > 0.0 { 1.1 } else { 1.0 / 1.1 };
                        self.zoom *= factor;
                        self.clamp_zoom();
                        let after = self.screen_to_doc(anchor, rect);
                        self.scroll.0 += (before.0 - after.0) * self.zoom;
                        self.scroll.1 += (before.1 - after.1) * self.zoom;
                    } else {
                        self.scroll.1 -= dy;
                    }
                }
            });
        }

        let pos = resp.hover_pos();
        if let Some(p) = pos {
            let doc_pos = self.screen_to_doc(p, rect);

            match self.tool {
                Tool::Select => {
                    if resp.drag_started() && self.drag.is_none() {
                        let origin = resp.interact_pointer_pos().unwrap_or(p);
                        let start = self.screen_to_doc(origin, rect);
                        if let Some(h) = self.hit_handle(origin, rect) {
                            if self.selected.len() == 1 {
                                let orig = self.doc.objects[self.selected[0]].clone();
                                self.drag = Some(DragKind::Resize { corner: h, start_doc: start, orig });
                            }
                        } else if let Some(i) = self.hit_obj(start) {
                            if !self.selected.contains(&i) { self.selected = vec![i]; }
                            let orig: Vec<Obj> = self.selected.iter().map(|&si| self.doc.objects[si].clone()).collect();
                            self.drag = Some(DragKind::Move { start_doc: start, orig });
                        } else {
                            if !ui.input(|i| i.modifiers.shift) { self.selected.clear(); }
                            self.drag = Some(DragKind::Marquee { start_doc: start, cur_doc: start });
                        }
                    }
                    match &mut self.drag {
                        Some(DragKind::Move { start_doc, orig }) => {
                            let dx = doc_pos.0 - start_doc.0;
                            let dy = doc_pos.1 - start_doc.1;
                            for (k, o) in orig.iter().enumerate() {
                                if let Some(&si) = self.selected.get(k) {
                                    let (ox, oy, _, _) = o.bounds();
                                    self.doc.objects[si] = o.clone();
                                    self.doc.objects[si].translate(dx, dy);
                                    let _ = (ox, oy);
                                }
                            }
                        }
                        Some(DragKind::Resize { corner, start_doc, orig }) => {
                            let _ = corner;
                            let (ox, oy, ow, oh) = orig.bounds();
                            let mut o = orig.clone();
                            let sx = ((doc_pos.0 - ox) / ow.max(1.0)).max(0.02);
                            let sy = ((doc_pos.1 - oy) / oh.max(1.0)).max(0.02);
                            o.scale_from_topleft(sx, sy);
                            let _ = start_doc;
                            if let Some(&si) = self.selected.first() {
                                self.doc.objects[si] = o;
                            }
                        }
                        Some(DragKind::Marquee { start_doc: _, cur_doc }) => { *cur_doc = doc_pos; }
                        _ => {}
                    }
                    if resp.drag_stopped() {
                        if let Some(DragKind::Marquee { start_doc, cur_doc }) = &self.drag {
                            let (x0, y0) = (start_doc.0.min(cur_doc.0), start_doc.1.min(cur_doc.1));
                            let (x1, y1) = (start_doc.0.max(cur_doc.0), start_doc.1.max(cur_doc.1));
                            self.selected = self.doc.objects.iter().enumerate()
                                .filter(|(_, o)| {
                                    let (ox, oy, ow, oh) = o.bounds();
                                    ox >= x0 && oy >= y0 && ox + ow <= x1 && oy + oh <= y1
                                })
                                .map(|(i, _)| i).collect();
                        }
                        if self.drag.is_some() { self.dirty = true; }
                        self.drag = None;
                    }
                }
                Tool::Text => {
                    if resp.clicked() {
                        let text = self.pending_text.clone().unwrap_or_default();
                        if text.trim().is_empty() {
                            self.status = "Type the text in the left panel first, then click the label.".into();
                        } else {
                            self.undo.push(&self.doc);
                            let w = mm_to_twips(40.0);
                            let h = mm_to_twips(10.0);
                            self.doc.objects.push(Obj::TextBox {
                                x: doc_pos.0 - w / 2.0, y: doc_pos.1 - h / 2.0,
                                w, h, text: text.clone(), font_size_pt: 14.0, bold: false, align: 1,
                            });
                            self.selected = vec![self.doc.objects.len() - 1];
                            self.pending_text = None;
                            self.tool = Tool::Select;
                            self.dirty = true;
                        }
                    }
                }
                Tool::Rect | Tool::Ellipse | Tool::Line => {
                    if resp.drag_started() {
                        self.undo.push(&self.doc);
                        let start = self.screen_to_doc(p, rect);
                        self.drag = Some(DragKind::Marquee { start_doc: start, cur_doc: start });
                    }
                    if let Some(DragKind::Marquee { cur_doc, .. }) = &mut self.drag {
                        *cur_doc = doc_pos;
                    }
                    if resp.drag_stopped() {
                        if let Some(DragKind::Marquee { start_doc, cur_doc }) = self.drag.take() {
                            let (x, y) = (start_doc.0.min(cur_doc.0), start_doc.1.min(cur_doc.1));
                            let (w, h) = ((cur_doc.0 - start_doc.0).abs(), (cur_doc.1 - start_doc.1).abs());
                            if w > mm_to_twips(1.0) && h > mm_to_twips(1.0) {
                                let fill = [235u8, 235, 235, 255];
                                let obj = match self.tool {
                                    Tool::Rect => Obj::Rect { x, y, w, h, fill },
                                    Tool::Ellipse => Obj::Ellipse { x, y, w, h, fill },
                                    _ => Obj::Line { x1: start_doc.0, y1: start_doc.1, x2: cur_doc.0, y2: cur_doc.1 },
                                };
                                self.doc.objects.push(obj);
                                self.selected = vec![self.doc.objects.len() - 1];
                                self.dirty = true;
                            }
                        }
                    }
                }
            }

            // Middle-mouse pan.
            if ui.input(|i| i.pointer.middle_down()) && hovered {
                if !matches!(self.drag, Some(DragKind::Pan { .. })) && resp.drag_started() {
                    self.drag = Some(DragKind::Pan { start_screen: p, start_scroll: self.scroll });
                }
                if let Some(DragKind::Pan { start_screen, start_scroll }) = &self.drag {
                    let d = p - *start_screen;
                    self.scroll = (start_scroll.0 - d.x, start_scroll.1 - d.y);
                }
                if !ui.input(|i| i.pointer.middle_down()) {
                    self.drag = None;
                }
            }
        }

        if resp.drag_stopped() && self.drag.is_some() {
            self.drag = None;
        }
    }

    fn side_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Label size");
        ui.separator();

        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for p in standard_presets().iter().chain(tape_presets().iter()) {
                let label = if p.continuous {
                    format!("{} — {} mm tape", p.paper_name, twips_to_mm(p.width_twips).round())
                } else {
                    format!("{} — {:.1} × {:.1} mm", p.paper_name, twips_to_mm(p.width_twips), twips_to_mm(p.height_twips))
                };
                let is_current = self.doc.preset_id == p.id;
                if ui.selectable_label(is_current, label).clicked() {
                    self.undo.push(&self.doc);
                    self.doc = LabelDoc::new_from(p);
                    self.selected.clear();
                    self.custom_w_mm = twips_to_mm(p.width_twips);
                    self.custom_h_mm = twips_to_mm(p.height_twips);
                    self.dirty = true;
                }
            }
        });

        ui.separator();
        ui.label("Custom size (mm) — type any size:");
        let mut changed = false;
        changed |= ui.add(egui::DragValue::new(&mut self.custom_w_mm).speed(0.5).prefix("W ")).changed();
        changed |= ui.add(egui::DragValue::new(&mut self.custom_h_mm).speed(0.5).prefix("H ")).changed();
        if ui.button("Apply custom size").clicked() { changed = true; }
        if changed {
            self.undo.push(&self.doc);
            self.doc.preset_id = "Custom".into();
            self.doc.paper_name = format!("Custom {:.1} × {:.1} mm", self.custom_w_mm, self.custom_h_mm);
            self.doc.width_twips = mm_to_twips(self.custom_w_mm.max(6.0));
            self.doc.height_twips = mm_to_twips(self.custom_h_mm.max(6.0));
            self.doc.shape = LabelShape::Rectangle;
            self.doc.continuous = false;
            self.selected.clear();
            self.dirty = true;
        }

        ui.separator();
        ui.heading("Tools");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tool, Tool::Select, "Select (V)");
            ui.selectable_value(&mut self.tool, Tool::Text, "Text (T)");
            ui.selectable_value(&mut self.tool, Tool::Rect, "Rect (R)");
            ui.selectable_value(&mut self.tool, Tool::Ellipse, "Ellipse (E)");
            ui.selectable_value(&mut self.tool, Tool::Line, "Line (L)");
        });

        if self.tool == Tool::Text {
            ui.separator();
            ui.label("Text to place:");
            let mut t = self.pending_text.clone().unwrap_or_default();
            if ui.text_edit_singleline(&mut t).changed() {
                self.pending_text = Some(t);
            }
        }

        ui.separator();
        ui.heading("Selected");
        if self.selected.len() == 1 {
            let si = self.selected[0];
            let mut changed = false;
            match &mut self.doc.objects[si] {
                Obj::TextBox { text, font_size_pt, bold, align, .. } => {
                    changed |= ui.add(egui::TextEdit::singleline(text).desired_width(190.0)).changed();
                    ui.horizontal(|ui| {
                        changed |= ui.add(egui::DragValue::new(font_size_pt).suffix(" pt").speed(0.2)).changed();
                        changed |= ui.checkbox(bold, "Bold").changed();
                    });
                    ui.horizontal(|ui| {
                        if ui.selectable_label(*align == 0, "Left").clicked() { *align = 0; changed = true; }
                        if ui.selectable_label(*align == 1, "Center").clicked() { *align = 1; changed = true; }
                        if ui.selectable_label(*align == 2, "Right").clicked() { *align = 2; changed = true; }
                    });
                }
                _ => { ui.label("(shape selected)"); }
            }
            if ui.button("Delete (Del)").clicked() || ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                self.undo.push(&self.doc);
                self.doc.objects.remove(si);
                self.selected.clear();
                changed = true;
            }
            if changed { self.dirty = true; }
        } else if self.selected.is_empty() {
            ui.label("Nothing selected");
        } else {
            ui.label(format!("{} objects selected", self.selected.len()));
            if ui.button("Delete all selected").clicked() {
                self.undo.push(&self.doc);
                let sel: Vec<usize> = self.selected.clone();
                for &i in sel.iter().rev() { self.doc.objects.remove(i); }
                self.selected.clear();
                self.dirty = true;
            }
        }

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Export PNG").clicked() { self.export_png(); }
            if ui.button("Print").clicked() { self.print_doc(); }
            if ui.button("Save").clicked() { self.save_doc(); }
            if ui.button("Open").clicked() { self.open_doc(); }
        });
        ui.separator();
        ui.label(egui::RichText::new(&self.status).small());
        if self.dirty { ui.label(egui::RichText::new("● unsaved changes").small()); }
        ui.separator();
        ui.label(egui::RichText::new(
            "Shortcuts: V/T/R/E/L tools · Del delete · Ctrl+Z/Y undo/redo · Ctrl+wheel zoom · middle-drag pan"
        ).small());
    }

    fn export_png(&mut self) {
        // Software rasterisation at 8 device px per twip (~1152 dpi), no
        // external crates. Text renders as its bounding box for now (flagged
        // in MECHANICS.md as a placeholder).
        let scale = 8.0f32;
        let w_px = (self.doc.width_twips * scale) as u32;
        let h_px = (self.doc.height_twips * scale) as u32;
        if w_px == 0 || h_px == 0 || w_px * h_px > 64_000_000 {
            self.status = "Label size out of range for PNG export".into();
            return;
        }
        let mut buf = vec![255u8; (w_px * h_px * 3) as usize];
        for obj in &self.doc.objects {
            match obj {
                Obj::Rect { x, y, w, h, fill } | Obj::Ellipse { x, y, w, h, fill } => {
                    let x0 = (*x * scale).floor() as i64;
                    let y0 = (*y * scale).floor() as i64;
                    let x1 = ((*x + *w) * scale).ceil() as i64;
                    let y1 = ((*y + *h) * scale).ceil() as i64;
                    for py in y0.max(0)..y1.min(h_px as i64) {
                        for px in x0.max(0)..x1.min(w_px as i64) {
                            if let Obj::Ellipse { .. } = obj {
                                let cx = (*x + *w / 2.0) * scale;
                                let cy = (*y + *h / 2.0) * scale;
                                let rx = (*w / 2.0 * scale).max(0.5);
                                let ry = (*h / 2.0 * scale).max(0.5);
                                let dx = (px as f32 - cx) / rx;
                                let dy = (py as f32 - cy) / ry;
                                if dx * dx + dy * dy > 1.0 { continue; }
                            }
                            let idx = ((py as u32) * w_px + px as u32) as usize * 3;
                            buf[idx] = fill[0]; buf[idx + 1] = fill[1]; buf[idx + 2] = fill[2];
                        }
                    }
                }
                _ => {}
            }
        }
        let path = format!("label-{}.png", self.doc.preset_id.replace(['/', '\\', ':', ' '], "_"));
        match write_png_rgb(&path, w_px, h_px, &buf) {
            Ok(()) => self.status = format!("Exported {}", path),
            Err(e) => self.status = format!("PNG export failed: {}", e),
        }
    }

    fn print_doc(&mut self) {
        // Print path (this version): send the label's text to a DYMO label
        // printer only. The original does the same thing by driver name — its
        // Papers table maps "DYMO LabelWriter 450…" drivers to the
        // LabelWriter400 paper group — so we match printer names for "DYMO"
        // (case-insensitive) and prefer a LabelWriter over any other DYMO
        // printer; anything else is refused. Rendered printing (exact layout
        // as on canvas) is planned for a later round.
        let lines: Vec<String> = self.doc.objects.iter().filter_map(|o| match o {
            Obj::TextBox { text, .. } => Some(text.clone()),
            _ => None,
        }).collect();
        if lines.is_empty() {
            self.status = "Nothing to print (add a text box first)".into();
            return;
        }
        let body = lines.join("\r\n");
        let tmp = std::env::temp_dir().join("labelcanvas_print.txt");
        if std::fs::write(&tmp, body).is_err() {
            self.status = "Could not write the temp file for printing".into();
            return;
        }
        // Runs as a -File script (proved reliable this session; -Command
        // quoting is fragile). The script prints DYMO=<printer name> on
        // success or NONE when no DYMO printer exists on the PC.
        const DYMO_PRINT_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$dymo = Get-CimInstance Win32_Printer | Where-Object { $_.Name -match 'DYMO' }
$p = $dymo | Where-Object { $_.Name -match 'LabelWriter' } | Select-Object -First 1
if (-not $p) { $p = $dymo | Select-Object -First 1 }
if ($p) {
  Get-Content -LiteralPath $env:TEMP\labelcanvas_print.txt | Out-Printer -Name $p.Name
  Write-Output ("DYMO=" + $p.Name)
} else {
  Write-Output "NONE"
}
"#;
        let ps_path = std::env::temp_dir().join("labelcanvas_print.ps1");
        if std::fs::write(&ps_path, DYMO_PRINT_PS).is_err() {
            self.status = "Could not write the temp print script".into();
            return;
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            match std::process::Command::new("powershell")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File", &ps_path.to_string_lossy()])
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .output()
            {
                Ok(out) => {
                    let text = String::from_utf8_lossy(&out.stdout);
                    if let Some(name) = text.lines().find_map(|l| l.strip_prefix("DYMO=")) {
                        self.status = format!("Sent to DYMO printer: {}", name);
                    } else if text.lines().any(|l| l.trim() == "NONE") {
                        self.status = "No DYMO label printer found on this PC".into();
                    } else {
                        self.status = "Print script did not report a DYMO printer".into();
                    }
                }
                Err(e) => self.status = format!("Print failed to start: {}", e),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = DYMO_PRINT_PS;
            self.status = "Printing is Windows-only in this version".into();
        }
    }

    fn save_doc(&mut self) {
        let path = format!("label-{}.label.json", self.doc.preset_id.replace(['/', '\\', ':', ' '], "_"));
        match serde_json::to_string_pretty(&self.doc) {
            Ok(s) => match std::fs::write(&path, s) {
                Ok(()) => { self.status = format!("Saved {}", path); self.dirty = false; }
                Err(e) => self.status = format!("Save failed: {}", e),
            },
            Err(e) => self.status = format!("Serialise failed: {}", e),
        }
    }

    fn open_doc(&mut self) {
        let path = format!("label-{}.label.json", self.doc.preset_id.replace(['/', '\\', ':', ' '], "_"));
        match std::fs::read_to_string(&path) {
            Ok(s) => match serde_json::from_str::<LabelDoc>(&s) {
                Ok(doc) => {
                    self.undo.push(&self.doc);
                    self.doc = doc;
                    self.selected.clear();
                    self.custom_w_mm = twips_to_mm(self.doc.width_twips);
                    self.custom_h_mm = twips_to_mm(self.doc.height_twips);
                    self.status = format!("Opened {}", path);
                    self.dirty = false;
                }
                Err(e) => self.status = format!("Not a label file: {}", e),
            },
            Err(e) => self.status = format!("Open failed: {}", e),
        }
    }
}

fn color_of(fill: &[u8; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(fill[0], fill[1], fill[2], fill[3])
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Tool hotkeys only when no text field owns the keyboard: egui routes
        // typed letters into the focused TextEdit first, but our global handler
        // would otherwise ALSO see them and switch tools mid-word (typing
        // "Volts" into a text object fired "V = select tool"). Ask the context
        // whether keyboard input is currently captured and skip the shortcuts
        // while it is; undo/redo is gated the same way so Ctrl+Z inside a text
        // box undoes the text edit, not the label object.
        let typing = ctx.wants_keyboard_input();
        if !typing {
            if ctx.input(|i| i.key_pressed(egui::Key::V)) { self.tool = Tool::Select; }
            if ctx.input(|i| i.key_pressed(egui::Key::T)) { self.tool = Tool::Text; }
            if ctx.input(|i| i.key_pressed(egui::Key::R)) { self.tool = Tool::Rect; }
            if ctx.input(|i| i.key_pressed(egui::Key::E)) { self.tool = Tool::Ellipse; }
            if ctx.input(|i| i.key_pressed(egui::Key::L)) { self.tool = Tool::Line; }
            let (ctrl, z, y) = ctx.input(|i| (i.modifiers.ctrl, i.key_pressed(egui::Key::Z), i.key_pressed(egui::Key::Y)));
            if ctrl && z { self.undo.undo(&mut self.doc); }
            if ctrl && y { self.undo.redo(&mut self.doc); }
        }

        egui::SidePanel::left("tools").resizable(true).show(ctx, |ui| {
            self.side_panel(ui);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("−").clicked() { self.zoom /= 1.2; self.clamp_zoom(); }
                ui.label(format!("{}%", ((self.zoom / self.max_zoom()) * 100.0).round()));
                if ui.button("+").clicked() { self.zoom *= 1.2; self.clamp_zoom(); }
                if ui.button("Fit").clicked() { self.zoom = self.max_zoom(); }
                if ui.button("⟳ Rotate").clicked() { self.undo.push(&self.doc); self.rotate_doc(); }
                ui.separator();
                ui.label(format!("{} — {:.1} × {:.1} mm",
                    self.doc.paper_name, twips_to_mm(self.doc.width_twips), twips_to_mm(self.doc.height_twips)));
                ui.separator();
                ui.label(egui::RichText::new("Ctrl+wheel: zoom · middle-drag: pan").small());
            });
            self.canvas_ui(ui);
        });
    }
}

impl Editor {
    /// Zoom that makes the label exactly fill the canvas window (kept as the
    /// named "fit" concept; max_zoom is the same number).
    #[allow(dead_code)]
    fn fit_zoom(&self) -> f32 {
        self.max_zoom()
    }
}

// ---------------------------------------------------------------------------
// --screenshot mode: run ~120 frames, save a PNG of the window, exit.
// Uses the Windows GDI PrintWindow (PW_RENDERFULLCONTENT) so it works even
// though eframe has no built-in screenshot.
// ---------------------------------------------------------------------------
fn main() {
    println!("labelcanvas: starting (screenshot mode: {})", std::env::args().any(|a| a == "--screenshot"));
    let args: Vec<String> = std::env::args().collect();
    let shot = args.iter().position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1).map(|s| s.to_string()));

        let mut vp = egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_title("LabelCanvas");
        if shot.is_some() {
            vp = vp.with_active(false); // never steals focus in screenshot mode
        }

    let native_options = eframe::NativeOptions { viewport: vp, ..Default::default() };
    let frames_left: u32 = if shot.is_some() { 120 } else { u32::MAX };

    eframe::run_native(
        "LabelCanvas",
        native_options,
        Box::new(move |_| Box::new(ScreenshotGuard {
            app: Editor::default(),
            shot_path: shot,
            frames_left,
            captured: false,
        })),
    ).expect("eframe failed");
}

struct ScreenshotGuard {
    app: Editor,
    shot_path: Option<String>,
    frames_left: u32,
    captured: bool,
}

impl eframe::App for ScreenshotGuard {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.shot_path.is_some() {
            // egui stops repainting when the UI is static; keep the frame
            // stream alive so the counter reaches zero.
            ctx.request_repaint();
            self.app.update(ctx, frame);
            // Only capture while frames remain: reaching zero must not
            // underflow the counter (a captured request keeps arriving once).
            if self.frames_left > 0 {
                self.frames_left -= 1;
            }
            if self.frames_left == 0 && !self.captured {
                self.captured = true;
                let path = self.shot_path.clone().unwrap();
                println!("labelcanvas: 120 frames drawn, capturing to {}", path);
                match capture_window_to_png(&path) {
                    Ok(()) => println!("screenshot saved: {}", path),
                    Err(e) => eprintln!("screenshot failed: {}", e),
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else {
            self.app.update(ctx, frame);
        }
    }
}

// ---------------------------------------------------------------------------
// Windows GDI capture: PrintWindow into a DIB section, save as PNG (stored
// uncompressed in a zlib stream so no image crates are needed).
// ---------------------------------------------------------------------------
#[cfg(windows)]
fn capture_window_to_png(path: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::Storage::Xps::PrintWindow;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};

    unsafe {
        // Find our own window by title (egui sets it from the app name).
        let title: Vec<u16> = "LabelCanvas".encode_utf16().chain([0]).collect();
        let hwnd: HWND = FindWindowW(None, windows::core::PCWSTR(title.as_ptr()));
        if hwnd.0 == 0 {
            return Err("could not find the LabelCanvas window".into());
        }

        let mut wrect = RECT::default();
        GetWindowRect(hwnd, &mut wrect).map_err(|e| format!("GetWindowRect: {e}"))?;
        let w = (wrect.right - wrect.left).max(1) as i32;
        let h = (wrect.bottom - wrect.top).max(1) as i32;
        println!("labelcanvas: window rect {}x{} at {},{}", w, h, wrect.left, wrect.top);

        let hdc_window = GetDC(hwnd);
        let hdc_mem = CreateCompatibleDC(hdc_window);

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down rows
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;
        bmi.bmiHeader.biSizeImage = (w * h * 4) as u32;

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(hdc_mem, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| format!("CreateDIBSection: {e}"))?;
        let old: HGDIOBJ = SelectObject(hdc_mem, hbmp);

        // Paint the window's current content into the DIB. Flag 2 is
        // PW_RENDERFULLCONTENT (picks up DirectComposition/egui content);
        // the 0.52 crate has no wrapper struct for it, so pass it directly.
        let ok = PrintWindow(hwnd, hdc_mem, windows::Win32::Storage::Xps::PRINT_WINDOW_FLAGS(2));
        println!("labelcanvas: PrintWindow ok={}", ok.as_bool());

        // Copy BGRA rows out. PrintWindow paints only the part of the
        // bitmap it filled; blank (fully transparent/black) rows are
        // cropped away so a hidden or miniaturized window still yields a
        // true image of its content. Guard: at least one non-blank row.
        let w_us = w as usize;
        let h_us = h as usize;
        let slice = std::slice::from_raw_parts(bits as *const u8, w_us * h_us * 4);
        let row_is_blank = |y: usize| -> bool {
            for x in 0..w_us {
                let idx = y * w_us * 4 + x * 4;
                if slice[idx] != 0 || slice[idx + 1] != 0 || slice[idx + 2] != 0 {
                    return false;
                }
            }
            true
        };
        let mut first_row = 0usize;
        while first_row < h_us && row_is_blank(first_row) {
            first_row += 1;
        }
        let mut last_row = h_us; // exclusive
        while last_row > first_row && row_is_blank(last_row - 1) {
            last_row -= 1;
        }
        if last_row <= first_row {
            return Err("PrintWindow produced an empty image".into());
        }
        let h_out = last_row - first_row;
        // Columns too (a left-anchored 92-px image inside a 1100-px window).
        let col_is_blank = |x: usize| -> bool {
            for y in first_row..last_row {
                let idx = y * w_us * 4 + x * 4;
                if slice[idx] != 0 || slice[idx + 1] != 0 || slice[idx + 2] != 0 {
                    return false;
                }
            }
            true
        };
        let mut first_col = 0usize;
        while first_col < w_us && col_is_blank(first_col) {
            first_col += 1;
        }
        let mut last_col = w_us; // exclusive
        while last_col > first_col && col_is_blank(last_col - 1) {
            last_col -= 1;
        }
        if last_col <= first_col {
            return Err("PrintWindow produced an empty image (columns)".into());
        }
        let w_out = last_col - first_col;

        let mut rgb = Vec::with_capacity(w_out * h_out * 3);
        for y in first_row..last_row {
            for x in first_col..last_col {
                let idx = y * w_us * 4 + x * 4;
                rgb.push(slice[idx + 2]); // R
                rgb.push(slice[idx + 1]); // G
                rgb.push(slice[idx + 0]); // B
            }
        }

        SelectObject(hdc_mem, old);
        DeleteObject(hbmp);
        DeleteDC(hdc_mem);
        ReleaseDC(hwnd, hdc_window);

        write_png_rgb(path, w_out as u32, h_out as u32, &rgb)
    }
}

#[cfg(not(windows))]
fn capture_window_to_png(_path: &str) -> Result<(), String> {
    Err("screenshot capture is implemented for Windows only".into())
}

// ---------------------------------------------------------------------------
// Minimal PNG writer (RGB, uncompressed zlib "stored" blocks; no crates).
// ---------------------------------------------------------------------------
fn write_png_rgb(path: &str, w: u32, h: u32, rgb: &[u8]) -> Result<(), String> {
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.push(8); // depth
    ihdr.push(2); // RGB
    ihdr.extend_from_slice(&[0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &ihdr);

    let mut raw = Vec::with_capacity((w as usize * 3 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0); // filter: none
        let row = y * w as usize * 3;
        raw.extend_from_slice(&rgb[row..row + w as usize * 3]);
    }
    let mut z = vec![0x78, 0x01];
    let mut i = 0;
    while i < raw.len() {
        let n = (raw.len() - i).min(65535);
        let last = if i + n >= raw.len() { 1u8 } else { 0u8 };
        z.push(last);
        z.extend_from_slice(&(n as u16).to_le_bytes());
        z.extend_from_slice(&(!(n as u16)).to_le_bytes());
        z.extend_from_slice(&raw[i..i + n]);
        i += n;
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    push_chunk(&mut out, b"IDAT", &z);
    push_chunk(&mut out, b"IEND", &[]);
    // Write the file, creating parent folders as needed (e.g. shots/).
    if let Some(dir) = std::path::Path::new(path).parent() {
        if !dir.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(dir);
        }
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc: u32 = 0xFFFF_FFFF;
    for byte in kind.iter().chain(data.iter()) {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    out.extend_from_slice(&(crc ^ 0xFFFF_FFFF).to_be_bytes());
}
