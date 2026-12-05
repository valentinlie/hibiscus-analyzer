//! Monthly bar chart: income and expenses side by side per month (cairo DrawingArea with hover and tooltips).

use crate::fmt::{self, Rgb};
use crate::report::Month;
use crate::window::rounded;
use chrono::NaiveDate;
use gtk::prelude::*;
use gtk::{cairo, gdk, pango};
use std::cell::RefCell;
use std::rc::Rc;

pub const INCOME: Rgb = Rgb(0x2e, 0xc2, 0x7e);
pub const EXPENSE: Rgb = Rgb(0xe0, 0x1b, 0x24);

#[derive(Default)]
struct Inner {
    months: Vec<Month>,
    hover: Option<usize>,
    plot: (f64, f64), // x of the first slot, slot width (set by draw, used for hit-testing)
    on_month: Option<Rc<dyn Fn(NaiveDate)>>,
}

#[derive(Clone)]
pub struct Bars {
    pub area: gtk::DrawingArea,
    inner: Rc<RefCell<Inner>>,
}

impl Bars {
    pub fn new() -> Self {
        let area = gtk::DrawingArea::builder().content_height(360).hexpand(true).vexpand(true).has_tooltip(true).build();
        let b = Bars { area, inner: Rc::default() };

        let inner = b.inner.clone();
        b.area.set_draw_func(move |w, cr, width, height| draw(&mut inner.borrow_mut(), w, cr, width as f64, height as f64));

        let motion = gtk::EventControllerMotion::new();
        let this = b.clone();
        motion.connect_motion(move |_, x, _| this.hover(this.hit(x)));
        let this = b.clone();
        motion.connect_leave(move |_| this.hover(None));
        b.area.add_controller(motion);

        let click = gtk::GestureClick::new();
        let this = b.clone();
        click.connect_released(move |_, _, x, _| {
            let Some(k) = this.hit(x) else { return };
            let (start, f) = {
                let i = this.inner.borrow();
                (i.months[k].start, i.on_month.clone())
            };
            if let Some(f) = f {
                f(start);
            }
        });
        b.area.add_controller(click);

        let this = b.clone();
        b.area.connect_query_tooltip(move |_, x, _, _, tip| {
            let Some(i) = this.hit(x as f64) else { return false };
            let m = &this.inner.borrow().months[i];
            tip.set_markup(Some(&format!(
                "<b>{}</b>\nEinnahmen: {}\nAusgaben: {}\nSaldo: {}\n<span alpha=\"70%\">Klicken für die Ausgabenübersicht</span>",
                fmt::month(m.start), fmt::eur(m.inc), fmt::eur(m.out), fmt::eur(m.inc - m.out)
            )));
            true
        });
        b
    }

    /// Called with the first day of the clicked month.
    pub fn connect_month(&self, f: impl Fn(NaiveDate) + 'static) {
        self.inner.borrow_mut().on_month = Some(Rc::new(f));
    }

    pub fn set(&self, months: Vec<Month>) {
        let mut i = self.inner.borrow_mut();
        i.months = months;
        i.hover = None;
        drop(i);
        self.area.queue_draw();
    }

    fn hit(&self, x: f64) -> Option<usize> {
        let i = self.inner.borrow();
        let (x0, slot) = i.plot;
        if slot <= 0.0 || x < x0 {
            return None;
        }
        let k = ((x - x0) / slot) as usize;
        (k < i.months.len()).then_some(k)
    }

    fn hover(&self, h: Option<usize>) {
        self.area.set_cursor_from_name(h.map(|_| "pointer"));
        let changed = std::mem::replace(&mut self.inner.borrow_mut().hover, h) != h;
        if changed {
            self.area.queue_draw();
        }
    }
}

/// Grid step: 1, 2, 2.5 or 5 times a power of ten, at least `raw`.
fn nice_step(raw: f64) -> f64 {
    if raw <= 1.0 {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|f| f * mag).find(|&s| s >= raw).unwrap_or(10.0 * mag)
}

fn draw(i: &mut Inner, w: &gtk::DrawingArea, cr: &cairo::Context, width: f64, height: f64) {
    let n = i.months.len();
    i.plot = (0.0, 0.0);
    if n == 0 {
        return;
    }
    let max = i.months.iter().map(|m| m.inc.max(m.out)).fold(0.0, f64::max);
    let step = nice_step(max / 4.0);
    let top = (max / step).ceil().max(1.0) * step;

    let layout = |s: &str| {
        let l = w.create_pango_layout(Some(s));
        pangocairo::functions::update_layout(cr, &l);
        let mut font = l.context().font_description().unwrap_or_default();
        font.set_absolute_size(12.0 * pango::SCALE as f64);
        l.set_font_description(Some(&font));
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrFontFeatures::new("tnum"));
        l.set_attributes(Some(&attrs));
        l
    };
    let fg = w.color();
    let set = |c: &gdk::RGBA, a: f64| cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64 * a);

    let ticks: Vec<(f64, pango::Layout)> = (0..=(top / step).round() as usize)
        .map(|k| (k as f64 * step, layout(&fmt::eur0(k as f64 * step)))).collect();
    let label_w = ticks.iter().map(|(_, l)| l.pixel_size().0).max().unwrap_or(0) as f64;
    let (x0, y0, y1) = (label_w + 12.0, 8.0, height - 26.0); // plot area: x0..width, y0 (top)..y1 (baseline)
    let y = |v: f64| y1 - (y1 - y0) * v / top;
    let slot = (width - x0) / n as f64;
    i.plot = (x0, slot);

    // hovered month
    if let Some(h) = i.hover {
        set(&fg, 0.06);
        rounded(cr, x0 + slot * h as f64 + 1.0, y0, (slot - 2.0).max(1.0), y1 - y0, 6.0);
        let _ = cr.fill();
    }

    // grid + y labels
    cr.set_line_width(1.0);
    for (v, l) in &ticks {
        let yy = y(*v).round() + 0.5;
        set(&fg, if *v == 0.0 { 0.3 } else { 0.08 });
        cr.move_to(x0, yy);
        cr.line_to(width, yy);
        let _ = cr.stroke();
        let (lw, lh) = l.pixel_size();
        set(&fg, 0.6);
        cr.move_to(x0 - 8.0 - lw as f64, yy - lh as f64 / 2.0);
        pangocairo::functions::show_layout(cr, l);
    }

    // bars: income left, expenses right; rounded top, square bottom (clipped at the baseline)
    let bw = (slot * 0.36).min(26.0);
    let gap = (bw * 0.12).min(3.0);
    let r = (bw / 4.0).min(4.0);
    let _ = cr.save();
    cr.rectangle(0.0, 0.0, width, y1);
    cr.clip();
    for (k, m) in i.months.iter().enumerate() {
        let cx = x0 + slot * (k as f64 + 0.5);
        for (v, col, x) in [(m.inc, INCOME, cx - gap / 2.0 - bw), (m.out, EXPENSE, cx + gap / 2.0)] {
            if v <= 0.0 {
                continue;
            }
            let (rr, g, b) = col.rgb_f();
            cr.set_source_rgb(rr, g, b);
            let h = (y1 - y(v)).max(1.0);
            rounded(cr, x, y1 - h, bw, h + r, r);
            let _ = cr.fill();
        }
    }
    let _ = cr.restore();

    // month labels; thinned out so they don't overlap, the newest month always gets one
    let every = ((layout("Mär 26").pixel_size().0 as f64 + 12.0) / slot).ceil().max(1.0) as usize;
    set(&fg, 0.6);
    for (k, m) in i.months.iter().enumerate() {
        if !(n - 1 - k).is_multiple_of(every) {
            continue;
        }
        let l = layout(&fmt::month_short(m.start));
        let lw = l.pixel_size().0 as f64;
        let lx = (x0 + slot * (k as f64 + 0.5) - lw / 2.0).min(width - lw).max(x0 - 4.0);
        cr.move_to(lx, y1 + 6.0);
        pangocairo::functions::show_layout(cr, &l);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn nice_step() {
        let got: Vec<f64> = [0.3, 4.0, 450.0, 1000.0, 1001.0, 2100.0].map(super::nice_step).to_vec();
        assert_eq!(got, [1.0, 5.0, 500.0, 1000.0, 2000.0, 2500.0]);
    }
}
