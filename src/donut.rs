//! Donut chart: a DrawingArea drawn with cairo, with hit-testing, tooltips and hover/selection animation.
//! Geometry uses a fixed coordinate space (-220..220, ring radii 128..200), scaled to the widget.

use crate::fmt::Rgb;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib, pango};
use std::cell::RefCell;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;

const R0: f64 = 128.0;
const R1: f64 = 200.0;
const VIEW: f64 = 440.0;

pub struct DonutSlice {
    pub v: f64,
    pub col: Rgb,
    pub tip: String, // Pango markup
}

#[derive(Default)]
struct Inner {
    slices: Vec<DonutSlice>,
    angles: Vec<(f64, f64)>,
    sel: Option<usize>,
    hover: Option<usize>,
    scale: Vec<f64>, // animated
    alpha: Vec<f64>, // animated
    center: [String; 4], // label, amount, percent, hint
    center_active: bool,
    ticking: bool,
    last_frame: i64,
    on_slice: Option<Rc<dyn Fn(usize)>>,
    on_center: Option<Rc<dyn Fn()>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Nothing,
    Center,
    Slice(usize),
}

impl Inner {
    fn target(&self, i: usize) -> (f64, f64) {
        let scale = if self.sel == Some(i) { 1.05 } else if self.hover == Some(i) { 1.025 } else { 1.0 };
        let alpha = if self.sel.is_some_and(|s| s != i) { 0.35 } else { 1.0 };
        (scale, alpha)
    }
}

#[derive(Clone)]
pub struct Donut {
    pub area: gtk::DrawingArea,
    inner: Rc<RefCell<Inner>>,
}

impl Donut {
    pub fn new() -> Self {
        let area = gtk::DrawingArea::builder().content_width(360).content_height(360)
            .halign(gtk::Align::Center).valign(gtk::Align::Center).has_tooltip(true).build();
        let d = Donut { area, inner: Rc::default() };

        let inner = d.inner.clone();
        d.area.set_draw_func(move |w, cr, width, height| draw(&inner.borrow(), w, cr, width, height));

        let motion = gtk::EventControllerMotion::new();
        let this = d.clone();
        motion.connect_motion(move |_, x, y| this.hover(this.hit(x, y)));
        let this = d.clone();
        motion.connect_leave(move |_| this.hover(Hit::Nothing));
        d.area.add_controller(motion);

        let click = gtk::GestureClick::new();
        let this = d.clone();
        click.connect_released(move |_, _, x, y| {
            let hit = this.hit(x, y);
            let (on_slice, on_center) = {
                let i = this.inner.borrow();
                (i.on_slice.clone(), i.on_center.clone())
            };
            match hit {
                Hit::Slice(i) => if let Some(f) = on_slice { f(i) },
                Hit::Center => if let Some(f) = on_center { f() },
                Hit::Nothing => {}
            }
        });
        d.area.add_controller(click);

        let this = d.clone();
        d.area.connect_query_tooltip(move |_, x, y, _, tip| match this.hit(x as f64, y as f64) {
            Hit::Slice(i) => {
                tip.set_markup(Some(&this.inner.borrow().slices[i].tip));
                true
            }
            _ => false,
        });
        d
    }

    pub fn connect_slice(&self, f: impl Fn(usize) + 'static) {
        self.inner.borrow_mut().on_slice = Some(Rc::new(f));
    }

    pub fn connect_center(&self, f: impl Fn() + 'static) {
        self.inner.borrow_mut().on_center = Some(Rc::new(f));
    }

    pub fn set(&self, slices: Vec<DonutSlice>, sel: Option<usize>, center: [String; 4], center_active: bool) {
        let mut i = self.inner.borrow_mut();
        let sum: f64 = slices.iter().map(|s| s.v).sum();
        let mut a0 = 0.0;
        i.angles = slices.iter().map(|s| {
            let a1 = a0 + s.v / sum * TAU;
            let r = (a0, a1);
            a0 = a1;
            r
        }).collect();
        // keep running animations if only the selection changed; otherwise start from the target state
        let same = i.slices.len() == slices.len();
        i.slices = slices;
        i.sel = sel;
        if !same {
            i.hover = None;
            let (scale, alpha) = (0..i.slices.len()).map(|k| i.target(k)).unzip();
            (i.scale, i.alpha) = (scale, alpha);
        }
        i.center = center;
        i.center_active = center_active;
        drop(i);
        self.animate();
        self.area.queue_draw();
    }

    fn hit(&self, x: f64, y: f64) -> Hit {
        let i = self.inner.borrow();
        let (w, h) = (self.area.width() as f64, self.area.height() as f64);
        let k = w.min(h) / VIEW;
        let (dx, dy) = ((x - w / 2.0) / k, (y - h / 2.0) / k);
        let r = dx.hypot(dy);
        if r <= R0 - 6.0 {
            return if i.center_active { Hit::Center } else { Hit::Nothing };
        }
        if !(R0..=R1 * 1.05).contains(&r) {
            return Hit::Nothing;
        }
        let a = dx.atan2(-dy).rem_euclid(TAU);
        i.angles.iter().position(|&(a0, a1)| a >= a0 && a < a1).map_or(Hit::Nothing, Hit::Slice)
    }

    fn hover(&self, hit: Hit) {
        let hover = if let Hit::Slice(i) = hit { Some(i) } else { None };
        self.area.set_cursor_from_name((hit != Hit::Nothing).then_some("pointer"));
        let changed = {
            let mut i = self.inner.borrow_mut();
            std::mem::replace(&mut i.hover, hover) != hover
        };
        if changed {
            self.animate();
        }
    }

    /// Ease scale/alpha of every slice towards its target on each frame (~180 ms).
    fn animate(&self) {
        let mut i = self.inner.borrow_mut();
        if i.ticking {
            return;
        }
        i.ticking = true;
        i.last_frame = 0;
        let inner = self.inner.clone();
        self.area.add_tick_callback(move |w, clock| {
            let mut i = inner.borrow_mut();
            let now = clock.frame_time();
            let dt = if i.last_frame == 0 { 0.016 } else { (now - i.last_frame) as f64 / 1e6 };
            i.last_frame = now;
            let f = 1.0 - (-dt / 0.045).exp();
            let mut done = true;
            for k in 0..i.slices.len() {
                let (ts, ta) = i.target(k);
                let (s, a) = (i.scale[k], i.alpha[k]);
                if (ts - s).abs() + (ta - a).abs() < 1e-3 {
                    (i.scale[k], i.alpha[k]) = (ts, ta);
                } else {
                    (i.scale[k], i.alpha[k]) = (s + (ts - s) * f, a + (ta - a) * f);
                    done = false;
                }
            }
            w.queue_draw();
            if done {
                i.ticking = false;
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }
}

fn draw(i: &Inner, w: &gtk::DrawingArea, cr: &cairo::Context, width: i32, height: i32) {
    let k = width.min(height) as f64 / VIEW;
    cr.translate(width as f64 / 2.0, height as f64 / 2.0);
    cr.scale(k, k);

    // slices; the gaps between them are erased (CLEAR) so the card background shows through
    cr.push_group();
    for (n, (s, &(a0, a1))) in i.slices.iter().zip(&i.angles).enumerate() {
        let sc = i.scale[n];
        let (r, g, b) = s.col.rgb_f();
        cr.set_source_rgba(r, g, b, i.alpha[n]);
        cr.new_path();
        if a1 - a0 >= TAU - 1e-6 {
            cr.arc(0.0, 0.0, R1 * sc, 0.0, TAU);
            cr.new_sub_path();
            cr.arc_negative(0.0, 0.0, R0 * sc, TAU, 0.0);
            let _ = cr.fill();
            continue;
        }
        cr.arc(0.0, 0.0, R1 * sc, a0 - PI / 2.0, a1 - PI / 2.0);
        cr.arc_negative(0.0, 0.0, R0 * sc, a1 - PI / 2.0, a0 - PI / 2.0);
        cr.close_path();
        let _ = cr.fill_preserve();
        cr.set_operator(cairo::Operator::Clear);
        cr.set_line_width(2.5);
        let _ = cr.stroke();
        cr.set_operator(cairo::Operator::Over);
    }
    let _ = cr.pop_group_to_source();
    let _ = cr.paint();

    // centre text
    let fg = w.color();
    let muted = fg.with_alpha(fg.alpha() * 0.6);
    let sm = adw::StyleManager::default();
    let accent = sm.accent_color().to_standalone_rgba(sm.is_dark());
    let [label, amount, pct, hint] = &i.center;
    text(cr, w, label, 13.0, false, &muted, -22.0);
    text(cr, w, amount, 26.0, true, &fg, 12.0);
    text(cr, w, pct, 13.0, false, &muted, 36.0);
    text(cr, w, hint, 12.0, false, &accent, 66.0);
}

/// Horizontally centred text with its baseline at `y`.
fn text(cr: &cairo::Context, w: &gtk::DrawingArea, s: &str, px: f64, bold: bool, c: &gdk::RGBA, y: f64) {
    if s.is_empty() {
        return;
    }
    let layout = w.create_pango_layout(Some(s));
    pangocairo::functions::update_layout(cr, &layout);
    let mut font = layout.context().font_description().unwrap_or_default();
    font.set_absolute_size(px * pango::SCALE as f64);
    if bold {
        font.set_weight(pango::Weight::Bold);
    }
    layout.set_font_description(Some(&font));
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrFontFeatures::new("tnum"));
    layout.set_attributes(Some(&attrs));
    let (lw, _) = layout.pixel_size();
    let baseline = layout.baseline() as f64 / pango::SCALE as f64;
    cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
    cr.move_to(-lw as f64 / 2.0, y - baseline);
    pangocairo::functions::show_layout(cr, &layout);
}
