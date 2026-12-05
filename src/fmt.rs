//! German number/date formatting and colour helpers (mirrors the JS of template.html).

use chrono::{Datelike, NaiveDate};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Accepts Hibiscus' "r,g,b" and "#rrggbb".
    pub fn parse(s: &str) -> Option<Rgb> {
        if let Some(h) = s.strip_prefix('#') {
            let n = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6)?;
            return Some(Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8));
        }
        let mut it = s.split(',').map(|p| p.parse::<u8>().ok());
        match (it.next()?, it.next()?, it.next()?, it.next()) {
            (Some(r), Some(g), Some(b), None) => Some(Rgb(r, g, b)),
            _ => None,
        }
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// t < 0 darker, t > 0 lighter.
    pub fn shade(self, t: f64) -> Rgb {
        let f = |v: u8| {
            let v = v as f64;
            (if t < 0.0 { v * (1.0 + t) } else { v + (255.0 - v) * t }).round().clamp(0.0, 255.0) as u8
        };
        Rgb(f(self.0), f(self.1), f(self.2))
    }

    pub fn rgb_f(self) -> (f64, f64, f64) {
        (self.0 as f64 / 255.0, self.1 as f64 / 255.0, self.2 as f64 / 255.0)
    }
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// "-1.234,56 €"
pub fn eur(v: f64) -> String {
    let cents = (v.abs() * 100.0).round() as u64;
    let sign = if v < 0.0 && cents > 0 { "-" } else { "" };
    format!("{sign}{},{:02}\u{a0}€", group(cents / 100), cents % 100)
}

/// "-1.235 €" (whole euros, for axis labels)
pub fn eur0(v: f64) -> String {
    let n = v.abs().round() as u64;
    format!("{}{}\u{a0}€", if v < 0.0 && n > 0 { "-" } else { "" }, group(n))
}

const MONTHS: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];

/// "November 2026"
pub fn month(d: NaiveDate) -> String {
    format!("{} {}", MONTHS[d.month0() as usize], d.year())
}

/// "Nov 26"
pub fn month_short(d: NaiveDate) -> String {
    format!("{} {:02}", MONTHS[d.month0() as usize].chars().take(3).collect::<String>(), d.year() % 100)
}

pub fn count(n: usize) -> String {
    group(n as u64)
}

pub fn pct(v: f64, sum: f64) -> String {
    let p = if sum > 0.0 { format!("{:.1}", 100.0 * v / sum).replace('.', ",") } else { "0".into() };
    format!("{p}\u{a0}%")
}

pub fn date(d: NaiveDate) -> String {
    d.format("%d.%m.%Y").to_string()
}

pub fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() > n { s.chars().take(n - 1).chain(['…']).collect() } else { s.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(eur(-1234.5), "-1.234,50\u{a0}€");
        assert_eq!(eur(0.004), "0,00\u{a0}€");
        assert_eq!(eur(1_000_000.0), "1.000.000,00\u{a0}€");
        assert_eq!(count(5778), "5.778");
        assert_eq!(pct(1.0, 3.0), "33,3\u{a0}%");
        assert_eq!(trunc("abcdef", 4), "abc…");
        assert_eq!(eur0(-1234.5), "-1.235\u{a0}€");
        let mar = NaiveDate::from_ymd_opt(2026, 3, 9).unwrap();
        assert_eq!((month(mar).as_str(), month_short(mar).as_str()), ("März 2026", "Mär 26"));
    }

    #[test]
    fn colours() {
        assert_eq!(Rgb::parse("255,0,16"), Some(Rgb(255, 0, 16)));
        assert_eq!(Rgb::parse("#6366f1"), Some(Rgb(0x63, 0x66, 0xf1)));
        assert_eq!(Rgb::parse("1,2"), None);
        assert_eq!(Rgb(100, 200, 0).shade(-0.5), Rgb(50, 100, 0));
        assert_eq!(Rgb(0, 255, 55).shade(0.5).hex(), "#80ff9b");
    }
}
