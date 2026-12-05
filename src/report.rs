//! Filtering, aggregation and donut slices (pure logic).

use crate::data::{Model, Tx, NONE, ROOT};
use crate::fmt::Rgb;
use chrono::{Datelike, NaiveDate};

#[derive(Clone, Debug)]
pub struct Filter {
    pub out: bool, // expenses (true) or income
    pub account: Option<i64>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub hide_none: bool,
}

impl Filter {
    fn matches(&self, t: &Tx) -> bool {
        t.out == self.out && self.in_scope(t)
    }

    /// Everything but the expenses/income switch.
    fn in_scope(&self, t: &Tx) -> bool {
        !(self.hide_none && t.cat == NONE)
            && self.account.is_none_or(|a| a == t.acc)
            && self.from.is_none_or(|d| t.date >= d)
            && self.to.is_none_or(|d| t.date <= d)
    }
}

/// Drill-down position: the category shown in the donut and the selected slice.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Focus {
    pub node: usize,
    pub sel: Option<usize>,
    pub direct: bool, // selection means "booked directly on sel" (not its children)
}

impl Default for Focus {
    fn default() -> Self {
        Focus { node: ROOT, sel: None, direct: false }
    }
}

impl Focus {
    pub fn is_sel(&self, s: &Slice) -> bool {
        self.sel == Some(s.cat) && self.direct == s.direct
    }

    /// Show category `c`: open it if it has sub categories, else select it within its parent.
    pub fn on(m: &Model, c: usize) -> Focus {
        match m.cats[c].up {
            Some(up) if m.cats[c].kids.is_empty() => Focus { node: up, sel: Some(c), direct: false },
            _ => Focus { node: c, ..Focus::default() },
        }
    }

    pub fn click(&mut self, s: &Slice) {
        if s.drillable {
            *self = Focus { node: s.cat, ..Focus::default() };
        } else if self.is_sel(s) {
            *self = Focus { node: self.node, ..Focus::default() };
        } else {
            self.sel = Some(s.cat);
            self.direct = s.direct;
        }
    }

    /// Clear the selection, else go one level up. Returns false if nothing changed.
    pub fn back(&mut self, m: &Model) -> bool {
        if self.sel.is_some() {
            *self = Focus { node: self.node, ..Focus::default() };
        } else if let Some(up) = m.cats[self.node].up {
            *self = Focus { node: up, ..Focus::default() };
        } else {
            return false;
        }
        true
    }
}

#[derive(Clone, Debug)]
pub struct Slice {
    pub cat: usize,
    pub v: f64,
    pub back: f64, // refunds, already subtracted from v
    pub label: String,
    pub direct: bool,
    pub drillable: bool,
    pub col: Rgb,
}

pub struct Report {
    pub tx_count: usize,
    pub total: f64,       // net sum of all filtered transactions (refunds subtracted)
    pub per_month: f64,
    pub period: Option<(NaiveDate, NaiveDate)>,
    pub slices: Vec<Slice>,
    pub sum: f64,         // sum of the slices
    pub sel_total: f64,
    pub sel_name: String,
    pub rows: Vec<usize>, // indices into Model::tx in scope of node/selection
    pub rows_sum: f64,    // signed
    pub scope_name: String,
}

pub fn compute(m: &Model, f: &Filter, focus: &mut Focus, subs: bool) -> Report {
    let txs: Vec<usize> = (0..m.tx.len()).filter(|&i| f.matches(&m.tx[i])).collect();
    let mut direct = vec![0.0; m.cats.len()];
    let mut total = vec![0.0; m.cats.len()];
    let mut direct_back = vec![0.0; m.cats.len()]; // refunds (already subtracted from direct/total)
    let mut total_back = vec![0.0; m.cats.len()];
    for &i in &txs {
        let t = &m.tx[i];
        let (v, back) = (t.val(), (-t.val()).max(0.0));
        direct[t.cat] += v;
        direct_back[t.cat] += back;
        let mut c = Some(t.cat);
        while let Some(ci) = c {
            total[ci] += v;
            total_back[ci] += back;
            c = m.cats[ci].up;
        }
    }
    if focus.node != ROOT && total[focus.node] <= 0.0 {
        *focus = Focus::default();
    }
    let node = focus.node;

    let drillable = |c: usize, direct: bool| !direct && m.cats[c].kids.iter().any(|&k| total[k] > 0.0);
    let parts_of = |n: usize| {
        let mut p: Vec<Slice> = m.cats[n].kids.iter().filter(|&&k| total[k] > 0.0)
            .map(|&k| Slice { cat: k, v: total[k], back: total_back[k], label: m.cats[k].name.clone(), direct: false, drillable: drillable(k, false), col: Rgb(0, 0, 0) })
            .collect();
        if n != ROOT && direct[n] > 0.0 {
            p.push(Slice { cat: n, v: direct[n], back: direct_back[n], label: format!("{} (direkt)", m.cats[n].name), direct: true, drillable: false, col: Rgb(0, 0, 0) });
        }
        p.sort_by(|a, b| b.v.total_cmp(&a.v));
        p
    };
    let spread = |i: usize, n: usize, lo: f64, span: f64| if n <= 1 { 0.0 } else { lo + span * i as f64 / (n - 1) as f64 };
    let custom = |s: &Slice| m.cats[s.cat].color.filter(|_| !s.direct);

    // top level: stable category colour; deeper levels: shades of the top-level colour
    let mut mains = parts_of(node);
    let n = mains.len();
    for (i, s) in mains.iter_mut().enumerate() {
        s.col = custom(s).unwrap_or(if node == ROOT { m.cats[s.cat].base } else { m.cats[node].base.shade(spread(i, n, -0.35, 0.85)) });
    }
    // sub category mode: every drillable slice is replaced by its children
    let slices: Vec<Slice> = if !subs { mains } else {
        mains.into_iter().flat_map(|s| {
            if !s.drillable { return vec![s] }
            let mut kids = parts_of(s.cat);
            let n = kids.len();
            for (j, u) in kids.iter_mut().enumerate() {
                u.col = custom(u).unwrap_or(s.col.shade(spread(j, n, -0.3, 0.75)));
            }
            kids
        }).collect()
    };
    let sum: f64 = slices.iter().map(|s| s.v).sum();

    let (sel_total, sel_name) = match focus.sel {
        Some(c) if focus.direct => (direct[c], format!("{} (direkt)", m.cats[c].name)),
        Some(c) => (total[c], m.cats[c].name.clone()),
        None => (sum, m.cats[node].name.clone()),
    };

    let from = f.from.or(txs.last().map(|&i| m.tx[i].date));
    let to = f.to.or(txs.first().map(|&i| m.tx[i].date));
    let period = from.zip(to);
    let months = period.map_or(1.0, |(a, b)| ((b - a).num_days() as f64 / 30.44).max(1.0));

    let scope = focus.sel.unwrap_or(node);
    let rows: Vec<usize> = txs.iter().copied()
        .filter(|&i| if focus.direct { m.tx[i].cat == scope } else { m.within(m.tx[i].cat, scope) })
        .collect();
    let rows_sum = rows.iter().map(|&i| m.tx[i].amt).sum();
    let scope_name = if focus.direct { format!("{} (direkt)", m.cats[scope].name) } else { m.cats[scope].name.clone() };

    Report {
        tx_count: txs.len(), total: total[ROOT], per_month: total[ROOT] / months, period,
        slices, sum, sel_total, sel_name, rows, rows_sum, scope_name,
    }
}

/// Income and expenses of one calendar month (net of refunds, so negative if refunds exceed them).
#[derive(Clone, Debug, PartialEq)]
pub struct Month {
    pub start: NaiveDate,
    pub inc: f64,
    pub out: f64,
}

/// Every calendar month from `f.from` (else the oldest match) to `f.to` (else the newest), oldest first.
/// `f.out` is ignored: income and expenses (net of refunds) are both summed. Only transactions in or below category `cat`.
pub fn monthly(m: &Model, f: &Filter, cat: usize) -> Vec<Month> {
    let txs: Vec<&Tx> = m.tx.iter().filter(|t| f.in_scope(t) && m.within(t.cat, cat)).collect();
    let (Some(from), Some(to)) = (f.from.or(txs.last().map(|t| t.date)), f.to.or(txs.first().map(|t| t.date))) else { return vec![] };
    let key = |d: NaiveDate| d.year() * 12 + d.month0() as i32;
    let k0 = key(from);
    let mut months: Vec<Month> = (k0..=key(to))
        .map(|k| Month { start: NaiveDate::from_ymd_opt(k.div_euclid(12), k.rem_euclid(12) as u32 + 1, 1).unwrap(), inc: 0.0, out: 0.0 })
        .collect();
    for t in txs {
        let mo = &mut months[(key(t.date) - k0) as usize];
        if t.out { mo.out += t.val() } else { mo.inc += t.val() }
    }
    months
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"{"accounts":[{"id":1,"name":"Giro"}],
      "cats":[{"id":10,"name":"Wohnen","parent":null,"color":null},{"id":11,"name":"Miete","parent":10,"color":null},
              {"id":12,"name":"Strom","parent":10,"color":"10,20,30"},{"id":20,"name":"Essen","parent":null,"color":null}],
      "tx":[[1,1,"2026-11-05",-800.0,11,"Vermieter","Miete"],[2,1,"2026-11-04",-50.0,12,"Stadtwerke",""],
            [3,1,"2026-11-03",-20.0,10,"x",""],[4,1,"2026-11-02",-30.0,20,"Bäcker",""],
            [5,1,"2026-11-01",-5.0,null,"?",""],[6,1,"2026-10-01",2000.0,null,"Lohn",""]]}"#;

    fn filter() -> Filter {
        Filter { out: true, account: None, from: None, to: None, hide_none: false }
    }

    #[test]
    fn drill_down() {
        let m = Model::parse(JSON).unwrap();
        let mut f = Focus::default();
        let r = compute(&m, &filter(), &mut f, false);
        assert_eq!(r.tx_count, 5);
        assert_eq!(r.total, 905.0);
        let labels: Vec<_> = r.slices.iter().map(|s| (s.label.as_str(), s.v, s.drillable)).collect();
        assert_eq!(labels, [("Wohnen", 870.0, true), ("Essen", 30.0, false), ("Ohne Kategorie", 5.0, false)]);

        f.click(&r.slices[0]);
        let r = compute(&m, &filter(), &mut f, false);
        let labels: Vec<_> = r.slices.iter().map(|s| (s.label.as_str(), s.v)).collect();
        assert_eq!(labels, [("Miete", 800.0), ("Strom", 50.0), ("Wohnen (direkt)", 20.0)]);
        assert_eq!(r.slices[1].col, Rgb(10, 20, 30)); // custom colour
        assert_eq!(r.rows.len(), 3);

        f.click(&r.slices[2]); // select "direkt"
        let r = compute(&m, &filter(), &mut f, false);
        assert_eq!((r.rows.len(), r.rows_sum, r.sel_total), (1, -20.0, 20.0));
        assert!(f.back(&m) && f.sel.is_none() && f.node != ROOT);
        assert!(f.back(&m) && f.node == ROOT);
        assert!(!f.back(&m));
    }

    #[test]
    fn subs_and_filters() {
        let m = Model::parse(JSON).unwrap();
        let mut f = Focus::default();
        let r = compute(&m, &filter(), &mut f, true);
        assert_eq!(r.slices.len(), 5); // Miete, Strom, Wohnen (direkt), Essen, Ohne
        let fl = Filter { out: false, ..filter() };
        let r = compute(&m, &fl, &mut f, true);
        assert_eq!((r.tx_count, r.total), (1, 2000.0));
        let fl = Filter { hide_none: true, from: NaiveDate::from_ymd_opt(2026, 11, 3), ..filter() };
        let r = compute(&m, &fl, &mut f, false);
        assert_eq!(r.tx_count, 3);
    }

    #[test]
    fn months() {
        let m = Model::parse(JSON).unwrap();
        let d = |y, mo, day| NaiveDate::from_ymd_opt(y, mo, day);
        let ms = monthly(&m, &filter(), ROOT); // out is ignored
        assert_eq!(ms, [Month { start: d(2026, 10, 1).unwrap(), inc: 2000.0, out: 0.0 },
                        Month { start: d(2026, 11, 1).unwrap(), inc: 0.0, out: 905.0 }]);
        let ms = monthly(&m, &Filter { from: d(2026, 9, 1), to: d(2027, 1, 15), hide_none: true, ..filter() }, ROOT);
        let got: Vec<_> = ms.iter().map(|x| (x.start.month(), x.inc, x.out)).collect();
        assert_eq!(got, [(9, 0.0, 0.0), (10, 0.0, 0.0), (11, 0.0, 900.0), (12, 0.0, 0.0), (1, 0.0, 0.0)]);
        let wohnen = 2; // cats: ROOT, NONE, Wohnen, Miete, Strom, Essen
        let got: Vec<_> = monthly(&m, &filter(), wohnen).iter().map(|x| (x.start.month(), x.out)).collect();
        assert_eq!(got, [(11, 870.0)]); // Miete + Strom + direct; October (only income) not in range
        assert_eq!(Focus::on(&m, wohnen), Focus { node: wohnen, sel: None, direct: false });
        assert_eq!(Focus::on(&m, 3), Focus { node: wohnen, sel: Some(3), direct: false });
    }

    #[test]
    fn refunds() {
        // Kleidung is "egal" (2) -> expense; Lohn is income (1), its "egal" sub category inherits that
        let m = Model::parse(r#"{"accounts":[{"id":1,"name":"Giro"}],
          "cats":[{"id":10,"name":"Kleidung","parent":null,"color":null,"typ":2},{"id":11,"name":"Schuhe","parent":10,"color":null,"typ":2},
                  {"id":20,"name":"Lohn","parent":null,"color":null,"typ":1},{"id":21,"name":"Bonus","parent":20,"color":null,"typ":2}],
          "tx":[[1,1,"2026-01-20",430.0,11,"Shop","Rücksendung"],[2,1,"2026-01-10",-700.0,11,"Shop",""],
                [3,1,"2026-01-05",-100.0,20,"AG","Korrektur"],[4,1,"2026-01-01",3000.0,20,"AG",""],
                [5,1,"2026-01-02",50.0,null,"?",""],[6,1,"2026-01-03",-10.0,21,"AG",""]]}"#).unwrap();
        let r = compute(&m, &filter(), &mut Focus::default(), false);
        let got: Vec<_> = r.slices.iter().map(|s| (s.label.as_str(), s.v, s.back)).collect();
        assert_eq!(got, [("Kleidung", 270.0, 430.0)]);
        assert_eq!((r.total, r.rows.len(), r.rows_sum), (270.0, 2, -270.0));
        let r = compute(&m, &Filter { out: false, ..filter() }, &mut Focus::default(), false);
        let got: Vec<_> = r.slices.iter().map(|s| (s.label.as_str(), s.v, s.back)).collect();
        assert_eq!(got, [("Lohn", 2890.0, 110.0), ("Ohne Kategorie", 50.0, 0.0)]); // uncategorised: by sign
        assert_eq!(monthly(&m, &filter(), ROOT), [Month { start: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), inc: 2940.0, out: 270.0 }]);
    }
}
