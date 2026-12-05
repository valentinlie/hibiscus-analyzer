# Hibiscus Analyzer

A GNOME app (Rust, GTK 4, libadwaita) that shows a drill-down overview of your
[Hibiscus](https://www.willuhn.de/products/hibiscus/) expenses and income: a donut
chart by category, a legend, KPIs and a sortable transaction table, plus a monthly
income/expense history.

- Two tabs: **Kategorien** (donut drill-down) and **Verlauf** (monthly history)
- **Ausgaben / Einnahmen** switch in the header bar (Kategorien tab)
- **Filters** in the sidebar: account, period presets (last 30 days, this/last month,
  this/last year, 12 months, all), custom from/to dates, hide uncategorised,
  show sub categories
- **Donut**: click a category to open it, click a leaf to select it, click the
  centre (or press Escape) to clear the selection or go up one level. Breadcrumbs
  jump back to any level
- **Table** of the transactions in the current category/selection, sortable by
  every column, with the sum
- **Verlauf**: one pair of bars per month (income green, expenses red) for the last
  1, 2 or 3 years or all data, with totals, balance and a tooltip per month. The
  account and "hide uncategorised" filters apply; the period filters don't. Click a
  month to open its expenses in the Kategorien tab
- Follows the system light/dark style and accent colour; adapts to narrow windows

## How it works

Hibiscus stores its data in an encrypted H2 database, which only Java can read.
So the app is split in two:

1. `HibiscusAnalyzer.java` (the exporter) copies `~/.jameica/hibiscus/h2db/hibiscus.mv.db`
   to a private temp directory, opens the copy read-only, assigns categories exactly
   like Hibiscus 2.12 does (including the rule-based auto-assignment), prints
   accounts, categories and transactions as JSON to stdout and deletes the copy.
   Pending ("vorgemerkt") transactions and categories marked "In Auswertungen
   ignorieren" are skipped.
2. The Rust app runs the exporter in the background, parses the JSON and does all
   filtering, aggregation and drawing itself. Nothing is written to disk except
   a copy of the exporter source (see below).

The exporter source is embedded in the binary; at runtime it is written to
`~/.cache/hibiscus-analyzer/HibiscusAnalyzer.java`, because Java's single-file launcher
needs a real file.

## Requirements

- Rust ≥ 1.88
- GTK ≥ 4.18 and libadwaita ≥ 1.7, including development files
  - openSUSE: `sudo zypper install gtk4-devel libadwaita-devel`
  - Fedora: `sudo dnf install gtk4-devel libadwaita-devel`
  - Debian/Ubuntu: `sudo apt install libgtk-4-dev libadwaita-1-dev`
- Java ≥ 17 (`java` on `PATH`)
- Hibiscus/Jameica installed (the app uses its H2 driver jar)

## Setup

Store the password of the Hibiscus H2 database in a file only you can read:

```sh
mkdir -p ~/.config/hibiscus-analyzer
install -m 600 /dev/null ~/.config/hibiscus-analyzer/password
$EDITOR ~/.config/hibiscus-analyzer/password
```

## Build, run, install

```sh
cargo run --release   # run from the source tree
./install.sh          # install to ~/.local/bin + GNOME launcher entry
```

After `./install.sh`, "Hibiscus Analyzer" appears in the GNOME app grid. Run it again
after changes to update the installed version.

## Configuration

| Environment variable   | Default                                                                           |
|------------------------|-----------------------------------------------------------------------------------|
| `HIBISCUS_DB_PASSWORD` | read from `~/.config/hibiscus-analyzer/password`                                     |
| `HIBISCUS_H2_JAR`      | `/usr/lib/jameica/plugins/hibiscus/lib/h2/migration-h2/enabled/h2-1.4.199-fork.jar` |

## Keyboard shortcuts

| Keys                | Action                                   |
|---------------------|------------------------------------------|
| Ctrl+R, F5          | Reload data from Hibiscus                |
| Escape, Alt+Left    | Clear selection / go up one level        |
| F9                  | Show/hide the filter sidebar             |
| Ctrl+W, Ctrl+Q      | Close                                    |

## HTML report

The original static report still works. It doesn't need Rust or GTK:

```sh
./run.sh              # writes report.html and opens it in the browser
./run.sh --no-open
```

`run.sh` fills `template.html` with the exporter's data. `report.html` contains your
financial data and is created readable only by you.

## Project layout

```
HibiscusAnalyzer.java exporter: Hibiscus DB → JSON (--json) or HTML report
src/main.rs          application setup, CSS
src/window.rs        main window: sidebar, tabs, KPIs, legend, breadcrumbs, table
src/donut.rs         donut chart widget (cairo, hit-testing, animation)
src/bars.rs          monthly bar chart widget (cairo, hover, tooltips)
src/report.rs        filtering, aggregation, slices (pure logic, unit tested)
src/data.rs          runs the exporter, builds the category tree and colours
src/fmt.rs           German number/date formatting, colour helpers
src/style.css        app styles
data/*.desktop       launcher entry
data/icons/          app icon (full colour + symbolic)
install.sh           build + install to ~/.local
run.sh, template.html  HTML report
```

Run the tests with `cargo test`.
