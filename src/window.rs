//! Main window: sidebar with filters; tab "Kategorien" (KPIs, donut + legend, transaction table)
//! and tab "Verlauf" (income vs. expenses per month).

use crate::bars::{self, Bars};
use crate::data::{self, Model, ROOT};
use crate::donut::{Donut, DonutSlice};
use crate::fmt;
use crate::report::{self, Filter, Focus, Slice};
use crate::secret;
use adw::prelude::*;
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use gtk::{gio, glib, pango};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
enum Preset { Last30, ThisMonth, LastMonth, ThisYear, LastYear, Months12, All }

impl Preset {
    const ALL: [Preset; 7] = [Preset::Last30, Preset::ThisMonth, Preset::LastMonth, Preset::ThisYear, Preset::LastYear, Preset::Months12, Preset::All];

    fn label(self) -> &'static str {
        match self {
            Preset::Last30 => "Letzte 30 Tage",
            Preset::ThisMonth => "Dieser Monat",
            Preset::LastMonth => "Letzter Monat",
            Preset::ThisYear => "Dieses Jahr",
            Preset::LastYear => "Letztes Jahr",
            Preset::Months12 => "12 Monate",
            Preset::All => "Alles",
        }
    }

    fn range(self, today: NaiveDate) -> (Option<NaiveDate>, Option<NaiveDate>) {
        let ymd = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let month1 = ymd(today.year(), today.month(), 1);
        let (from, to) = match self {
            Preset::Last30 => (today - Days::new(29), today),
            Preset::ThisMonth => (month1, today),
            Preset::LastMonth => (month1 - Months::new(1), month1 - Days::new(1)),
            Preset::ThisYear => (ymd(today.year(), 1, 1), today),
            Preset::LastYear => (ymd(today.year() - 1, 1, 1), ymd(today.year() - 1, 12, 31)),
            Preset::Months12 => (today - Months::new(12) + Days::new(1), today),
            Preset::All => return (None, None),
        };
        (Some(from), Some(to))
    }
}

/// One table row, prepared once per transaction after loading.
struct TxRow {
    date: NaiveDate,
    date_s: String,
    acc: String,
    name: String,
    zweck: String,
    cat: String,
    cat_path: String,
    color: String,
    amt: f64,
}

struct State {
    model: Option<Rc<Model>>,
    rows: Vec<glib::BoxedAnyObject>, // TxRow per Model::tx
    filter: Filter,
    preset: Option<Preset>,
    subs: bool,
    focus: Focus,
    slices: Vec<Slice>, // as currently shown
    horizon: Option<u32>, // months shown in the "Verlauf" tab, None: all
    trend_cat: usize,       // category shown in the "Verlauf" tab, ROOT: all
    trend_cats: Vec<usize>, // categories in the order of the dropdown
    loading: bool,
    shown: Option<Nav>, // as last rendered
    history: Vec<Nav>,  // earlier views, for the "back" mouse button / Alt+Left
    future: Vec<Nav>,   // views left via "back", for "forward"
}

/// What a browser-like "back" restores.
#[derive(Clone, Copy, PartialEq)]
struct Nav {
    trend: bool,
    out: bool,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    preset: Option<Preset>,
    focus: Focus,
    trend_cat: usize,
}

struct Ui {
    mode: adw::ToggleGroup,
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    root: gtk::Stack,
    stack: adw::ViewStack,
    error: adw::StatusPage,
    refresh: gtk::Button,
    refresh_icon: gtk::Stack,
    accounts: adw::ComboRow,
    presets: Vec<(Preset, adw::ActionRow, gtk::Image)>,
    dates: [(gtk::MenuButton, gtk::Calendar, gtk::Button); 2],
    hide_none: adw::SwitchRow,
    h1: gtk::Label,
    sub: gtk::Label,
    kpis: [(gtk::Label, gtk::Label); 3],
    crumbs: gtk::Box,
    donut: Donut,
    legend: gtk::ListBox,
    table_title: gtk::Label,
    table_sum: gtk::Label,
    table_stack: gtk::Stack,
    store: gio::ListStore,
    table: gtk::ColumnView,
    trend_sub: gtk::Label,
    trend_kpis: [gtk::Label; 3],
    trend_cat: gtk::DropDown,
    bars: Bars,
}

pub struct App {
    ui: Ui,
    state: RefCell<State>,
    updating: Cell<bool>,      // true while render() changes widgets (ignore their signals)
    render_queued: Cell<bool>,
}

pub fn build(application: &adw::Application) -> Rc<App> {
    // ---- sidebar: filters ----
    let accounts = adw::ComboRow::builder().title("Konto").build();
    let account_group = adw::PreferencesGroup::new();
    account_group.add(&accounts);

    let period_group = adw::PreferencesGroup::builder().title("Zeitraum").build();
    let presets: Vec<(Preset, adw::ActionRow, gtk::Image)> = Preset::ALL.iter().map(|&p| {
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        check.set_visible(false);
        let row = adw::ActionRow::builder().title(p.label()).activatable(true).build();
        row.add_suffix(&check);
        period_group.add(&row);
        (p, row, check)
    }).collect();

    let date_group = adw::PreferencesGroup::new();
    let dates = ["Von", "Bis"].map(|title| {
        let cal = gtk::Calendar::new();
        let clear = gtk::Button::builder().label("Kein Datum").css_classes(["flat"]).build();
        let pop_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        pop_box.append(&cal);
        pop_box.append(&clear);
        let popover = gtk::Popover::builder().child(&pop_box).build();
        let btn = gtk::MenuButton::builder().popover(&popover).valign(gtk::Align::Center).css_classes(["flat", "numeric"]).build();
        let row = adw::ActionRow::builder().title(title).activatable_widget(&btn).build();
        row.add_suffix(&btn);
        date_group.add(&row);
        (btn, cal, clear)
    });

    let view_group = adw::PreferencesGroup::builder().title("Anzeige").build();
    let hide_none = adw::SwitchRow::builder().title("Ohne Kategorie ausblenden").build();
    let subs = adw::SwitchRow::builder().title("Unterkategorien anzeigen").active(true).build();
    view_group.add(&hide_none);
    view_group.add(&subs);

    let prefs = adw::PreferencesPage::new();
    for g in [&account_group, &period_group, &date_group, &view_group] {
        prefs.add(g);
    }
    let sidebar = adw::ToolbarView::new();
    sidebar.add_top_bar(&adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new("Filter", "")).build());
    sidebar.set_content(Some(&prefs));

    // ---- content: header + KPIs ----
    let h1 = gtk::Label::builder().xalign(0.0).css_classes(["page-title"]).build();
    let sub = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["dim-label"]).build();
    let title_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    title_box.set_hexpand(true);
    title_box.set_valign(gtk::Align::End);
    title_box.append(&h1);
    title_box.append(&sub);
    let kpi_box = gtk::Box::builder().spacing(12).homogeneous(true).build();
    let kpis = ["Ausgaben", "Umsätze", "Ø pro Monat"].map(|l| {
        let label = gtk::Label::builder().label(l.to_uppercase()).xalign(0.0).css_classes(["caption", "dim-label"]).build();
        let value = gtk::Label::builder().xalign(0.0).css_classes(["kpi-value", "numeric"]).build();
        let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["card", "kpi"]).build();
        card.append(&label);
        card.append(&value);
        kpi_box.append(&card);
        (label, value)
    });
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    header.append(&title_box);
    header.append(&kpi_box);

    // ---- content: donut + legend ----
    let crumbs = gtk::Box::builder().spacing(2).css_classes(["crumbs"]).build();
    let donut = Donut::new();
    let legend = gtk::ListBox::builder().css_classes(["navigation-sidebar", "legend"]).build();
    legend.set_placeholder(Some(&gtk::Label::builder().label("Keine Umsätze im gewählten Zeitraum").css_classes(["dim-label"]).margin_top(40).margin_bottom(40).build()));
    let legend_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(380)
        .hexpand(true).valign(gtk::Align::Center).child(&legend).build();
    let chart_box = gtk::Box::new(gtk::Orientation::Horizontal, 28);
    chart_box.append(&donut.area);
    chart_box.append(&legend_scroll);
    let chart_card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["card", "chart-card"]).build();
    chart_card.append(&crumbs);
    chart_card.append(&chart_box);

    let overview = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18)
        .margin_top(24).margin_bottom(12).margin_start(24).margin_end(24).build();
    overview.append(&header);
    overview.append(&chart_card);
    let overview_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never)
        .child(&adw::Clamp::builder().maximum_size(1400).tightening_threshold(1400).child(&overview).build()).build();

    // ---- content: transactions table ----
    let table_title = gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(pango::EllipsizeMode::End).css_classes(["title-4"]).build();
    let table_sum = gtk::Label::builder().css_classes(["table-sum", "numeric"]).build();
    let thead = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    thead.append(&table_title);
    thead.append(&table_sum);
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let table = gtk::ColumnView::builder().show_row_separators(true).reorderable(false).css_classes(["transactions"]).build();
    let date_col = build_columns(&table);
    let sorted = gtk::SortListModel::new(Some(store.clone()), table.sorter());
    table.set_model(Some(&gtk::NoSelection::new(Some(sorted))));
    table.sort_by_column(Some(&date_col), gtk::SortType::Descending);
    let table_scroll = gtk::ScrolledWindow::builder().vexpand(true).child(&table).css_classes(["card"]).overflow(gtk::Overflow::Hidden).build();
    let table_empty = adw::StatusPage::builder().icon_name("edit-find-symbolic").title("Keine Umsätze").css_classes(["compact"]).vexpand(true).build();
    let table_stack = gtk::Stack::new();
    table_stack.add_named(&table_scroll, Some("rows"));
    table_stack.add_named(&table_empty, Some("empty"));
    let table_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10)
        .margin_top(12).margin_bottom(24).margin_start(24).margin_end(24).build();
    table_box.append(&thead);
    table_box.append(&table_stack);

    let paned = gtk::Paned::builder().orientation(gtk::Orientation::Vertical)
        .start_child(&overview_scroll).end_child(&table_box)
        .resize_start_child(false).resize_end_child(true).position(580).build();

    // ---- tab "Verlauf": income vs. expenses per month ----
    let trend_h1 = gtk::Label::builder().label("Monatsverlauf").xalign(0.0).css_classes(["page-title"]).build();
    let trend_sub = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["dim-label"]).build();
    let trend_title = gtk::Box::new(gtk::Orientation::Vertical, 2);
    trend_title.set_hexpand(true);
    trend_title.set_valign(gtk::Align::End);
    trend_title.append(&trend_h1);
    trend_title.append(&trend_sub);
    let trend_kpi_box = gtk::Box::builder().spacing(12).homogeneous(true).build();
    let trend_kpis = ["Einnahmen", "Ausgaben", "Saldo"].map(|l| {
        let label = gtk::Label::builder().label(l.to_uppercase()).xalign(0.0).css_classes(["caption", "dim-label"]).build();
        let value = gtk::Label::builder().xalign(0.0).css_classes(["kpi-value", "numeric"]).build();
        let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["card", "kpi"]).build();
        card.append(&label);
        card.append(&value);
        trend_kpi_box.append(&card);
        value
    });
    let trend_header = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    trend_header.append(&trend_title);
    trend_header.append(&trend_kpi_box);
    let dot = |c: crate::fmt::Rgb, l: &str| format!("<span foreground=\"{}\" size=\"130%\">●</span> {l}", c.hex());
    let bars_legend = gtk::Label::builder().use_markup(true).xalign(0.0).hexpand(true)
        .label(format!("{}     {}", dot(bars::INCOME, "Einnahmen"), dot(bars::EXPENSE, "Ausgaben"))).build();
    let horizon = adw::ToggleGroup::builder().valign(gtk::Align::Center).build();
    for (name, label) in [("12", "1 Jahr"), ("24", "2 Jahre"), ("36", "3 Jahre"), ("all", "Alles")] {
        horizon.add(adw::Toggle::builder().name(name).label(label).build());
    }
    horizon.set_active_name(Some("12"));
    let trend_cat = gtk::DropDown::builder().enable_search(true).search_match_mode(gtk::StringFilterMatchMode::Substring)
        .expression(gtk::PropertyExpression::new(gtk::StringObject::static_type(), None::<gtk::Expression>, "string"))
        .valign(gtk::Align::Center).tooltip_text("Kategorie").build();
    let bars_top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    bars_top.append(&bars_legend);
    bars_top.append(&trend_cat);
    bars_top.append(&horizon);
    let bars = Bars::new();
    let bars_card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(16).vexpand(true).css_classes(["card", "chart-card"]).build();
    bars_card.append(&bars_top);
    bars_card.append(&bars.area);
    let trend = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18)
        .margin_top(24).margin_bottom(24).margin_start(24).margin_end(24).build();
    trend.append(&trend_header);
    trend.append(&bars_card);
    let trend_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never)
        .child(&adw::Clamp::builder().maximum_size(1400).tightening_threshold(1400).child(&trend).build()).build();

    let stack = adw::ViewStack::new();
    stack.add_titled_with_icon(&paned, Some("overview"), "Kategorien", "hibiscus-analyzer-categories-symbolic");
    stack.add_titled_with_icon(&trend_scroll, Some("trend"), "Verlauf", "hibiscus-analyzer-trend-symbolic");
    let switcher = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).build();
    let switcher_bar = adw::ViewSwitcherBar::builder().stack(&stack).build();

    // ---- header bar ----
    let mode = adw::ToggleGroup::builder().css_classes(["mode-switch"]).build();
    mode.add(adw::Toggle::builder().name("out").label("Ausgaben").build());
    mode.add(adw::Toggle::builder().name("in").label("Einnahmen").build());
    mode.set_active_name(Some("out"));
    let sidebar_btn = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic").tooltip_text("Filter (F9)").build();
    let refresh_icon = gtk::Stack::new();
    refresh_icon.add_named(&gtk::Image::from_icon_name("view-refresh-symbolic"), Some("icon"));
    refresh_icon.add_named(&adw::Spinner::new(), Some("spinner"));
    let refresh = gtk::Button::builder().child(&refresh_icon).tooltip_text("Aus Hibiscus neu laden (Strg+R)").build();
    let menu = gio::Menu::new();
    menu.append(Some("Über Hibiscus Analyzer"), Some("win.about"));
    let menu_btn = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).primary(true).build();
    let title = gtk::Box::new(gtk::Orientation::Horizontal, 18); // tabs + mode switch, centred together
    title.append(&switcher);
    title.append(&mode);
    let headerbar = adw::HeaderBar::builder().title_widget(&title).build();
    headerbar.pack_start(&sidebar_btn);
    headerbar.pack_start(&refresh);
    headerbar.pack_end(&menu_btn);
    let content = adw::ToolbarView::new();
    content.add_top_bar(&headerbar);
    content.add_bottom_bar(&switcher_bar);
    content.set_content(Some(&stack));

    let split = adw::OverlaySplitView::builder().sidebar(&sidebar).content(&content)
        .min_sidebar_width(270.0).max_sidebar_width(330.0).build();
    split.bind_property("show-sidebar", &sidebar_btn, "active").bidirectional().sync_create().build();

    // ---- loading / error pages ----
    let page = |child: &gtk::Widget| {
        let tv = adw::ToolbarView::new();
        tv.add_top_bar(&adw::HeaderBar::new());
        tv.set_content(Some(child));
        tv
    };
    let loading = adw::StatusPage::builder().title("Lade Umsätze …").description("Die Hibiscus-Datenbank wird gelesen").build();
    loading.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&loading))));
    let retry = gtk::Button::builder().label("Erneut versuchen").halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    let error = adw::StatusPage::builder().icon_name("dialog-error-symbolic").title("Daten konnten nicht geladen werden").child(&retry).build();
    let root = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    root.add_named(&page(loading.upcast_ref()), Some("loading"));
    root.add_named(&page(error.upcast_ref()), Some("error"));
    root.add_named(&split, Some("main"));
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&root));

    let window = adw::ApplicationWindow::builder().application(application).title("Hibiscus – Ausgabenübersicht")
        .default_width(1440).default_height(980).width_request(520).height_request(480).content(&toasts).build();

    // responsive layout
    let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 1000sp").unwrap());
    bp.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(bp);
    let bp = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 760sp").unwrap());
    bp.add_setter(&split, "collapsed", Some(&true.to_value()));
    bp.add_setter(&header, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    bp.add_setter(&trend_header, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    bp.add_setter(&bars_top, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    bp.add_setter(&switcher, "visible", Some(&false.to_value())); // tabs move to the bottom bar
    bp.add_setter(&switcher_bar, "reveal", Some(&true.to_value()));
    bp.add_setter(&chart_box, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    window.add_breakpoint(bp);

    let app = Rc::new(App {
        ui: Ui {
            mode: mode.clone(), window, toasts, root, stack, error, refresh, refresh_icon, accounts, presets, dates, hide_none, h1, sub, kpis,
            crumbs, donut, legend, table_title, table_sum, table_stack, store, table, trend_sub, trend_kpis, trend_cat, bars,
        },
        state: RefCell::new(State {
            model: None, rows: vec![],
            filter: Filter { out: true, account: None, from: None, to: None, hide_none: false },
            preset: None, subs: true, focus: Focus::default(), slices: vec![], horizon: Some(12), trend_cat: ROOT, trend_cats: vec![], loading: false,
            shown: None, history: vec![], future: vec![],
        }),
        updating: Cell::new(false),
        render_queued: Cell::new(false),
    });

    // ---- signals ----
    let ui = &app.ui;
    let a = app.clone();
    mode.connect_active_name_notify(move |m| a.update(|s| {
        s.filter.out = m.active_name().as_deref() != Some("in");
        s.focus = Focus::default();
    }));
    let a = app.clone();
    ui.accounts.connect_selected_notify(move |row| a.update(|s| {
        let i = row.selected() as usize;
        s.filter.account = s.model.as_ref().and_then(|m| i.checked_sub(1).and_then(|i| m.accounts.get(i)).map(|acc| acc.id));
    }));
    let a = app.clone();
    horizon.connect_active_name_notify(move |h| a.update(|s| s.horizon = h.active_name().and_then(|n| n.parse().ok())));
    let a = app.clone();
    ui.trend_cat.connect_selected_notify(move |d| a.update(|s| s.trend_cat = s.trend_cats.get(d.selected() as usize).copied().unwrap_or(ROOT)));
    // click on a month: that month in the "Kategorien" tab (expenses, or income if a category is mostly income)
    let (a, m) = (app.clone(), mode.clone());
    ui.bars.connect_month(move |mo| {
        let today = Local::now().date_naive();
        let range = (Some(mo.start), Some((mo.start + Months::new(1) - Days::new(1)).min(today)));
        let cat = a.state.borrow().trend_cat;
        m.set_active_name(Some(if cat != ROOT && mo.inc > mo.out { "in" } else { "out" })); // resets the focus
        a.update(|s| {
            (s.filter.from, s.filter.to) = range;
            s.preset = Preset::ALL.into_iter().find(|p| p.range(today) == range); // e.g. "Dieser Monat"
            if let Some(model) = &s.model {
                s.focus = Focus::on(model, cat);
            }
        });
        a.ui.stack.set_visible_child_name("overview");
    });
    let a = app.clone();
    // the period filters and the mode switch only apply to the "Kategorien" tab
    let only_overview: [gtk::Widget; 4] = [mode.clone().upcast(), period_group.upcast(), date_group.upcast(), subs.clone().upcast()];
    ui.stack.connect_visible_child_name_notify(move |st| {
        let overview = st.visible_child_name().as_deref() == Some("overview");
        for w in &only_overview {
            w.set_sensitive(overview);
        }
        a.request_render();
    });
    let a = app.clone();
    ui.hide_none.connect_active_notify(move |r| a.update(|s| s.filter.hide_none = r.is_active()));
    let a = app.clone();
    subs.connect_active_notify(move |r| a.update(|s| s.subs = r.is_active()));
    for (p, row, _) in &ui.presets {
        let (a, p) = (app.clone(), *p);
        row.connect_activated(move |_| a.set_preset(p));
    }
    for (n, (btn, cal, clear)) in ui.dates.iter().enumerate() {
        let a = app.clone();
        cal.connect_day_selected(move |cal| {
            let d = cal.date();
            let d = NaiveDate::from_ymd_opt(d.year(), d.month() as u32, d.day_of_month() as u32);
            a.update(|s| set_date(s, n, d));
        });
        let (a, btn) = (app.clone(), btn.clone());
        clear.connect_clicked(move |_| {
            btn.popdown();
            a.update(|s| set_date(s, n, None));
        });
    }
    let a = app.clone();
    ui.donut.connect_slice(move |i| a.update(|s| if let Some(slice) = s.slices.get(i).cloned() { s.focus.click(&slice) }));
    let a = app.clone();
    ui.donut.connect_center(move || a.back());
    let a = app.clone();
    ui.legend.connect_row_activated(move |_, row| {
        let i = row.index() as usize;
        a.update(|s| if let Some(slice) = s.slices.get(i).cloned() { s.focus.click(&slice) });
    });
    let a = app.clone();
    ui.refresh.connect_clicked(move |_| a.load());
    let a = app.clone();
    retry.connect_clicked(move |_| a.load());
    let sm = adw::StyleManager::default();
    for prop in ["dark", "accent-color"] {
        let a = app.clone();
        sm.connect_notify_local(Some(prop), move |_, _| a.request_render());
    }

    // ---- actions + shortcuts ----
    let action = |name: &str, f: Box<dyn Fn()>| {
        let act = gio::SimpleAction::new(name, None);
        act.connect_activate(move |_, _| f());
        ui.window.add_action(&act);
    };
    let a = app.clone();
    action("refresh", Box::new(move || a.load()));
    let a = app.clone();
    action("back", Box::new(move || a.back()));
    let a = app.clone();
    action("history-back", Box::new(move || a.history_go(false)));
    let a = app.clone();
    action("history-forward", Box::new(move || a.history_go(true)));
    let mouse_nav = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
    let a = app.clone();
    mouse_nav.connect_pressed(move |g, _, _, _| {
        let forward = match g.current_button() { 8 => false, 9 => true, _ => return };
        g.set_state(gtk::EventSequenceState::Claimed);
        a.history_go(forward);
    });
    ui.window.add_controller(mouse_nav);
    let sp = split.clone();
    action("sidebar", Box::new(move || sp.set_show_sidebar(!sp.shows_sidebar())));
    let w = ui.window.clone();
    action("about", Box::new(move || {
        adw::AboutDialog::builder().application_name("Hibiscus Analyzer").application_icon(crate::APP_ID)
            .version(env!("CARGO_PKG_VERSION")).comments("Ausgaben- und Einnahmenübersicht für Hibiscus")
            .build().present(Some(&w));
    }));
    let w = ui.window.clone();
    action("close", Box::new(move || w.close()));
    application.set_accels_for_action("win.refresh", &["<Ctrl>r", "F5"]);
    application.set_accels_for_action("win.back", &["Escape"]);
    application.set_accels_for_action("win.history-back", &["<Alt>Left", "Back"]);
    application.set_accels_for_action("win.history-forward", &["<Alt>Right", "Forward"]);
    application.set_accels_for_action("win.sidebar", &["F9"]);
    application.set_accels_for_action("win.close", &["<Ctrl>w", "<Ctrl>q"]);

    ui.window.present();
    app.load();
    app
}

fn set_date(s: &mut State, n: usize, d: Option<NaiveDate>) {
    if n == 0 { s.filter.from = d } else { s.filter.to = d }
    s.preset = None;
}

fn build_columns(cv: &gtk::ColumnView) -> gtk::ColumnViewColumn {
    fn label(classes: &[&str], xalign: f32, max_chars: i32, lines: i32) -> gtk::Label {
        let l = gtk::Label::builder().xalign(xalign).css_classes(classes.to_vec()).build();
        if lines > 1 {
            l.set_wrap(true);
            l.set_wrap_mode(pango::WrapMode::WordChar);
            l.set_lines(lines);
        }
        if max_chars > 0 {
            l.set_ellipsize(pango::EllipsizeMode::End);
            l.set_max_width_chars(max_chars);
        }
        l
    }
    fn col(
        cv: &gtk::ColumnView, title: &str, width: i32, // -1: take the remaining space
        setup: impl Fn() -> gtk::Label + 'static,
        bind: impl Fn(&gtk::Label, &TxRow) + 'static,
        cmp: impl Fn(&TxRow, &TxRow) -> Ordering + 'static,
    ) -> gtk::ColumnViewColumn {
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(move |_, item| item.downcast_ref::<gtk::ListItem>().unwrap().set_child(Some(&setup())));
        f.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let obj = item.item().and_downcast::<glib::BoxedAnyObject>().unwrap();
            bind(&item.child().and_downcast::<gtk::Label>().unwrap(), &obj.borrow::<TxRow>());
        });
        let row = |o: &glib::Object| o.downcast_ref::<glib::BoxedAnyObject>().unwrap().clone();
        let sorter = gtk::CustomSorter::new(move |a, b| cmp(&row(a).borrow::<TxRow>(), &row(b).borrow::<TxRow>()).into());
        let c = gtk::ColumnViewColumn::builder().title(title).factory(&f).sorter(&sorter).expand(width < 0).fixed_width(width).resizable(true).build();
        cv.append_column(&c);
        c
    }

    let date = col(cv, "Datum", 110, || label(&["dim-label", "numeric"], 0.0, 0, 1),
        |l, r| l.set_label(&r.date_s), |a, b| a.date.cmp(&b.date));
    col(cv, "Konto", 150, || label(&[], 0.0, 18, 1),
        |l, r| l.set_label(&r.acc), |a, b| a.acc.cmp(&b.acc));
    col(cv, "Gegenkonto", 260, || label(&["tx-name"], 0.0, 28, 2),
        |l, r| { l.set_label(&r.name); l.set_tooltip_text(Some(&r.name)); }, |a, b| a.name.cmp(&b.name));
    col(cv, "Verwendungszweck", -1, || label(&["dim-label"], 0.0, 60, 2),
        |l, r| { l.set_label(&r.zweck); l.set_tooltip_text(Some(&r.zweck)); }, |a, b| a.zweck.cmp(&b.zweck));
    col(cv, "Kategorie", 190, || { let l = label(&["tag"], 0.0, 24, 1); l.set_halign(gtk::Align::Start); l },
        |l, r| {
            l.set_markup(&format!("<span foreground=\"{}\" size=\"130%\">●</span> {}", r.color, glib::markup_escape_text(&r.cat)));
            l.set_tooltip_text(Some(&r.cat_path));
        },
        |a, b| a.cat_path.cmp(&b.cat_path));
    col(cv, "Betrag", 120, || label(&["amount", "numeric"], 1.0, 0, 1),
        |l, r| {
            l.set_label(&fmt::eur(r.amt));
            l.set_css_classes(&["amount", "numeric", if r.amt < 0.0 { "error" } else { "success" }]);
        },
        |a, b| a.amt.total_cmp(&b.amt));
    date
}

impl App {
    /// Change state from a signal handler and schedule a re-render.
    fn update(self: &Rc<Self>, f: impl FnOnce(&mut State)) {
        if self.updating.get() {
            return;
        }
        f(&mut self.state.borrow_mut());
        self.request_render();
    }

    fn back(self: &Rc<Self>) {
        let mut s = self.state.borrow_mut();
        let Some(m) = s.model.clone() else { return };
        if s.focus.back(&m) {
            drop(s);
            self.request_render();
        }
    }

    /// Restore the view before (or, after going back, after) the current one: tab, mode, period, drill-down.
    fn history_go(self: &Rc<Self>, forward: bool) {
        let mut guard = self.state.borrow_mut();
        let s = &mut *guard; // to borrow its fields separately
        let (from, to) = if forward { (&mut s.future, &mut s.history) } else { (&mut s.history, &mut s.future) };
        let Some(n) = from.pop() else { return };
        to.extend(s.shown);
        (s.filter.out, s.filter.from, s.filter.to, s.preset, s.focus, s.trend_cat) = (n.out, n.from, n.to, n.preset, n.focus, n.trend_cat);
        s.shown = Some(n); // so render() doesn't record this as a new step
        drop(guard);
        self.updating.set(true); // mode switch handler would reset the focus
        self.ui.mode.set_active_name(Some(if n.out { "out" } else { "in" }));
        self.updating.set(false);
        self.ui.stack.set_visible_child_name(if n.trend { "trend" } else { "overview" });
        self.request_render();
    }

    fn set_preset(self: &Rc<Self>, p: Preset) {
        self.update(|s| {
            (s.filter.from, s.filter.to) = p.range(Local::now().date_naive());
            s.preset = Some(p);
        });
    }

    /// Coalesce renders and run them outside of signal emission (widgets get rebuilt).
    fn request_render(self: &Rc<Self>) {
        if !self.render_queued.replace(true) {
            let a = self.clone();
            glib::idle_add_local_once(move || {
                a.render_queued.set(false);
                a.render();
            });
        }
    }

    fn load(self: &Rc<Self>) {
        let first = {
            let mut s = self.state.borrow_mut();
            if s.loading {
                return;
            }
            s.loading = true;
            s.model.is_none()
        };
        if first {
            self.ui.root.set_visible_child_name("loading");
        }
        self.ui.refresh.set_sensitive(false);
        self.ui.refresh_icon.set_visible_child_name("spinner");
        let a = self.clone();
        glib::spawn_future_local(async move {
            let res = a.fetch().await;
            a.state.borrow_mut().loading = false;
            a.ui.refresh.set_sensitive(true);
            a.ui.refresh_icon.set_visible_child_name("icon");
            match res {
                Ok(model) => {
                    a.set_model(model);
                    if first {
                        a.set_preset(Preset::ThisMonth);
                    } else {
                        a.ui.toasts.add_toast(adw::Toast::new("Daten aktualisiert"));
                    }
                    a.ui.root.set_visible_child_name("main");
                }
                Err(e) if first => {
                    a.ui.error.set_description(Some(&glib::markup_escape_text(&e)));
                    a.ui.root.set_visible_child_name("error");
                }
                Err(e) => {
                    eprintln!("{e}");
                    a.ui.toasts.add_toast(adw::Toast::builder().title(format!("Aktualisieren fehlgeschlagen: {}", e.lines().next().unwrap_or(""))).timeout(8).build());
                }
            }
        });
    }

    /// Loads with the password from the keyring or a dialog. Asks again
    /// while H2 rejects it; a typed password that works is stored in the keyring.
    async fn fetch(self: &Rc<Self>) -> Result<Model, String> {
        let run = |pw: String| async move {
            gio::spawn_blocking(move || data::load(pw)).await.unwrap_or_else(|_| Err("Exporter abgestürzt".into()))
        };
        let mut pw = secret::get().await.unwrap_or_else(|e| {
            eprintln!("{e}");
            None
        });
        let mut wrong = false;
        loop {
            let typed = pw.is_none();
            let p = match pw.take() {
                Some(p) => p,
                None => self.ask_password(wrong).await.ok_or("Kein Datenbank-Passwort eingegeben")?,
            };
            match run(p.clone()).await {
                Err(e) if e == data::WRONG_PASSWORD => wrong = true,
                Ok(m) if typed => {
                    if let Err(e) = secret::store(&p).await {
                        eprintln!("{e}");
                        self.ui.toasts.add_toast(adw::Toast::builder().title("Passwort konnte nicht im Schlüsselbund gespeichert werden").timeout(8).build());
                    }
                    return Ok(m);
                }
                r => return r,
            }
        }
    }

    async fn ask_password(&self, wrong: bool) -> Option<String> {
        let entry = adw::PasswordEntryRow::builder().title("Passwort").activates_default(true).build();
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        list.append(&entry);
        let body = if wrong { "Das Passwort ist falsch." } else { "Es wird im Schlüsselbund gespeichert." };
        let d = adw::AlertDialog::builder().heading("Passwort der Hibiscus-Datenbank").body(body).extra_child(&list)
            .focus_widget(&entry).default_response("ok").close_response("cancel").build();
        d.add_responses(&[("cancel", "Abbrechen"), ("ok", "Entsperren")]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_response_enabled("ok", false);
        let weak = d.downgrade();
        entry.connect_changed(move |e| if let Some(d) = weak.upgrade() { d.set_response_enabled("ok", !e.text().is_empty()) });
        (d.choose_future(Some(&self.ui.window)).await == "ok").then(|| entry.text().into())
    }

    fn set_model(self: &Rc<Self>, m: Model) {
        let rows = m.tx.iter().map(|t| {
            let c = &m.cats[t.cat];
            glib::BoxedAnyObject::new(TxRow {
                date: t.date, date_s: fmt::date(t.date), acc: m.account_name(t.acc).into(), name: t.name.clone(),
                zweck: t.zweck.clone(), cat: c.name.clone(), cat_path: c.path.clone(), color: c.base.hex(), amt: t.amt,
            })
        }).collect();
        let mut names = vec!["Alle Konten"];
        names.extend(m.accounts.iter().map(|a| a.name.as_str()));
        let mut trend_cats: Vec<usize> = (0..m.cats.len()).collect();
        trend_cats.sort_by(|&a, &b| m.cats[a].path.cmp(&m.cats[b].path)); // ROOT has an empty path: first
        let cat_names: Vec<&str> = trend_cats.iter().map(|&c| if c == ROOT { m.cats[c].name.as_str() } else { m.cats[c].path.as_str() }).collect();
        let mut s = self.state.borrow_mut();
        let keep = s.filter.account.and_then(|id| m.accounts.iter().position(|a| a.id == id));
        s.filter.account = keep.map(|i| m.accounts[i].id);
        self.updating.set(true);
        self.ui.accounts.set_model(Some(&gtk::StringList::new(&names)));
        self.ui.accounts.set_selected(keep.map_or(0, |i| i as u32 + 1));
        self.ui.trend_cat.set_model(Some(&gtk::StringList::new(&cat_names)));
        self.updating.set(false);
        s.focus = Focus::default(); // category indices may have changed
        s.trend_cat = ROOT;
        s.trend_cats = trend_cats;
        s.history.clear();
        s.future.clear();
        s.shown = None;
        s.rows = rows;
        s.model = Some(Rc::new(m));
        drop(s);
        self.request_render();
    }

    fn render(self: &Rc<Self>) {
        let mut s = self.state.borrow_mut();
        let Some(m) = s.model.clone() else { return };
        let (filter, subs) = (s.filter.clone(), s.subs);
        let r = report::compute(&m, &filter, &mut s.focus, subs);
        let focus = s.focus;
        let trend_tab = self.ui.stack.visible_child_name().as_deref() == Some("trend");
        let nav = Nav { trend: trend_tab, out: filter.out, from: filter.from, to: filter.to, preset: s.preset, focus, trend_cat: s.trend_cat };
        if let Some(prev) = s.shown.replace(nav) && prev != nav {
            s.history.push(prev);
            s.future.clear(); // a new step, like following a link in a browser
        }
        s.slices = r.slices.clone();
        let rows: Vec<glib::BoxedAnyObject> = r.rows.iter().map(|&i| s.rows[i].clone()).collect();
        let (preset, horizon, trend_cat) = (s.preset, s.horizon, s.trend_cat);
        let trend_cat_pos = s.trend_cats.iter().position(|&c| c == trend_cat).unwrap_or(0);
        drop(s);
        let today = Local::now().date_naive();
        let from = horizon.map(|n| NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap() - Months::new(n - 1));
        let months = report::monthly(&m, &Filter { from, to: Some(today), ..filter.clone() }, trend_cat);

        self.updating.set(true);
        let ui = &self.ui;
        let out = filter.out;

        // header + KPIs
        let title = if out { "Ausgabenübersicht" } else { "Einnahmenübersicht" };
        ui.h1.set_label(title);
        ui.window.set_title(Some(&format!("Hibiscus – {}", if trend_tab { "Monatsverlauf" } else { title })));
        ui.kpis[0].0.set_label(&(if out { "Ausgaben" } else { "Einnahmen" }).to_uppercase());
        ui.kpis[0].1.set_label(&fmt::eur(r.total));
        ui.kpis[1].1.set_label(&fmt::count(r.tx_count));
        ui.kpis[2].1.set_label(&fmt::eur(r.per_month));
        let data_info = format!("{} Konten · Daten bis {}", m.accounts.len(), m.tx.first().map_or("–".into(), |t| fmt::date(t.date)));
        let mut sub = data_info.clone();
        if let Some((a, b)) = r.period {
            sub += &format!(" · Zeitraum {} – {}", fmt::date(a), fmt::date(b));
        }
        ui.sub.set_label(&sub);

        // "Verlauf" tab
        let (inc, exp) = months.iter().fold((0.0, 0.0), |(i, o), mo| (i + mo.inc, o + mo.out));
        ui.trend_kpis[0].set_label(&fmt::eur(inc));
        ui.trend_kpis[1].set_label(&fmt::eur(exp));
        ui.trend_kpis[2].set_label(&fmt::eur(inc - exp));
        ui.trend_kpis[2].set_css_classes(&["kpi-value", "numeric", if inc < exp { "error" } else { "success" }]);
        let mut sub = data_info;
        if let (Some(a), Some(b)) = (months.first(), months.last()) {
            sub += &format!(" · {} – {} · Ø\u{a0}Saldo {}\u{a0}pro\u{a0}Monat", fmt::month(a.start), fmt::month(b.start), fmt::eur((inc - exp) / months.len() as f64));
        }
        ui.trend_sub.set_label(&sub);
        ui.trend_cat.set_selected(trend_cat_pos as u32);
        ui.bars.set(months);

        // sidebar state
        for (p, _, check) in &ui.presets {
            check.set_visible(preset == Some(*p));
        }
        for ((btn, cal, _), d) in ui.dates.iter().zip([filter.from, filter.to]) {
            btn.set_label(&d.map_or("Offen".into(), fmt::date));
            if let Some(d) = d
                && let Ok(dt) = glib::DateTime::from_local(d.year(), d.month() as i32, d.day() as i32, 0, 0, 0.0)
            {
                cal.select_day(&dt);
            }
        }

        // donut
        let drill_hint = |s: &Slice| if s.drillable { "<span alpha=\"70%\">Klicken zum Öffnen</span>" } else { "" };
        // e.g. "700 € − 430 € erstattet" when refunds were netted out
        let back_note = |s: &Slice| if s.back > 0.0 {
            format!("{} − {} {}\n", fmt::eur(s.v + s.back), fmt::eur(s.back), if out { "erstattet" } else { "zurückgebucht" })
        } else { String::new() };
        let slices = r.slices.iter().map(|s| DonutSlice {
            v: s.v, col: s.col,
            tip: format!("<b>{}</b>\n{} · {}\n{}{}", glib::markup_escape_text(&s.label), fmt::eur(s.v), fmt::pct(s.v, r.sum), back_note(s), drill_hint(s)).trim_end().into(),
        }).collect();
        let sel = r.slices.iter().position(|s| focus.is_sel(s));
        let hint = if focus.sel.is_some() { "✕ Auswahl aufheben" } else if focus.node != ROOT { "↑ eine Ebene zurück" } else { "" };
        let pct = if r.sum > 0.0 { fmt::pct(r.sel_total, r.sum) } else { String::new() };
        ui.donut.set(slices, sel, [fmt::trunc(&r.sel_name, 26), fmt::eur(r.sel_total), pct, hint.into()], !hint.is_empty());

        // legend
        ui.legend.remove_all();
        let max = r.slices.iter().map(|s| s.v).fold(0.0, f64::max);
        for (i, s) in r.slices.iter().enumerate() {
            ui.legend.append(&legend_row(s, max, r.sum, &back_note(s)));
            if sel == Some(i) {
                ui.legend.select_row(ui.legend.row_at_index(i as i32).as_ref());
            }
        }

        // breadcrumbs
        while let Some(c) = ui.crumbs.first_child() {
            ui.crumbs.remove(&c);
        }
        let mut chain = vec![focus.node];
        while let Some(up) = m.cats[*chain.last().unwrap()].up {
            chain.push(up);
        }
        chain.reverse();
        for (i, &c) in chain.iter().enumerate() {
            if i + 1 == chain.len() {
                ui.crumbs.append(&gtk::Label::builder().label(&m.cats[c].name).css_classes(["crumb-current"]).margin_start(6).build());
            } else {
                let b = gtk::Button::builder().label(&m.cats[c].name).css_classes(["flat", "crumb"]).build();
                let a = self.clone();
                b.connect_clicked(move |_| a.update(|s| s.focus = Focus { node: c, ..Focus::default() }));
                ui.crumbs.append(&b);
                ui.crumbs.append(&gtk::Label::builder().label("›").css_classes(["dim-label"]).build());
            }
        }

        // table
        ui.table_title.set_label(&format!("{} · {} Umsätze", r.scope_name, fmt::count(rows.len())));
        ui.table_sum.set_label(&fmt::eur(r.rows_sum));
        ui.table_sum.set_css_classes(&["table-sum", "numeric", if r.rows_sum < 0.0 { "error" } else { "success" }]);
        ui.table_stack.set_visible_child_name(if rows.is_empty() { "empty" } else { "rows" });
        ui.store.splice(0, ui.store.n_items(), &rows);
        if !rows.is_empty() {
            ui.table.scroll_to(0, None, gtk::ListScrollFlags::NONE, None);
        }
        self.updating.set(false);
    }
}

fn legend_row(s: &Slice, max: f64, sum: f64, note: &str) -> gtk::ListBoxRow {
    let col = s.col;
    let dot = gtk::DrawingArea::builder().content_width(12).content_height(12).valign(gtk::Align::Center).build();
    dot.set_draw_func(move |_, cr, w, h| {
        let (r, g, b) = col.rgb_f();
        cr.set_source_rgb(r, g, b);
        rounded(cr, 0.0, 0.0, w as f64, h as f64, 4.0);
        let _ = cr.fill();
    });
    let more = if s.drillable { " <span alpha=\"55%\">›</span>" } else { "" };
    let name = gtk::Label::builder().use_markup(true).label(format!("{}{more}", glib::markup_escape_text(&s.label)))
        .xalign(0.0).hexpand(true).ellipsize(pango::EllipsizeMode::End).css_classes(["legend-name"]).build();
    let value = gtk::Label::builder().label(fmt::eur(s.v)).xalign(1.0).css_classes(["numeric"]).build();
    let pct = gtk::Label::builder().label(fmt::pct(s.v, sum)).xalign(1.0).width_chars(7).css_classes(["numeric", "dim-label", "caption"]).build();
    let frac = if max > 0.0 { s.v / max } else { 0.0 };
    let bar = gtk::DrawingArea::builder().content_height(4).hexpand(true).build();
    bar.set_draw_func(move |w, cr, width, h| {
        let fg = w.color();
        cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.08);
        rounded(cr, 0.0, 0.0, width as f64, h as f64, h as f64 / 2.0);
        let _ = cr.fill();
        let (r, g, b) = col.rgb_f();
        cr.set_source_rgb(r, g, b);
        rounded(cr, 0.0, 0.0, (width as f64 * frac).max(h as f64), h as f64, h as f64 / 2.0);
        let _ = cr.fill();
    });
    let grid = gtk::Grid::builder().column_spacing(10).row_spacing(4).build();
    grid.attach(&dot, 0, 0, 1, 1);
    grid.attach(&name, 1, 0, 1, 1);
    grid.attach(&value, 2, 0, 1, 1);
    grid.attach(&pct, 3, 0, 1, 1);
    grid.attach(&bar, 1, 1, 3, 1);
    gtk::ListBoxRow::builder().child(&grid).tooltip_text(format!("{note}{}", if s.drillable { "Klicken zum Öffnen" } else { "Klicken zum Auswählen" })).build()
}

pub fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::PI;
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}
