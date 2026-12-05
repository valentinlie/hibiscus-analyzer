import java.nio.file.*;
import java.sql.*;
import java.util.*;
import java.util.regex.Pattern;

/**
 * Reads a *copy* of the Hibiscus H2 database and writes a self-contained HTML
 * drill-down donut report. Category assignment mirrors Hibiscus 2.12
 * (UmsatzImpl.getUmsatzTyp / UmsatzTypImpl.matches).
 *
 * Usage: java -cp h2-1.4.199-fork.jar HibiscusAnalyzer.java <template.html> <out.html>
 *        java -cp h2-1.4.199-fork.jar HibiscusAnalyzer.java --json   (JSON to stdout, used by the GTK app)
 * Env:   HIBISCUS_DB_PASSWORD
 */
public class HibiscusAnalyzer {
  static final Path DB = Path.of(System.getProperty("user.home"), ".jameica/hibiscus/h2db/hibiscus.mv.db");
  static final boolean IGNORE_WS = true; // Hibiscus default of "search.ignore.whitespace"

  record Konto(String id, String name, String kategorie) {}
  record Cat(String id, String name, String parent, int typ, String pattern, boolean regex,
             String kontoId, String kontoKat, String color, boolean skip) {}

  public static void main(String[] a) throws Exception {
    boolean jsonOut = a.length == 1 && a[0].equals("--json");
    if (!jsonOut && a.length != 2) {
      System.err.println("usage: HibiscusAnalyzer <template.html> <out.html> | --json");
      System.exit(2);
    }
    String pw = System.getenv("HIBISCUS_DB_PASSWORD");
    if (pw == null || pw.isBlank()) throw new IllegalStateException("HIBISCUS_DB_PASSWORD not set");
    Path tmp = Files.createTempDirectory("hibanalyzer"); // owner-only perms
    try {
      Files.copy(DB, tmp.resolve("hibiscus.mv.db"));
      String url = "jdbc:h2:" + tmp.resolve("hibiscus") + ";CIPHER=AES;ACCESS_MODE_DATA=r";
      String json;
      try (Connection c = DriverManager.getConnection(url, "hibiscus", pw)) { json = load(c); }
      if (jsonOut) { System.out.write(json.getBytes(java.nio.charset.StandardCharsets.UTF_8)); System.out.flush(); return; }
      String html = Files.readString(Path.of(a[0])).replace("/*DATA*/null", json);
      Path out = Path.of(a[1]);
      Files.writeString(out, html);
      try { Files.setPosixFilePermissions(out, java.nio.file.attribute.PosixFilePermissions.fromString("rw-------")); } catch (Exception ignored) {}
      System.out.println("written: " + out.toAbsolutePath());
    } finally {
      try (var s = Files.walk(tmp)) { s.sorted(Comparator.reverseOrder()).forEach(p -> p.toFile().delete()); }
    }
  }

  static String load(Connection c) throws SQLException {
    Map<String, Konto> konten = new LinkedHashMap<>();
    try (ResultSet r = c.createStatement().executeQuery("select id, bezeichnung, kontonummer, kategorie from konto order by id")) {
      while (r.next()) {
        String name = Objects.requireNonNullElse(r.getString(2), r.getString(3));
        konten.put(r.getString(1), new Konto(r.getString(1), name, r.getString(4)));
      }
    }
    // Hibiscus loads categories "ORDER BY COALESCE(nummer,''),name" into a HashMap keyed by ID
    // and iterates its values() -> same structure here gives the same first-match order.
    Map<String, Cat> cats = new HashMap<>();
    try (ResultSet r = c.createStatement().executeQuery(
        "select id, name, parent_id, umsatztyp, pattern, isregex, konto_id, konto_kategorie, color, customcolor, flags " +
        "from umsatztyp order by coalesce(nummer,''), name")) {
      while (r.next()) {
        int typ = r.getObject(4) == null ? 2 : r.getInt(4);
        String color = r.getInt(10) == 1 ? r.getString(9) : null;
        cats.put(r.getString(1), new Cat(r.getString(1), r.getString(2), r.getString(3), typ, r.getString(5),
            r.getInt(6) == 1, r.getString(7), r.getString(8), color, (r.getInt(11) & 1) != 0)); // FLAG_SKIP_REPORTS
      }
    }

    StringBuilder tx = new StringBuilder();
    try (ResultSet r = c.createStatement().executeQuery(
        "select id, konto_id, datum, betrag, umsatztyp_id, empfaenger_name, empfaenger_name2, empfaenger_konto, " +
        "zweck, zweck2, zweck3, kommentar, art, purposecode, customerref, endtoendid, mandateid, creditorid, flags " +
        "from umsatz order by datum desc, id desc")) {
      while (r.next()) {
        if ((r.getInt(19) & 2) != 0) continue; // skip pending ("vorgemerkt") entries
        List<String> zw = new ArrayList<>();
        for (String s : new String[]{r.getString(9), r.getString(10)}) if (s != null && !s.isBlank()) zw.add(s.trim());
        if (r.getString(11) != null) for (String s : r.getString(11).split("\n")) if (!s.isBlank()) zw.add(s.trim());
        String id = r.getString(1), kontoId = r.getString(2);
        double betrag = r.getDouble(4);
        String catId = r.getString(5);
        if (catId == null) {
          String[] f = {String.join("", zw), t(r.getString(6)), t(r.getString(7)), t(r.getString(8)), t(r.getString(12)),
              t(r.getString(13)), t(r.getString(14)), t(r.getString(15)), t(r.getString(16)), t(r.getString(17)),
              t(r.getString(18)), id};
          for (Cat cat : cats.values()) if (matches(cat, betrag, konten.get(kontoId), f)) { catId = cat.id; break; }
        }
        if (catId != null && cats.get(catId).skip) continue; // "In Auswertungen ignorieren" (only the direct category, like Hibiscus)
        if (tx.length() > 0) tx.append(',');
        String name = t(r.getString(6)) + (t(r.getString(7)).isEmpty() ? "" : " " + t(r.getString(7)));
        tx.append('[').append(id).append(',').append(kontoId).append(',').append(q(r.getString(3))).append(',')
          .append(betrag).append(',').append(catId == null ? "null" : catId).append(',').append(q(name)).append(',')
          .append(q(String.join(" ", zw))).append(']');
      }
    }

    StringBuilder sb = new StringBuilder("{\"accounts\":[");
    StringJoiner j = new StringJoiner(",");
    for (Konto k : konten.values()) j.add("{\"id\":" + k.id + ",\"name\":" + q(k.name) + "}");
    sb.append(j).append("],\"cats\":[");
    j = new StringJoiner(",");
    for (Cat k : cats.values())
      j.add("{\"id\":" + k.id + ",\"name\":" + q(k.name) + ",\"parent\":" + (k.parent == null ? "null" : k.parent) + ",\"color\":" + q(k.color) + "}");
    return sb.append(j).append("],\"tx\":[").append(tx).append("]}").toString();
  }

  /** Port of UmsatzTypImpl.matches(Umsatz) for not-yet-assigned transactions. */
  static boolean matches(Cat c, double betrag, Konto k, String[] f) {
    if (betrag != 0 && ((betrag < 0 && c.typ == 1) || (betrag > 0 && c.typ == 0))) return false;
    if (c.kontoId != null) { if (k == null || !c.kontoId.equals(k.id)) return false; }
    else if (c.kontoKat != null && !c.kontoKat.isEmpty()) { if (k == null || !c.kontoKat.equals(k.kategorie)) return false; }
    if (c.pattern == null || c.pattern.trim().isEmpty()) return false;

    if (c.regex) {
      Pattern p = Pattern.compile(c.pattern, Pattern.CASE_INSENSITIVE);
      for (String s : f) if (p.matcher(s).matches()) return true;
      return p.matcher(String.join(" ", f)).matches();
    }
    String[] l = new String[f.length];
    for (int i = 0; i < f.length; i++) l[i] = f[i].toLowerCase();
    if (IGNORE_WS) for (int i = 0; i < 3; i++) l[i] = l[i].replaceAll("\\s", "");
    for (String term : c.pattern.toLowerCase().split("(?<!\\\\),")) {
      term = term.trim().replace("\\", "");
      if (IGNORE_WS) term = term.replaceAll("\\s", "");
      if (term.isEmpty()) continue;
      for (int i = 0; i < l.length - 1; i++) if (l[i].contains(term)) return true;
      if (l[l.length - 1].equals(term)) return true;
    }
    return false;
  }

  static String t(String s) { return s == null ? "" : s.trim(); }

  static String q(String s) {
    if (s == null) return "null";
    StringBuilder b = new StringBuilder("\"");
    for (char ch : s.toCharArray()) {
      if (ch == '"' || ch == '\\') b.append('\\').append(ch);
      else if (ch < 0x20 || ch == '<' || ch == '>' || ch == '&') b.append(String.format("\\u%04x", (int) ch));
      else b.append(ch);
    }
    return b.append('"').toString();
  }
}
