//! Runs the Java exporter (HibiscusAnalyzer.java) and builds the in-memory model.

use crate::fmt::Rgb;
use chrono::NaiveDate;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const ROOT: usize = 0;
pub const NONE: usize = 1;

const DEFAULT_H2_JAR: &str = "/usr/lib/jameica/plugins/hibiscus/lib/h2/migration-h2/enabled/h2-1.4.199-fork.jar";
const EXPORTER_SRC: &str = include_str!("../HibiscusAnalyzer.java");
const PALETTE: [&str; 20] = [
    "#6366f1", "#f59e0b", "#10b981", "#ef4444", "#3b82f6", "#ec4899", "#84cc16", "#f97316", "#06b6d4", "#a855f7",
    "#eab308", "#14b8a6", "#e11d48", "#0ea5e9", "#b45309", "#d946ef", "#8b5cf6", "#78716c", "#2dd4bf", "#f43f5e",
];

pub struct Account {
    pub id: i64,
    pub name: String,
}

pub struct Cat {
    pub name: String,
    pub up: Option<usize>, // None only for ROOT
    pub kids: Vec<usize>,
    pub color: Option<Rgb>, // custom Hibiscus colour
    pub base: Rgb,          // colour of the top-level ancestor
    pub top: usize,         // top-level ancestor (ROOT for ROOT)
    pub path: String,       // "Top / Sub / Cat"
    pub out: Option<bool>,  // expense (true) / income category by its Hibiscus "Art"; None only for ROOT/NONE
}

pub struct Tx {
    pub acc: i64,
    pub date: NaiveDate,
    pub amt: f64,
    pub cat: usize,
    pub out: bool, // counts as expense: by its category's type, else by sign (refunds reduce expenses)
    pub name: String,
    pub zweck: String,
}

impl Tx {
    /// What it adds to the expenses (if `out`) or the income; negative for refunds.
    pub fn val(&self) -> f64 {
        if self.out { -self.amt } else { self.amt }
    }
}

pub struct Model {
    pub accounts: Vec<Account>,
    pub cats: Vec<Cat>,
    pub tx: Vec<Tx>, // newest first
}

#[derive(Deserialize)]
struct Raw {
    accounts: Vec<RawAccount>,
    cats: Vec<RawCat>,
    tx: Vec<RawTx>,
}
#[derive(Deserialize)]
struct RawAccount {
    id: i64,
    name: Option<String>,
}
#[derive(Deserialize)]
struct RawCat {
    id: i64,
    name: Option<String>,
    parent: Option<i64>,
    color: Option<String>,
    typ: Option<i32>, // 0 expense, 1 income, 2 either
}
#[derive(Deserialize)]
#[allow(dead_code)]
struct RawTx(i64, i64, Option<String>, f64, Option<i64>, Option<String>, Option<String>);

/// Returned by [`load`] when H2 rejects the password.
pub const WRONG_PASSWORD: &str = "Falsches Datenbank-Passwort";

/// Runs the exporter and parses its output. Blocking: call off the main thread.
pub fn load(pw: String) -> Result<Model, String> {
    let jar = std::env::var("HIBISCUS_H2_JAR").unwrap_or_else(|_| {
        // inside Flatpak the host's /usr is visible under /run/host (needs --filesystem=host-os)
        let host = format!("/run/host{DEFAULT_H2_JAR}");
        if std::path::Path::new(&host).exists() { host } else { DEFAULT_H2_JAR.into() }
    });
    if !std::path::Path::new(&jar).exists() {
        return Err(format!("H2-Treiber nicht gefunden: {jar}\n(Pfad per HIBISCUS_H2_JAR setzen)"));
    }
    // Java's single-file launcher needs a real .java file: keep a copy of the embedded exporter in the cache dir.
    let src = cache_dir().join("hibiscus-analyzer/HibiscusAnalyzer.java");
    if std::fs::read_to_string(&src).ok().as_deref() != Some(EXPORTER_SRC) {
        std::fs::create_dir_all(src.parent().unwrap()).and_then(|_| std::fs::write(&src, EXPORTER_SRC))
            .map_err(|e| format!("Exporter nicht schreibbar ({}): {e}", src.display()))?;
    }

    // password goes over stdin (not argv/env, which other processes can read)
    let mut child = Command::new("java")
        .arg("-cp").arg(&jar).arg(&src)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Java konnte nicht gestartet werden: {e}"))?;
    let _ = child.stdin.take().unwrap().write_all(pw.as_bytes()); // dropped -> EOF
    let out = child.wait_with_output().map_err(|e| format!("Exporter fehlgeschlagen: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // H2: 28000 wrong user password, 90049 wrong file password, 90050 no "<file> <user>" pair
        if ["[28000-", "[90049-", "[90050-"].iter().any(|c| err.contains(c)) {
            return Err(WRONG_PASSWORD.into());
        }
        let msg: Vec<&str> = err.lines().filter(|l| !l.trim_start().starts_with("at ")).take(6).collect();
        return Err(format!("Exporter fehlgeschlagen ({}):\n{}", out.status, msg.join("\n")));
    }
    let json = String::from_utf8(out.stdout).map_err(|e| format!("Ungültige Ausgabe des Exporters: {e}"))?;
    Model::parse(&json)
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"))
}
fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

impl Model {
    pub fn parse(json: &str) -> Result<Model, String> {
        let raw: Raw = serde_json::from_str(json).map_err(|e| format!("JSON des Exporters ungültig: {e}"))?;
        Ok(Self::build(raw))
    }

    fn build(raw: Raw) -> Model {
        let grey = Rgb(0x94, 0xa3, 0xb8);
        let cat = |name: &str, color| Cat {
            name: name.into(), up: None, kids: vec![], color, base: grey, top: ROOT, path: String::new(), out: None,
        };
        let mut cats = vec![cat("Alle Kategorien", None), cat("Ohne Kategorie", None)];
        let mut idx: HashMap<i64, usize> = HashMap::new();
        for c in &raw.cats {
            idx.insert(c.id, cats.len());
            cats.push(Cat { out: match c.typ { Some(0) => Some(true), Some(1) => Some(false), _ => None }, ..cat(c.name.as_deref().unwrap_or("?"), c.color.as_deref().and_then(Rgb::parse)) });
        }
        // parents (missing parent -> top level); same kid order as the JS version
        let mut ups = vec![None, Some(ROOT)];
        ups.extend(raw.cats.iter().map(|c| Some(c.parent.and_then(|p| idx.get(&p).copied()).unwrap_or(ROOT))));
        for i in 1..cats.len() {
            // guard against parent cycles (would loop forever when walking up)
            let mut c = ups[i];
            for _ in 0..cats.len() {
                match c {
                    Some(ROOT) | None => break,
                    Some(p) => c = ups[p],
                }
            }
            if c != Some(ROOT) {
                ups[i] = Some(ROOT);
            }
        }
        for (i, up) in ups.iter().enumerate() {
            cats[i].up = *up;
            if let Some(p) = *up {
                cats[p].kids.push(i);
            }
        }
        let top_of = |cats: &[Cat], mut c: usize| {
            while let Some(p) = cats[c].up.filter(|&p| p != ROOT) {
                c = p;
            }
            c
        };
        for i in 1..cats.len() {
            cats[i].top = top_of(&cats, i);
            let mut names = vec![];
            let mut c = Some(i);
            while let Some(ci) = c.filter(|&ci| ci != ROOT) {
                names.push(cats[ci].name.clone());
                c = cats[ci].up;
            }
            names.reverse();
            cats[i].path = names.join(" / ");
        }
        // "egal" categories take the type of the nearest ancestor that has one, else count as expenses
        for i in 2..cats.len() {
            let mut c = Some(i);
            while let Some(ci) = c.filter(|&ci| cats[ci].out.is_none()) {
                c = cats[ci].up;
            }
            cats[i].out = Some(c.and_then(|ci| cats[ci].out).unwrap_or(true));
        }

        let mut tx = Vec::with_capacity(raw.tx.len());
        let mut volume = vec![0.0; cats.len()];
        for RawTx(_, acc, date, amt, cat, name, zweck) in raw.tx {
            let cat = cat.and_then(|c| idx.get(&c).copied()).unwrap_or(NONE);
            volume[cats[cat].top] += amt.abs();
            let Some(date) = date.and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()) else { continue };
            let out = cats[cat].out.unwrap_or(amt < 0.0);
            tx.push(Tx { acc, date, amt, cat, out, name: name.unwrap_or_default(), zweck: zweck.unwrap_or_default() });
        }

        // stable colour per top-level category; most distinct colours for the biggest ones (custom colour wins)
        let mut tops: Vec<usize> = cats[ROOT].kids.iter().copied().filter(|&c| c != NONE).collect();
        tops.sort_by(|&a, &b| volume[b].total_cmp(&volume[a]));
        for (i, &c) in tops.iter().enumerate() {
            cats[c].base = cats[c].color.unwrap_or_else(|| Rgb::parse(PALETTE[i % PALETTE.len()]).unwrap());
        }
        for i in 1..cats.len() {
            cats[i].base = cats[cats[i].top].base;
        }

        let accounts = raw.accounts.into_iter()
            .map(|a| Account { id: a.id, name: a.name.unwrap_or_else(|| format!("Konto {}", a.id)) })
            .collect();
        Model { accounts, cats, tx }
    }

    pub fn account_name(&self, id: i64) -> &str {
        self.accounts.iter().find(|a| a.id == id).map_or("", |a| a.name.as_str())
    }

    /// is `c` equal to or below `scope`?
    pub fn within(&self, mut c: usize, scope: usize) -> bool {
        loop {
            if c == scope {
                return true;
            }
            match self.cats[c].up {
                Some(p) => c = p,
                None => return false,
            }
        }
    }
}
