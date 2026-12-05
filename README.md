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
  account and "hide uncategorised" filters apply; the period filters don't. Pick a
  category (searchable dropdown) to see only that category and its sub categories.
  Click a month to open it in the Kategorien tab (with the picked category opened)
- **Refunds** are netted: a transaction counts as expense or income by the "Art" of its
  category in Hibiscus: only "Einnahme" categories (and their "egal" sub categories) are
  income, everything else is expenses. So a 430 € return booked on Kleidung lowers its
  expenses (shown in the tooltip as "700 € − 430 € erstattet"). Uncategorised
  transactions go by their sign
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

- Rust ≥ 1.95
- GTK ≥ 4.18 and libadwaita ≥ 1.7, including development files
  - openSUSE: `sudo zypper install gtk4-devel libadwaita-devel`
  - Fedora: `sudo dnf install gtk4-devel libadwaita-devel`
  - Debian/Ubuntu: `sudo apt install libgtk-4-dev libadwaita-1-dev`
- Java ≥ 17 (`java` on `PATH`)
- Hibiscus/Jameica installed (the app uses its H2 driver jar)

## Setup

On first start the app asks for the password of the Hibiscus H2 database and, once it
works, stores it in the keyring (GNOME Keyring / any Secret Service; inside Flatpak an
app-private keyring file encrypted via the Secret portal). If the database rejects
the stored password (e.g. after it changed), the app asks again and replaces it.

## Build, run, install

```sh
cargo run --release   # run from the source tree
cargo test            # run the tests
./install.sh          # install to ~/.local/bin + GNOME launcher entry
```

After `./install.sh`, "Hibiscus Analyzer" appears in the GNOME app grid. Run it again
after changes to update the installed version.

## Flatpak

The Flatpak bundles its own Java (OpenJDK 21) and needs only Jameica/Hibiscus installed
on the host (for the H2 driver jar).

```sh
flatpak install --user flathub org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08 org.freedesktop.Sdk.Extension.openjdk21//26.08
flatpak-builder --user --force-clean --install build-dir io.github.hibiscusanalyzer.HibiscusAnalyzer.yml
flatpak run io.github.hibiscusanalyzer.HibiscusAnalyzer
```

The sandbox gets read-only access to `~/.jameica/hibiscus/h2db` and the host's `/usr` (where the H2 jar lives, seen as
`/run/host/usr/...`). After changing dependencies, regenerate `cargo-sources.json` with
[`flatpak-cargo-generator.py`](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo):
`uv run flatpak-cargo-generator.py Cargo.lock -o cargo-sources.json`.

## Configuration

| Environment variable   | Default                                                                           |
|------------------------|-----------------------------------------------------------------------------------|
| `HIBISCUS_H2_JAR`      | `/usr/lib/jameica/plugins/hibiscus/lib/h2/migration-h2/enabled/h2-1.4.199-fork.jar` |
