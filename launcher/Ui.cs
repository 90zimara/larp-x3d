// The launcher's look and its settings file, taken over from DILIH's launcher (DropItLikeItsHot,
// launcher\Launcher.cs: the theme, the custom-drawn controls, the options rows and launcher.ini) with
// only the names of DILIH and its switches taken out. Launcher.cs is what is larp's.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

namespace Larp
{
    // launcher.ini (%LOCALAPPDATA%\larp-launcher; LARP_LAUNCHER_DIR puts it elsewhere, for tests): key=value lines; in a value a line break is written as \n, a backslash as two.
    class Store
    {
        public static readonly string Dir = Environment.GetEnvironmentVariable("LARP_LAUNCHER_DIR")
            ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "larp-launcher");
        public static readonly string LogDir = Path.Combine(Dir, "logs");
        readonly Dictionary<string, string> values = new Dictionary<string, string>();
        // The keys this launcher set since it last read or wrote the file, and the file's time then. When another
        // program wrote the file meanwhile (another copy of the launcher),
        // Save reads it again and puts only these keys over it, so what the other program wrote stays (before,
        // the launcher's copy, read at its start, replaced it when the window closed).
        readonly Dictionary<string, bool> changed = new Dictionary<string, bool>();
        DateTime written = DateTime.MinValue;
        static string File_ { get { return Path.Combine(Dir, "launcher.ini"); } }

        public static Store Load()
        {
            Store s = new Store();
            s.written = WriteTime();
            Read(s.values);
            return s;
        }

        // The file's last write (MinValue: no file).
        static DateTime WriteTime()
        {
            try { return File.Exists(File_) ? File.GetLastWriteTimeUtc(File_) : DateTime.MinValue; }
            catch (Exception) { return DateTime.MinValue; }
        }

        // The file's keys into `into`; false when it could not be read.
        static bool Read(Dictionary<string, string> into)
        {
            try
            {
                foreach (string line in File.ReadAllLines(File_, Encoding.UTF8))
                {
                    int eq = line.IndexOf('=');
                    if (eq > 0) into[line.Substring(0, eq)] = Unescape(line.Substring(eq + 1));
                }
                return true;
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return false;
        }

        // \\ is a backslash, \n a line break (a path may hold "\n" itself).
        static string Unescape(string v)
        {
            StringBuilder b = new StringBuilder(v.Length);
            for (int i = 0; i < v.Length; i++)
            {
                if (v[i] == '\\' && i + 1 < v.Length) { i++; b.Append(v[i] == 'n' ? '\n' : v[i]); }
                else b.Append(v[i]);
            }
            return b.ToString();
        }

        public string Get(string key, string otherwise)
        {
            string v;
            return values.TryGetValue(key, out v) ? v : otherwise;
        }

        public bool Has(string key) { return values.ContainsKey(key); }

        public void Set(string key, string value)
        {
            value = value ?? "";
            string was;
            if (values.TryGetValue(key, out was) && was == value) return;
            values[key] = value;
            changed[key] = true;
        }

        public void Save()
        {
            try
            {
                Directory.CreateDirectory(Dir);
                Dictionary<string, string> disk = new Dictionary<string, string>();
                DateTime now = WriteTime();
                if (now != written && now != DateTime.MinValue && Read(disk))
                {
                    foreach (string key in changed.Keys) disk[key] = values[key];
                    values.Clear();
                    foreach (KeyValuePair<string, string> p in disk) values[p.Key] = p.Value;
                }
                List<string> lines = new List<string>();
                foreach (KeyValuePair<string, string> p in values) lines.Add(p.Key + "=" + p.Value.Replace("\r", "").Replace("\\", "\\\\").Replace("\n", "\\n"));
                lines.Sort(StringComparer.Ordinal);
                File.WriteAllLines(File_, lines.ToArray(), new UTF8Encoding(false));
                written = WriteTime();
                changed.Clear();
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    // Where a row is shown: the page of the window's sidebar it is on.
    enum Group { Game, Display, Upscaling, FrameGen, Picture, Controls, Keyboard, Advanced }

    // A row's control: a drop-down list, the values side by side, or a slider over them.
    enum Kind { List, Segments, Slider }

    // One row: a setting and the values it offers. Ini or Env says where larp reads it; a row with
    // neither is used by the launcher itself (console, window, display, priority, precompile).
    class Opt
    {
        public Group Group;
        public string Key, Label, Otherwise, Hint;
        public string[] Values, Names;
        public string Ini;      // its key in the game's settings.ini, which the F10 menu also changes (null: not there)
        public string[] Inis;   // or several keys of settings.ini that the row sets together (null: not such a row)
        public string[][] Presets;   // with Inis: the keys' texts for each of Values (a null entry: the keys are left alone)
        public string Env;      // the variable larp reads it from (null: none)
        public string[] Sets;   // the variable's text for each of Values (null: the value itself; a null entry: not set)
        public string Disabled; // why the row is greyed out and not used (null: it is not)
        public string Held;     // the one value a player's run offers and runs at, the others held back until DEV=1 is in Further switches (null: every value)
        public string HeldWhy;  // with Held: why, the greyed-out row's tooltip
        public Kind Kind;
        public string[] Notes;  // a line about each value, shown in the open list (null, or a null entry: none)
        public string[] Tags;   // a word beside each value ("RTX 50"); a list also tags the default (null: none)
        public Func<Store, string[]> NamesFor;   // names that depend on another row's value (null: Names stay)
        public Func<string, bool> Takes;   // a value outside Values the row also keeps (resolution's own WxH; null: none)
        public Func<string, string> Custom;   // asks for such a value when "custom" is picked: the new one, or null (kept)
        public string[] PlayerValues;   // with some values locked in a player's run: the ones it takes (null: every value)
        public string Mode;     // the Controls page's mode it is shown in (Settings.ShownIn): "pad" for Controller only (null: either; Group.Keyboard's rows: Keyboard & Mouse only)
        public Opt(Group group, string key, string label, string otherwise, string[] values, string[] names, string hint)
        {
            Group = group; Key = key; Label = label; Otherwise = otherwise; Values = values; Names = names; Hint = hint;
            Kind = values.Length == 2 ? Kind.Segments : Kind.List;
        }

        // The row's value: the stored one if the list has it, else the default; a held row's Held, unless DEV=1
        // is in Further switches. What the list shows and what a run gets both come from here.
        public string Of(Store s)
        {
            bool dev = Settings.Dev(s);
            if (Held != null && !dev) return Held;
            string v = s.Get(Key, Otherwise);
            return Has(v) && Offers(v, dev) ? v : Otherwise;
        }

        // Locked in a player's run, so a player cannot change it: held to one value (Held: the launcher's mirror of
        // what larp holds in a player's run; since the console defaults larp-game settings.rs holds no settings.ini
        // value back, which the launcher tests check) or a list of one value (Screen gradient, held On for #203).
        // Shown only in Developer mode (DEV=1), owner for 1.3: "if there is a locked setting dont advertise it unless
        // in dev mode".
        public bool Locked { get { return Held != null || Values.Length == 1; } }

        // Whether `v` is offered: every value in Developer mode, else those of PlayerValues (null: all).
        public bool Offers(string v, bool dev)
        {
            return dev || PlayerValues == null || Array.IndexOf(PlayerValues, v) >= 0 || (Takes != null && Takes(v));
        }

        // The row as it is shown: null when it is locked and Developer mode is off; with some values locked, a
        // copy offering only the others; else the row itself. No hint or greyed entry says what is left out.
        public Opt Shown(bool dev)
        {
            if (dev) return this;
            if (Locked) return null;
            if (PlayerValues == null) return this;
            List<int> keep = new List<int>();
            for (int n = 0; n < Values.Length; n++) if (Offers(Values[n], false)) keep.Add(n);
            if (keep.Count == Values.Length) return this;
            if (keep.Count <= 1) return null;
            Func<string[], string[]> only = a => a == null ? null : keep.ConvertAll(n => a[n]).ToArray();
            Opt full = this;
            Opt o = new Opt(Group, Key, Label, Otherwise, only(Values), only(Names), Hint);
            o.Ini = Ini; o.Inis = Inis; o.Env = Env; o.Sets = only(Sets); o.Disabled = Disabled; o.HeldWhy = HeldWhy;
            o.Kind = Kind == Kind.Segments && keep.Count > 3 ? Kind.List : Kind; o.Notes = only(Notes); o.Tags = only(Tags);
            o.Presets = Presets == null ? null : keep.ConvertAll(n => Presets[n]).ToArray();
            o.NamesFor = NamesFor == null ? null : (Func<Store, string[]>)(st => only(full.NamesFor(st)));
            o.Takes = Takes; o.Custom = Custom; o.PlayerValues = PlayerValues;
            return o;
        }

        // Whether the row keeps `v`: one of its values, or one it Takes.
        public bool Has(string v)
        {
            return Array.IndexOf(Values, v) >= 0 || (Takes != null && Takes(v));
        }
    }

    static class Scaling
    {
        static readonly float screen = ScreenDpi();
        public static readonly float Dpi = TestDpi() > 0 ? TestDpi() : screen;

        static float ScreenDpi()
        {
            try { using (Graphics g = Graphics.FromHwnd(IntPtr.Zero)) return g.DpiX > 0 ? g.DpiX : 96f; }
            catch (Exception) { return 96f; }
        }

        static float TestDpi()
        {
            float v;
            string t = Environment.GetEnvironmentVariable("LARP_LAUNCHER_TEST_DPI");
            return t != null && float.TryParse(t, NumberStyles.Float, CultureInfo.InvariantCulture, out v) && v >= 72f && v <= 480f ? v : 0f;
        }

        // A font of `points` as it looks at Dpi (the screen's own unless testing).
        public static Font Font(string name, float points)
        {
            return new Font(name, points * Dpi / screen);
        }

        public static void Fit(Form f)
        {
            float k = Dpi / 96f;
            Point at = f.Location;
            Size before = f.ClientSize;
            if (Math.Abs(k - 1f) < 0.01f) k = 1f;
            else { f.Scale(new SizeF(k, k)); f.Location = at; }
            // Windows keeps a window within the screen: what does not fit is reached by scrolling.
            Size full = new Size((int)Math.Round(before.Width * k), (int)Math.Round(before.Height * k));
            Rectangle work = Screen.FromPoint(at).WorkingArea;
            int chromeW = f.Width - f.ClientSize.Width, chromeH = f.Height - f.ClientSize.Height;
            if (full.Width + chromeW > work.Width || full.Height + chromeH > work.Height)
            {
                f.Size = new Size(Math.Min(full.Width + chromeW, work.Width), Math.Min(full.Height + chromeH, work.Height));
                f.AutoScroll = true;
                f.AutoScrollMinSize = full;
            }
        }
    }

    class ScaledForm : Form
    {
        bool fitted;

        public ScaledForm()
        {
            Icon mark = Theme.AppIcon();
            if (mark != null) Icon = mark;
        }

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            Theme.DarkFrame(Handle);
        }

        protected override void OnLoad(EventArgs e)
        {
            if (!fitted) { fitted = true; Scaling.Fit(this); }
            base.OnLoad(e);
        }
    }

    enum ButtonKind { Primary, Secondary, Ghost }

    // The look of every window: one dark palette with one accent colour, the fonts, and the drawing
    // helpers the custom-drawn controls below share. Sizes given to S() are pixels of a 96-DPI screen.
    static class Theme
    {
        // One neutral near-black ramp, darkest at the sidebar. Depth comes from these steps and hairlines,
        // not from shadows.
        public static readonly Color Back = Color.FromArgb(14, 14, 15);        // the sidebar and the window's frame
        public static readonly Color Base = Color.FromArgb(18, 18, 19);        // the page beside it
        public static readonly Color Surface = Color.FromArgb(24, 24, 25);     // the cards on the page
        public static readonly Color Panel = Color.FromArgb(18, 18, 19);       // fields and lists, set into a card
        public static readonly Color Raised = Color.FromArgb(36, 36, 38);      // secondary buttons
        public static readonly Color Border = Color.FromArgb(40, 40, 42);      // hairlines of cards and fields
        public static readonly Color BorderHot = Color.FromArgb(72, 72, 75);
        public static readonly Color Line = Color.FromArgb(31, 31, 33);        // hairlines between areas
        public static readonly Color Text = Color.FromArgb(236, 236, 237);
        public static readonly Color Dim = Color.FromArgb(160, 160, 163);
        public static readonly Color Faint = Color.FromArgb(106, 106, 110);
        // The one accent, from the flame: Play, and the ring of keyboard focus.
        public static readonly Color Accent = Color.FromArgb(244, 138, 46);
        public static readonly Color OnAccent = Color.FromArgb(28, 17, 6);     // text on the accent
        // The value picked and the page shown: a small tone step down one neutral, with a hairline.
        public static readonly Color PickedTop = Color.FromArgb(44, 44, 46);
        public static readonly Color PickedBottom = Color.FromArgb(32, 32, 34);
        public static readonly Color PickedEdge = Color.FromArgb(56, 56, 59);

        // Bahnschrift (Windows' own DIN, there since Windows 10 1709) for the words, Cascadia Mono for figures.
        static readonly string Words = Face("Bahnschrift", "Segoe UI");
        static readonly string Semibold = Face("Bahnschrift SemiBold", "Segoe UI Semibold", "Segoe UI");
        static readonly string MonoFace = Face("Cascadia Mono", "Consolas");
        public static readonly Font Body = Scaling.Font(Words, 9.5f);
        public static readonly Font Small = Scaling.Font(Words, 8.5f);
        public static readonly Font Help = Scaling.Font(Words, 9f);
        public static readonly Font Strong = Scaling.Font(Semibold, 10.5f);
        public static readonly Font Brand = Scaling.Font(Semibold, 12f);
        public static readonly Font Title = Scaling.Font(Words, 19f);
        public static readonly Font Mono = Scaling.Font(MonoFace, 9f);
        // Figures beside a name: render sizes, "RTX 50", "default", the values in the sidebar.
        public static readonly Font Figures = Scaling.Font(MonoFace, 8f);

        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr window, int attribute, ref int value, int size);
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)] static extern int SetWindowTheme(IntPtr window, string app, string ids);

        // The first of the font families that is installed.
        static string Face(params string[] names)
        {
            foreach (string name in names)
            {
                try
                {
                    using (Font f = new Font(name, 9f))
                        if (string.Equals(f.Name, name, StringComparison.OrdinalIgnoreCase)) return name;
                }
                catch (Exception) { }
            }
            return "Segoe UI";
        }

        // Pixels of a 96-DPI layout at the display's scaling (for what is drawn, not placed).
        public static int S(int pixels) { return (int)Math.Round(pixels * Scaling.Dpi / 96f); }

        public static Color Mix(Color a, Color b, double share)
        {
            return Color.FromArgb(
                (int)Math.Round(a.R + (b.R - a.R) * share),
                (int)Math.Round(a.G + (b.G - a.G) * share),
                (int)Math.Round(a.B + (b.B - a.B) * share));
        }

        // The colour behind a control: its nearest parent's that is not see-through.
        public static Color Behind(Control c)
        {
            while (c != null)
            {
                if (c.BackColor.A == 255) return c.BackColor;
                c = c.Parent;
            }
            return Back;
        }

        // A path through `pts` with every corner rounded off by `radius` (closed: the first and last too).
        // Each corner is cut back along both of its edges and joined by a curve through the cut points.
        public static GraphicsPath Rounded(PointF[] pts, float radius, bool closed)
        {
            Func<PointF, PointF, PointF> toward = (from, to) =>
            {
                float dx = to.X - from.X, dy = to.Y - from.Y, len = (float)Math.Sqrt(dx * dx + dy * dy);
                float t = len < 0.001f ? 0f : Math.Min(radius, len / 2) / len;
                return new PointF(from.X + dx * t, from.Y + dy * t);
            };
            GraphicsPath path = new GraphicsPath();
            int n = pts.Length;
            bool started = !closed;
            PointF last = pts[0];
            for (int i = closed ? 0 : 1; i < (closed ? n : n - 1); i++)
            {
                PointF at = pts[i], a = toward(at, pts[(i - 1 + n) % n]), b = toward(at, pts[(i + 1) % n]);
                if (started) path.AddLine(last, a);
                // The quadratic curve a-at-b, as the cubic GDI+ draws.
                path.AddBezier(a, new PointF(a.X + (at.X - a.X) * 2 / 3, a.Y + (at.Y - a.Y) * 2 / 3),
                    new PointF(b.X + (at.X - b.X) * 2 / 3, b.Y + (at.Y - b.Y) * 2 / 3), b);
                started = true;
                last = b;
            }
            if (closed) path.CloseFigure(); else path.AddLine(last, pts[n - 1]);
            return path;
        }

        public static GraphicsPath Round(Rectangle r, int radius)
        {
            GraphicsPath p = new GraphicsPath();
            int d = Math.Max(2, Math.Min(2 * radius, Math.Min(r.Width, r.Height)));
            p.AddArc(r.X, r.Y, d, d, 180, 90);
            p.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            p.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            p.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            p.CloseFigure();
            return p;
        }

        // A rounded box; Color.Empty leaves the fill or the edge out.
        public static void FillRound(Graphics g, Rectangle r, int radius, Color fill, Color edge)
        {
            if (r.Width < 2 || r.Height < 2) return;
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (GraphicsPath p = Round(r, radius))
            {
                if (!fill.IsEmpty) using (SolidBrush b = new SolidBrush(fill)) g.FillPath(b, p);
                if (!edge.IsEmpty) using (Pen pen = new Pen(edge)) g.DrawPath(pen, p);
            }
            g.SmoothingMode = was;
        }

        static PointF At(Rectangle r, double u, double v)
        {
            return new PointF(r.X + (float)(r.Width * u), r.Y + (float)(r.Height * v));
        }

        // The mark as the windows' icon: a flame on a flat tile of the accent colour, its core cut out.
        public static void Logo(Graphics g, Rectangle r)
        {
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            Rectangle tile = new Rectangle(r.X, r.Y, r.Width - 1, r.Height - 1);
            using (GraphicsPath p = Round(tile, Math.Max(2, r.Width * 10 / 40)))
            using (SolidBrush b = new SolidBrush(Accent))
                g.FillPath(b, p);
            Flame(g, r, OnAccent, Accent);
            g.SmoothingMode = was;
        }

        // The flame of the mark in `ink`, its core in `core`, drawn in a square r (the flame takes its middle half).
        public static void Flame(Graphics g, Rectangle r, Color inkColor, Color coreColor)
        {
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (GraphicsPath flame = new GraphicsPath())
            using (SolidBrush ink = new SolidBrush(inkColor))
            {
                flame.AddBezier(At(r, 0.54, 0.15), At(r, 0.60, 0.33), At(r, 0.78, 0.43), At(r, 0.76, 0.62));
                flame.AddBezier(At(r, 0.76, 0.62), At(r, 0.74, 0.78), At(r, 0.63, 0.86), At(r, 0.50, 0.86));
                flame.AddBezier(At(r, 0.50, 0.86), At(r, 0.36, 0.86), At(r, 0.24, 0.77), At(r, 0.24, 0.62));
                flame.AddBezier(At(r, 0.24, 0.62), At(r, 0.24, 0.50), At(r, 0.31, 0.44), At(r, 0.35, 0.35));
                flame.AddBezier(At(r, 0.35, 0.35), At(r, 0.38, 0.43), At(r, 0.42, 0.47), At(r, 0.46, 0.46));
                flame.AddBezier(At(r, 0.46, 0.46), At(r, 0.44, 0.35), At(r, 0.47, 0.23), At(r, 0.54, 0.15));
                flame.CloseFigure();
                g.FillPath(ink, flame);
            }
            using (GraphicsPath core = new GraphicsPath())
            using (SolidBrush glow = new SolidBrush(coreColor))
            {
                core.AddBezier(At(r, 0.51, 0.55), At(r, 0.56, 0.62), At(r, 0.62, 0.66), At(r, 0.61, 0.72));
                core.AddBezier(At(r, 0.61, 0.72), At(r, 0.60, 0.78), At(r, 0.55, 0.80), At(r, 0.50, 0.80));
                core.AddBezier(At(r, 0.50, 0.80), At(r, 0.44, 0.80), At(r, 0.39, 0.77), At(r, 0.39, 0.71));
                core.AddBezier(At(r, 0.39, 0.71), At(r, 0.39, 0.64), At(r, 0.47, 0.62), At(r, 0.51, 0.55));
                core.CloseFigure();
                g.FillPath(glow, core);
            }
            g.SmoothingMode = was;
        }

        // The value picked, the page shown: a tone step down one neutral, with a hairline.
        public static void FillPicked(Graphics g, Rectangle r, int radius)
        {
            if (r.Width < 2 || r.Height < 2) return;
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (GraphicsPath p = Round(r, radius))
            using (LinearGradientBrush b = new LinearGradientBrush(new Rectangle(r.X, r.Y - 1, r.Width, r.Height + 2), PickedTop, PickedBottom, 90f))
            using (Pen edge = new Pen(PickedEdge))
            {
                g.FillPath(b, p);
                g.DrawPath(edge, p);
            }
            g.SmoothingMode = was;
        }

        // A page's line icon, drawn on a 24-unit grid into the square r with a 1.5 stroke (lucide's shapes).
        public static void PageIcon(Graphics g, string name, Rectangle r, Color ink)
        {
            float k = r.Width / 24f, x0 = r.X, y0 = r.Y;
            Func<float, float, PointF> p = (x, y) => new PointF(x0 + x * k, y0 + y * k);
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (Pen pen = new Pen(ink, 1.5f * Scaling.Dpi / 96f))
            {
                pen.StartCap = pen.EndCap = LineCap.Round; pen.LineJoin = LineJoin.Round;
                Action<float, float, float, float> line = (a, b, c, d) => g.DrawLine(pen, p(a, b), p(c, d));
                // A line through points, its corners rounded; closed back to its start or not.
                Action<bool, PointF[]> shape = (closed, pts) => { using (GraphicsPath gp = Rounded(pts, 2f * k, closed)) g.DrawPath(pen, gp); };
                Action<float, float, float, float, float> box = (x, y, w, h, rad) =>
                {
                    using (GraphicsPath gp = new GraphicsPath())
                    {
                        float dd = 2 * rad * k;
                        PointF o = p(x, y);
                        float ww = w * k, hh = h * k;
                        gp.AddArc(o.X, o.Y, dd, dd, 180, 90); gp.AddArc(o.X + ww - dd, o.Y, dd, dd, 270, 90);
                        gp.AddArc(o.X + ww - dd, o.Y + hh - dd, dd, dd, 0, 90); gp.AddArc(o.X, o.Y + hh - dd, dd, dd, 90, 90);
                        gp.CloseFigure();
                        g.DrawPath(pen, gp);
                    }
                };
                switch (name)
                {
                    case "Game":   // a pad
                        box(2, 6, 20, 12, 5);
                        line(6, 12, 10, 12); line(8, 10, 8, 14);
                        line(15, 13, 15.01f, 13); line(18, 11, 18.01f, 11);
                        break;
                    case "Display":   // a monitor
                        box(2, 3, 20, 14, 2);
                        line(8, 21, 16, 21); line(12, 17, 12, 21);
                        break;
                    case "Upscaling":   // arrows out to the corners
                        shape(false, new PointF[] { p(15, 3), p(21, 3), p(21, 9) });
                        shape(false, new PointF[] { p(9, 21), p(3, 21), p(3, 15) });
                        line(21, 3, 14, 10); line(3, 21, 10, 14);
                        break;
                    case "Frame generation":   // frames stacked
                        shape(true, new PointF[] { p(12, 2), p(22, 7), p(12, 12), p(2, 7) });
                        shape(false, new PointF[] { p(2, 12), p(12, 17), p(22, 12) });
                        shape(false, new PointF[] { p(2, 17), p(12, 22), p(22, 17) });
                        break;
                    case "Picture":   // an image
                        box(3, 3, 18, 18, 2);
                        g.DrawEllipse(pen, x0 + 7 * k, y0 + 7 * k, 4 * k, 4 * k);
                        shape(false, new PointF[] { p(21, 15), p(16, 10), p(5, 21) });
                        break;
                    case "Controls":   // a mouse
                        box(5, 2, 14, 20, 7);
                        line(12, 6, 12, 10);
                        break;
                    case "Folders":   // a folder
                        shape(true, new PointF[] { p(3, 4), p(9, 4), p(11, 7), p(21, 7), p(21, 19), p(3, 19) });
                        break;
                    default:   // sliders
                        line(21, 4, 14, 4); line(10, 4, 3, 4); line(14, 2, 14, 6);
                        line(21, 12, 12, 12); line(8, 12, 3, 12); line(8, 10, 8, 14);
                        line(21, 20, 16, 20); line(12, 20, 3, 20); line(16, 18, 16, 22);
                        break;
                }
            }
            g.SmoothingMode = was;
        }

        static Icon appIcon;
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint count);

        // The windows' icon: the exe's own (the DILIH logo, build-launcher.ps1 -win32icon), else the mark drawn
        // here (null if neither can be had).
        public static Icon AppIcon()
        {
            if (appIcon != null) return appIcon;
            try
            {
                IntPtr[] large = new IntPtr[1];
                if (ExtractIconEx(Application.ExecutablePath, 0, large, null, 1) > 0 && large[0] != IntPtr.Zero)
                    return appIcon = Icon.FromHandle(large[0]);
                using (Bitmap b = new Bitmap(32, 32))
                {
                    using (Graphics g = Graphics.FromImage(b)) Logo(g, new Rectangle(0, 0, 32, 32));
                    appIcon = Icon.FromHandle(b.GetHicon());
                }
            }
            catch (Exception) { }
            return appIcon;
        }

        // A dark title bar in the window's own colour, where Windows has one (10 from 1809, 11).
        public static void DarkFrame(IntPtr window)
        {
            try
            {
                int on = 1;
                if (DwmSetWindowAttribute(window, 20, ref on, 4) != 0) DwmSetWindowAttribute(window, 19, ref on, 4);
                int colour = Back.R | Back.G << 8 | Back.B << 16;
                DwmSetWindowAttribute(window, 35, ref colour, 4);   // the caption (Windows 11)
            }
            catch (Exception) { }
        }

        // Dark scroll bars for a control of this program, where Windows has them.
        public static void DarkScroll(Control c) { DarkScroll(c.Handle); }

        public static void DarkScroll(IntPtr window)
        {
            try { SetWindowTheme(window, "DarkMode_Explorer", null); }
            catch (Exception) { }
        }

        public static Button Button(string text, bool accent)
        {
            return Button(text, accent ? ButtonKind.Primary : ButtonKind.Secondary);
        }

        public static Button Button(string text, ButtonKind kind)
        {
            FlatButton b = new FlatButton(kind);
            b.Text = text;
            b.Font = kind == ButtonKind.Primary ? Strong : Body;
            b.Height = kind == ButtonKind.Primary ? 34 : 32;
            return b;
        }

        public static Label Label(string text, Font font, Color color)
        {
            Label l = new Label();
            l.Text = text; l.Font = font; l.ForeColor = color; l.BackColor = Color.Transparent; l.AutoSize = true;
            l.UseMnemonic = false;
            return l;
        }

        // Pixels of the display back to the 96-DPI layout's (a label's measured size, for placing it).
        public static int Unscaled(int pixels) { return (int)Math.Round(pixels * 96f / Scaling.Dpi); }

        // A label set beside a control of `height` at `y`, its text centred on the control's.
        public static Label RowLabel(string text, int x, int y, int height)
        {
            Label l = Label(text, Body, Text);
            l.Location = new Point(x, y + (height - Unscaled(l.PreferredHeight)) / 2);
            return l;
        }

        // A value's name, and the figures after its " · " (a render size) set smaller in the mono face. Returns
        // where the text ends.
        public static int DrawName(Graphics g, string name, Font font, Rectangle r, Color ink, Color figures, TextFormatFlags flags)
        {
            int dot = name.IndexOf(" · ", StringComparison.Ordinal);
            if (dot < 0)
            {
                TextRenderer.DrawText(g, name, font, r, ink, flags | TextFormatFlags.EndEllipsis);
                return r.X + TextRenderer.MeasureText(g, name, font, Size.Empty, flags).Width;
            }
            string head = name.Substring(0, dot), tail = name.Substring(dot + 3);
            int w = TextRenderer.MeasureText(g, head, font, Size.Empty, flags).Width;
            TextRenderer.DrawText(g, head, font, new Rectangle(r.X, r.Y, Math.Min(w, r.Width), r.Height), ink, flags);
            int x = r.X + w + S(8);
            if (x >= r.Right) return r.Right;
            TextRenderer.DrawText(g, tail, Figures, new Rectangle(x, r.Y + 1, r.Right - x, r.Height), figures, flags | TextFormatFlags.EndEllipsis);
            return x + TextRenderer.MeasureText(g, tail, Figures, Size.Empty, flags).Width;
        }

        // The width DrawName takes.
        public static int NameWidth(string name, Font font)
        {
            const TextFormatFlags tight = TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int dot = name.IndexOf(" · ", StringComparison.Ordinal);
            if (dot < 0) return TextRenderer.MeasureText(name, font, Size.Empty, tight).Width;
            return TextRenderer.MeasureText(name.Substring(0, dot), font, Size.Empty, tight).Width + S(8) + TextRenderer.MeasureText(name.Substring(dot + 3), Figures, Size.Empty, tight).Width;
        }
    }

    // A flat button with rounded corners: the primary one filled with the accent, a secondary one grey,
    // a ghost one text only until the mouse is over it.
    class FlatButton : Button
    {
        readonly ButtonKind kind;
        bool hover, down;
        public bool PlayMark;   // a play triangle before the text

        public FlatButton(ButtonKind kind)
        {
            this.kind = kind;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            FlatStyle = FlatStyle.Flat;
            FlatAppearance.BorderSize = 0;
        }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; down = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnMouseDown(MouseEventArgs e) { if (e.Button == MouseButtons.Left) down = true; Invalidate(); base.OnMouseDown(e); }
        protected override void OnMouseUp(MouseEventArgs e) { down = false; Invalidate(); base.OnMouseUp(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Color fill, edge, ink;
            if (kind == ButtonKind.Primary)
            {
                fill = down ? Theme.Mix(Theme.Accent, Color.Black, 0.14) : hover ? Theme.Mix(Theme.Accent, Color.White, 0.16) : Theme.Accent;
                edge = fill; ink = Theme.OnAccent;
            }
            else if (kind == ButtonKind.Secondary)
            {
                fill = down ? Theme.Panel : hover ? Theme.Mix(Theme.Raised, Color.White, 0.08) : Theme.Raised;
                edge = hover ? Theme.BorderHot : Theme.Mix(Theme.Raised, Color.White, 0.10); ink = Theme.Text;
            }
            else
            {
                fill = down ? Theme.Panel : hover ? Theme.Raised : behind;
                edge = fill; ink = hover ? Theme.Text : Theme.Dim;
            }
            if (!Enabled)
            {
                fill = kind == ButtonKind.Ghost ? behind : Theme.Mix(behind, Theme.Raised, 0.5);
                edge = fill; ink = Theme.Faint;
            }
            Rectangle box = new Rectangle(0, 0, Width - 1, Height - 1);
            Theme.FillRound(g, box, Theme.S(8), fill, edge);
            if (Focused && ShowFocusCues)
                Theme.FillRound(g, Rectangle.Inflate(box, -Theme.S(3), -Theme.S(3)), Theme.S(4), Color.Empty, kind == ButtonKind.Primary ? Theme.OnAccent : Theme.Accent);
            TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            Size text = TextRenderer.MeasureText(g, Text, Font, new Size(int.MaxValue, int.MaxValue), flags);
            int mark = PlayMark ? Theme.S(12) : 0, gap = PlayMark ? Theme.S(9) : 0;
            int left = Math.Max(Theme.S(6), (Width - mark - gap - text.Width) / 2);
            if (PlayMark)
            {
                int half = Theme.S(7), mid = Height / 2;
                SmoothingMode was = g.SmoothingMode;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                // Filled, then traced with a round-joined pen of the same ink: the corners come out soft, not cut.
                float trace = Theme.S(1) * 1.5f, inset = trace / 2;
                using (SolidBrush b = new SolidBrush(ink))
                using (Pen p = new Pen(ink, trace) { LineJoin = LineJoin.Round })
                using (GraphicsPath tri = Theme.Rounded(new PointF[] { new PointF(left + inset, mid - half + inset), new PointF(left + mark - inset, mid), new PointF(left + inset, mid + half - inset) }, Theme.S(4), true))
                {
                    g.FillPath(b, tri);
                    g.DrawPath(p, tri);
                }
                g.SmoothingMode = was;
            }
            TextRenderer.DrawText(g, Text, Font, new Rectangle(left + mark + gap, 0, Width - left - mark - gap - Theme.S(4), Height), ink, flags | TextFormatFlags.EndEllipsis);
        }
    }

    // What a row's control tells the panel: which of the row's values is picked.
    interface IPick
    {
        int Picked { get; set; }
        event EventHandler PickedChanged;
    }

    // A drop-down list drawn in the theme's colours: the field, and in the open list each value's name, its
    // tag ("default", "RTX 50"), a line about it and a mark on the one picked.
    class ThemedCombo : ComboBox, IPick
    {
        readonly Opt row;
        bool hover;
        int inUse = -1;   // the value picked when the list opened (while it is open SelectedIndex follows the mouse)
        public event EventHandler PickedChanged;
        public int Picked { get { return SelectedIndex; } set { SelectedIndex = value; } }

        [StructLayout(LayoutKind.Sequential)]
        struct ComboInfo { public int Size; public Rectangle Item, Button; public int State; public IntPtr Combo, Edit, List; }
        [DllImport("user32.dll")] static extern bool GetComboBoxInfo(IntPtr combo, ref ComboInfo info);

        public ThemedCombo(Opt row)
        {
            this.row = row;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            DropDownStyle = ComboBoxStyle.DropDownList;
            DrawMode = DrawMode.OwnerDrawVariable;
            FlatStyle = FlatStyle.Flat;
            IntegralHeight = false;
            BackColor = Theme.Panel; ForeColor = Theme.Text; Font = Theme.Body;
            // (An owner-drawn list's height is its row's and 6 pixels: the scaling of the form leaves it alone.)
            ItemHeight = Theme.S(28) - 6;
            Items.AddRange(row.Names);
        }

        // The open list is a window of its own: dark scroll bars and edge for it too.
        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            ComboInfo i = new ComboInfo();
            i.Size = Marshal.SizeOf(typeof(ComboInfo));
            if (GetComboBoxInfo(Handle, ref i)) Theme.DarkScroll(i.List);
        }

        string Note(int i) { return row.Notes != null ? row.Notes[i] : null; }

        // A value's tag: the row's own for it, and "default" on the default.
        string TagOf(int i)
        {
            string tag = row.Tags != null ? row.Tags[i] : null;
            return row.Values[i] != row.Otherwise ? tag : tag == null ? "default" : tag + ", default";
        }

        protected override void OnMeasureItem(MeasureItemEventArgs e) { e.ItemHeight = Theme.S(e.Index >= 0 && Note(e.Index) != null ? 46 : 32); }
        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
        protected override void OnDropDownClosed(EventArgs e) { Invalidate(); base.OnDropDownClosed(e); }

        protected override void OnSelectedIndexChanged(EventArgs e)
        {
            Invalidate();
            base.OnSelectedIndexChanged(e);
            if (PickedChanged != null) PickedChanged(this, e);
        }

        // The list is as wide as its longest row and as high as all of them.
        protected override void OnDropDown(EventArgs e)
        {
            int widest = Width, high = 2;
            for (int i = 0; i < Items.Count; i++)
            {
                int name = Theme.NameWidth(row.Names[i], Font);
                if (TagOf(i) != null) name += TextRenderer.MeasureText(TagOf(i), Theme.Figures).Width + Theme.S(12);
                int note = Note(i) != null ? TextRenderer.MeasureText(Note(i), Theme.Small).Width : 0;
                widest = Math.Max(widest, Math.Max(name, note) + Theme.S(52));
                high += GetItemHeight(i);
            }
            DropDownWidth = widest;
            DropDownHeight = high;
            inUse = SelectedIndex;
            Invalidate();
            base.OnDropDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            bool lit = Enabled && (hover || Focused || DroppedDown);
            Color fill = !Enabled ? Theme.Mix(behind, Theme.Panel, 0.45) : hover || DroppedDown ? Theme.Mix(Theme.Panel, Color.White, 0.04) : Theme.Panel;
            Color edge = !Enabled ? Theme.Mix(behind, Theme.Border, 0.6) : Focused && ShowFocusCues && !DroppedDown ? Theme.Accent : lit ? Theme.BorderHot : Theme.Border;
            Theme.FillRound(g, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), fill, edge);
            int arrow = Theme.S(28);
            if (SelectedIndex >= 0)
                Theme.DrawName(g, row.Names[SelectedIndex], Font, new Rectangle(Theme.S(12), 0, Width - Theme.S(12) - arrow, Height),
                    Enabled ? Theme.Text : Theme.Faint, Theme.Faint, TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding);
            float cx = Width - arrow / 2f - Theme.S(1), cy = Height / 2f, a = Theme.S(5);
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (Pen pen = new Pen(!Enabled ? Theme.Faint : lit ? Theme.Text : Theme.Dim, Theme.S(2)))
            {
                pen.StartCap = LineCap.Round; pen.EndCap = LineCap.Round; pen.LineJoin = LineJoin.Round;
                using (GraphicsPath chevron = Theme.Rounded(new PointF[] { new PointF(cx - a, cy - a / 2), new PointF(cx, cy + a / 2), new PointF(cx + a, cy - a / 2) }, Theme.S(2), false))
                    g.DrawPath(pen, chevron);
            }
            g.SmoothingMode = was;
        }

        protected override void OnDrawItem(DrawItemEventArgs e)
        {
            if (e.Index < 0) return;
            Graphics g = e.Graphics;
            Rectangle r = e.Bounds;
            using (SolidBrush b = new SolidBrush(Theme.Panel)) g.FillRectangle(b, r);
            if ((e.State & DrawItemState.Selected) != 0)
                Theme.FillPicked(g, new Rectangle(r.X + Theme.S(4), r.Y + Theme.S(2), r.Width - Theme.S(8) - 1, r.Height - Theme.S(4) - 1), Theme.S(6));
            const TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            string note = Note(e.Index), tag = TagOf(e.Index);
            // The name's line: the whole row, or its upper part over the line about it.
            Rectangle line = note == null ? r : new Rectangle(r.X, r.Y + Theme.S(4), r.Width, Theme.S(22));
            int x = r.X + Theme.S(12);
            int end = Theme.DrawName(g, row.Names[e.Index], Font, new Rectangle(x, line.Y, r.Right - x - Theme.S(36), line.Height), Theme.Text, Theme.Dim, flags);
            if (tag != null)
                TextRenderer.DrawText(g, tag, Theme.Figures, new Rectangle(end + Theme.S(12), line.Y + 1, Math.Max(0, r.Right - end - Theme.S(48)), line.Height), Theme.Faint, flags | TextFormatFlags.EndEllipsis);
            if (note != null)
                TextRenderer.DrawText(g, note, Theme.Small, new Rectangle(x, r.Y + Theme.S(24), r.Width - Theme.S(48), Theme.S(18)), Theme.Dim, flags | TextFormatFlags.EndEllipsis);
            if (e.Index != inUse) return;
            // A tick on the value in use.
            float cx = r.Right - Theme.S(20), cy = r.Y + r.Height / 2f, u = Theme.S(1);
            SmoothingMode was = g.SmoothingMode;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (Pen pen = new Pen(Theme.Text, Theme.S(2)))
            {
                pen.StartCap = LineCap.Round; pen.EndCap = LineCap.Round; pen.LineJoin = LineJoin.Round;
                using (GraphicsPath tick = Theme.Rounded(new PointF[] { new PointF(cx - 5 * u, cy), new PointF(cx - u, cy + 4 * u), new PointF(cx + 6 * u, cy - 4 * u) }, 1.5f * u, false))
                    g.DrawPath(pen, tick);
            }
            g.SmoothingMode = was;
        }
    }

    // A row's control that is not a list: the mouse, the arrow keys and the wheel pick one of the row's values.
    abstract class Picker : Control, IPick
    {
        protected readonly Opt Row;
        protected int Hover = -1;
        int picked;
        public event EventHandler PickedChanged;

        protected Picker(Opt row)
        {
            Row = row;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            TabStop = true;
            Font = Theme.Body;
        }

        public int Picked
        {
            get { return picked; }
            set
            {
                value = Math.Max(0, Math.Min(Row.Values.Length - 1, value));
                if (value == picked) return;
                picked = value;
                Invalidate();
                if (PickedChanged != null) PickedChanged(this, EventArgs.Empty);
            }
        }

        // The value at x (-1: none there).
        protected abstract int At(int x);
        // What the wheel turned up does: the value before (a list's way) or the next (a slider's).
        protected virtual int WheelUp { get { return -1; } }

        protected override bool IsInputKey(Keys key) { return key == Keys.Left || key == Keys.Right || base.IsInputKey(key); }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Left) Picked--;
            else if (e.KeyCode == Keys.Right) Picked++;
            else if (e.KeyCode == Keys.Home) Picked = 0;
            else if (e.KeyCode == Keys.End) Picked = Row.Values.Length - 1;
            base.OnKeyDown(e);
        }

        protected override void OnMouseWheel(MouseEventArgs e) { Picked += e.Delta > 0 ? WheelUp : -WheelUp; }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            Focus();
            if (e.Button == MouseButtons.Left && At(e.X) >= 0) Picked = At(e.X);
            base.OnMouseDown(e);
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            int at = At(e.X);
            if (e.Button == MouseButtons.Left && at >= 0) Picked = at;
            if (at != Hover) { Hover = at; Invalidate(); }
            base.OnMouseMove(e);
        }

        protected override void OnMouseLeave(EventArgs e) { Hover = -1; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
    }

    // A few values side by side, the one picked lit: for a row of two to four short values.
    class Segmented : Picker
    {
        public Segmented(Opt row) : base(row) { }

        protected override int At(int x) { return Math.Max(0, Math.Min(Row.Values.Length - 1, x * Row.Values.Length / Math.Max(1, Width))); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Theme.FillRound(g, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), Enabled ? Theme.Panel : Theme.Mix(behind, Theme.Panel, 0.45),
                !Enabled ? Theme.Mix(behind, Theme.Border, 0.6) : Focused && ShowFocusCues ? Theme.Accent : Theme.Border);
            const TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int n = Row.Values.Length;
            for (int i = 0; i < n; i++)
            {
                // Inset 2 in a field of radius 8: the segment's corners are 6.
                Rectangle seg = Rectangle.FromLTRB(i * Width / n + Theme.S(2), Theme.S(2), (i + 1) * Width / n - Theme.S(2) - 1, Height - Theme.S(2) - 1);
                if (i == Picked && Enabled) Theme.FillPicked(g, seg, Theme.S(6));
                else if (i == Picked) Theme.FillRound(g, seg, Theme.S(6), Theme.Mix(behind, Theme.Raised, 0.5), Color.Empty);
                else if (i == Hover && Enabled) Theme.FillRound(g, seg, Theme.S(6), Theme.Mix(Theme.Panel, Theme.Raised, 0.5), Color.Empty);
                // The name, and after it the value's tag, smaller, in the figures' face.
                string tag = Row.Tags != null ? Row.Tags[i] : null;
                int name = TextRenderer.MeasureText(g, Row.Names[i], Font, Size.Empty, flags).Width;
                int after = tag == null ? 0 : TextRenderer.MeasureText(g, tag, Theme.Figures, Size.Empty, flags).Width + Theme.S(8);
                int x = seg.X + (seg.Width - name - after) / 2;
                TextRenderer.DrawText(g, Row.Names[i], Font, new Rectangle(x, 0, name, Height), !Enabled ? Theme.Faint : i == Picked ? Theme.Text : Theme.Dim, flags);
                if (tag != null) TextRenderer.DrawText(g, tag, Theme.Figures, new Rectangle(x + name + Theme.S(8), 1, after, Height), Theme.Faint, flags);
            }
        }
    }

    // A strength: a track with a stop for each of the row's values, and the picked one's name beside it.
    class Slider : Picker
    {
        public Slider(Opt row) : base(row) { }

        protected override int WheelUp { get { return 1; } }

        int First { get { return Theme.S(10); } }
        int Last { get { return Width - Theme.S(126); } }
        int Stop(int i) { return First + i * (Last - First) / (Row.Values.Length - 1); }

        protected override int At(int x)
        {
            if (x > Last + Theme.S(12)) return -1;
            return Math.Max(0, Math.Min(Row.Values.Length - 1, (int)Math.Round((x - First) * (Row.Values.Length - 1) / (double)(Last - First))));
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(Theme.Behind(Parent));
            g.SmoothingMode = SmoothingMode.AntiAlias;
            int mid = Height / 2, zero = Array.IndexOf(Row.Values, Row.Otherwise);
            Color lit = Enabled ? Theme.Dim : Theme.Faint;
            using (Pen track = new Pen(Enabled ? Theme.Border : Theme.Mix(Theme.Behind(Parent), Theme.Border, 0.6), Theme.S(4)))
            using (Pen filled = new Pen(lit, Theme.S(4)))
            using (SolidBrush dot = new SolidBrush(Theme.Faint))
            using (SolidBrush thumb = new SolidBrush(!Enabled ? Theme.Faint : Hover >= 0 || Focused ? Color.White : Theme.Text))
            using (Pen ring = new Pen(Theme.Accent, Theme.S(2)))
            {
                track.StartCap = track.EndCap = filled.StartCap = filled.EndCap = LineCap.Round;
                g.DrawLine(track, First, mid, Last, mid);
                // Lit from the default's stop (Off) to the thumb.
                if (Picked != zero) g.DrawLine(filled, Stop(zero), mid, Stop(Picked), mid);
                for (int i = 0; i < Row.Values.Length; i++)
                    if (i != Picked) g.FillEllipse(dot, Stop(i) - Theme.S(1), mid - Theme.S(1), Theme.S(2), Theme.S(2));
                int r = Theme.S(7);
                g.FillEllipse(thumb, Stop(Picked) - r, mid - r, 2 * r, 2 * r);
                if (Enabled && Focused && ShowFocusCues) g.DrawEllipse(ring, Stop(Picked) - r, mid - r, 2 * r, 2 * r);
            }
            TextRenderer.DrawText(g, Row.Names[Picked], Font, new Rectangle(Last + Theme.S(18), 0, Width - Last - Theme.S(18), Height),
                !Enabled ? Theme.Faint : Picked == zero ? Theme.Dim : Theme.Text, TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding);
        }
    }

    // A text box in a rounded field (the box itself has no border of its own).
    class FieldBox : Panel
    {
        public readonly TextBox Box = new TextBox();

        public FieldBox(bool lines)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.Panel;
            Box.BorderStyle = BorderStyle.None;
            Box.BackColor = Theme.Panel; Box.ForeColor = Theme.Text; Box.Font = Theme.Body;
            Box.Multiline = lines;
            Box.Enter += delegate { Invalidate(); };
            Box.Leave += delegate { Invalidate(); };
            Box.HandleCreated += delegate { Theme.DarkScroll(Box); };
            Controls.Add(Box);
        }

        // (Placed here, not by the form's scaling: a one-line box is as high as its font.)
        protected override void OnLayout(LayoutEventArgs e)
        {
            base.OnLayout(e);
            int side = Theme.S(12);
            if (Box.Multiline) Box.SetBounds(side, Theme.S(6), Width - side - Theme.S(4), Height - 2 * Theme.S(6));
            else Box.SetBounds(side, (Height - Box.Height) / 2, Width - 2 * side, Box.Height);
        }

        protected override void OnClick(EventArgs e) { Box.Focus(); base.OnClick(e); }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(8), Theme.Panel, Box.Focused && !Box.ReadOnly ? Theme.Accent : Theme.Border);
        }
    }

    // A plain area of the window: the sidebar (a hairline on its right edge, and across it at Rules) or the
    // page beside it.
    class Area : Panel
    {
        readonly bool right;
        public int[] Rules = new int[0];   // rows of hairlines across, in pixels of the 96-DPI layout

        public Area(Color back, bool right)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = back;
            this.right = right;
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(BackColor);
            using (Pen p = new Pen(Theme.Line, 1))
            {
                if (right) e.Graphics.DrawLine(p, Width - 1, 0, Width - 1, Height);
                foreach (int y in Rules) e.Graphics.DrawLine(p, 0, Theme.S(y), Width - (right ? 1 : 0), Theme.S(y));
            }
        }
    }

    // A card: a rounded surface a step above the page, with a hairline edge. What it holds sits on Surface.
    class Card : Panel
    {
        public Card()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            BackColor = Theme.Surface;
        }

        protected override void OnPaintBackground(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Behind(Parent));
            Theme.FillRound(e.Graphics, new Rectangle(0, 0, Width - 1, Height - 1), Theme.S(14), Theme.Surface, Theme.Border);
        }
    }

    // A page's entry in the sidebar: its icon, its name and (if any) the value it is set to, in figures. The
    // page shown sits on the picked step.
    class NavButton : Control
    {
        bool hover, current;
        string meta = "";
        public event EventHandler Picked;

        public NavButton(string text)
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw | ControlStyles.Selectable, true);
            Text = text; Font = Theme.Body; TabStop = true;
            Cursor = Cursors.Hand;
        }

        public bool Current { get { return current; } set { current = value; Invalidate(); } }
        public string Meta { get { return meta; } set { if (value != meta) { meta = value ?? ""; Invalidate(); } } }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }

        protected override void OnMouseDown(MouseEventArgs e)
        {
            if (e.Button == MouseButtons.Left && Picked != null) Picked(this, e);
            base.OnMouseDown(e);
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if ((e.KeyCode == Keys.Enter || e.KeyCode == Keys.Space) && Picked != null) Picked(this, e);
            base.OnKeyDown(e);
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            Color behind = Theme.Behind(Parent);
            g.Clear(behind);
            Rectangle box = new Rectangle(0, 0, Width - 1, Height - 1);
            if (current) Theme.FillPicked(g, box, Theme.S(8));
            else if (hover) Theme.FillRound(g, box, Theme.S(8), Theme.Mix(behind, Theme.PickedBottom, 0.6), Color.Empty);
            if (Focused && ShowFocusCues) Theme.FillRound(g, box, Theme.S(8), Color.Empty, Theme.Accent);
            bool lit = current || hover;
            int icon = Theme.S(18);
            Theme.PageIcon(g, Text, new Rectangle(Theme.S(12), (Height - icon) / 2, icon, icon), lit ? Theme.Text : Theme.Dim);
            const TextFormatFlags flags = TextFormatFlags.VerticalCenter | TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int metaW = meta.Length == 0 ? 0 : TextRenderer.MeasureText(g, meta, Theme.Figures, Size.Empty, flags).Width;
            if (metaW > 0) TextRenderer.DrawText(g, meta, Theme.Figures, new Rectangle(Width - Theme.S(12) - metaW, 1, metaW, Height), Theme.Faint, flags);
            int x = Theme.S(40);
            TextRenderer.DrawText(g, Text, Font, new Rectangle(x, 0, Width - x - Theme.S(12) - (metaW > 0 ? metaW + Theme.S(8) : 0), Height), lit ? Theme.Text : Theme.Dim, flags | TextFormatFlags.EndEllipsis);
        }
    }

    // What the setting in hand does: its name and its text, which scrolls when it is long. A card under the
    // page's rows.
    class HelpPane : Card
    {
        public const string Hint = "Select a setting to read what it does. A right click on a setting puts it back to its default.";
        readonly Label heading, body;
        readonly Panel scroll = new Panel();

        public HelpPane()
        {
            heading = Theme.Label("", Theme.Strong, Theme.Text);
            heading.AutoSize = false; heading.AutoEllipsis = true;
            body = Theme.Label("", Theme.Help, Theme.Dim);
            body.Location = new Point(0, 0);
            scroll.BackColor = Theme.Surface;
            scroll.AutoScroll = true;
            scroll.Controls.Add(body);
            scroll.HandleCreated += delegate { Theme.DarkScroll(scroll); };
            scroll.Layout += delegate { Wrap(); };
            Controls.Add(heading);
            Controls.Add(scroll);
            Set("Settings", Hint);
        }

        // In pixels of the 96-DPI layout, before the form is scaled.
        public void Place(int x, int y, int width, int height)
        {
            SetBounds(x, y, width, height);
            heading.SetBounds(20, 16, width - 40, 24);
            scroll.SetBounds(20, 44, width - 24, height - 44 - 12);
        }

        // The text's lines end before the place of the scroll bar.
        void Wrap()
        {
            int width = Math.Max(60, scroll.Width - SystemInformation.VerticalScrollBarWidth - Theme.S(4));
            if (body.MaximumSize.Width != width || body.MaximumSize.Height != 0) body.MaximumSize = new Size(width, 0);
        }

        public void Set(string title, string text)
        {
            heading.Text = title;
            body.Text = text;
            scroll.AutoScrollPosition = new Point(0, 0);
        }
    }

    // The mark beside the name: the flame alone, in the accent, its core cut out.
    class LogoBox : Control
    {
        public LogoBox()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            TabStop = false;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Color behind = Theme.Behind(Parent);
            e.Graphics.Clear(behind);
            // The flame is 0.71 of its square's height: a square of 1.4 times the box fills the box's height.
            int side = Math.Min(Width, Height), big = side * 7 / 5;
            Theme.Flame(e.Graphics, new Rectangle((side - big) / 2, (side - big) / 2, big, big), Theme.Accent, behind);
        }
    }

    // The rows of options: a label and the row's control each (a list, segments or a slider). A right click on
    // a row puts it back to its default.
    class OptionsPanel : Panel
    {
        // The render-value warning's question (RenderMarks): a pop-up with Cancel the default; the launcher tests
        // answer it themselves, so no window waits on a click.
        public static Func<IWin32Window, string, string, bool> AskRender = delegate (IWin32Window owner, string text, string title)
        {
            return MessageBox.Show(owner, text, title, MessageBoxButtons.OKCancel, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) == DialogResult.OK;
        };

        readonly Store store;
        readonly Opt[] options;
        readonly Dictionary<string, IPick> picks = new Dictionary<string, IPick>();
        bool filling;
        readonly HelpPane help;   // the card with the text of the setting in hand: the window's
        readonly ToolTip tips = new ToolTip();
        readonly Dictionary<string, Label> labels = new Dictionary<string, Label>();
        // Each row as it is shown (Opt.Shown: null while it is locked and Developer mode is off; else the row, or a
        // copy with only the values a player's run takes).
        readonly Dictionary<string, Opt> shown = new Dictionary<string, Opt>();
        public const int LabelWidth = 140, RowHeight = 28, RowPitch = 36, LabelGap = 8;
        readonly int designWidth;   // the width given, in the 96-DPI layout's pixels (the form scales it later)
        readonly Action changed;
        // After the rows were laid out again with another height (a locked row shown or hidden): by how much.
        public event Action<int> HeightChanged;

        // `changed`: after a row's new value is in the store. Every window's panel writes the game's
        // settings.ini there (a panel that did not lost its choice to the file's old value: Advanced, 1.2.x).
        public OptionsPanel(Store store, HelpPane help, int width, Opt[] list, Action changed)
        {
            this.store = store;
            this.help = help;
            this.changed = changed;
            options = list;
            BackColor = Theme.Surface;
            Width = width;
            designWidth = width;
            foreach (Opt o in options)
            {
                Opt row = o;
                Label l = Theme.RowLabel(o.Label, 0, 0, RowHeight);
                // A label wider than its column ("Render scale (upscaler off)") ran under the row's control: it is
                // set in the small face, wrapped onto two lines where it needs them, inside the column.
                if (Theme.Unscaled(l.PreferredWidth) > LabelWidth - LabelGap)
                {
                    l.AutoSize = false;
                    l.Font = Theme.Small;
                    int open = o.Label.IndexOf(" (", StringComparison.Ordinal);
                    if (open > 0) l.Text = o.Label.Substring(0, open) + "\n" + o.Label.Substring(open + 1);   // its words in brackets on the second line
                    l.TextAlign = ContentAlignment.MiddleLeft;
                    l.Size = new Size(LabelWidth - LabelGap, RowHeight);
                }
                MouseEventHandler reset = delegate(object sender, MouseEventArgs e)
                {
                    Opt now = shown[row.Key];
                    Control c = (Control)picks[row.Key];
                    if (e.Button == MouseButtons.Right && c.Enabled && now != null) picks[row.Key].Picked = Array.IndexOf(now.Values, now.Otherwise);
                };
                l.MouseUp += reset;
                Controls.Add(l);
                labels[o.Key] = l;
                shown[o.Key] = null;
                Make(o, o.Shown(Settings.Dev(store)), reset);
            }
            Lay();
            Fill();
        }

        // The control of row `o` for `view` (its shown copy), in place of the one it had.
        void Make(Opt o, Opt view, MouseEventHandler reset)
        {
            IPick old;
            if (picks.TryGetValue(o.Key, out old)) { Controls.Remove((Control)old); ((Control)old).Dispose(); }
            Opt row = view ?? o;
            Control c = row.Kind == Kind.Slider ? new Slider(row) : row.Kind == Kind.Segments ? (Control)new Segmented(row) : new ThemedCombo(row);
            IPick pick = (IPick)c;
            pick.PickedChanged += delegate { OnPick(row, pick.Picked); };
            c.Enter += delegate { help.Set(row.Label, row.Hint); };
            c.MouseUp += reset;
            // A greyed-out control shows no tooltip of its own: the label carries it.
            Label l = labels[o.Key];
            if (o.Disabled != null) { tips.SetToolTip(l, o.Disabled); c.Enabled = false; l.ForeColor = Theme.Faint; }
            Controls.Add(c);
            picks[o.Key] = pick;
            shown[o.Key] = view;
            c.Tag = reset;
        }

        // The rows shown (Opt.Shown) one under the other; the panel as tall as they are. The form may have been
        // scaled since: the 96-DPI layout's places times the panel's own scale.
        void Lay()
        {
            float k = (float)Width / designWidth;
            bool dev = Settings.Dev(store);
            int y = 0, n = 0;
            foreach (Opt o in options)
            {
                // A row of the other control mode (Settings.ShownIn) is not shown either.
                Opt view = Settings.ShownIn(o, store) ? o.Shown(dev) : null;
                Opt had = shown[o.Key];
                if (view != null && (had == null || had.Values.Length != view.Values.Length))
                    Make(o, view, (MouseEventHandler)((Control)picks[o.Key]).Tag);
                else shown[o.Key] = view;
                Control c = (Control)picks[o.Key];
                Label l = labels[o.Key];
                c.Visible = l.Visible = view != null;
                if (view == null) continue;
                int top = (int)Math.Round(y * k), h = (int)Math.Round(RowHeight * k);
                if (l.AutoSize) l.Top = top + (int)Math.Round((RowHeight - Theme.Unscaled(l.PreferredHeight)) / 2f * k); else l.SetBounds(0, top, (int)Math.Round((LabelWidth - LabelGap) * k), h);
                c.SetBounds((int)Math.Round(LabelWidth * k), top, Width - (int)Math.Round(LabelWidth * k), h);
                y += RowPitch;
                n++;
            }
            int was = Height;
            Height = n == 0 ? 0 : (int)Math.Round((y - (RowPitch - RowHeight)) * k);
            if (Height != was && HeightChanged != null && IsHandleCreated) HeightChanged(Height - was);
        }

        // What the controls show, from the store (and the names that depend on another row, made again).
        public void Fill()
        {
            filling = true;
            foreach (Opt o in options)
            {
                Opt view = shown[o.Key];
                if (view == null) continue;
                IPick pick = picks[o.Key];
                if (view.NamesFor != null) view.Names = view.NamesFor(store);
                int at = Array.IndexOf(view.Values, o.Of(store));
                pick.Picked = at < 0 && view.Custom != null ? Array.IndexOf(view.Values, "custom") : at;
                ((Control)pick).Invalidate();
            }
            filling = false;
        }

        void OnPick(Opt o, int at)
        {
            if (filling || at < 0) return;
            string v = o.Values[at];
            if (v == "custom" && o.Custom != null)
            {
                v = o.Custom(o.Of(store));
                if (v == null) { Fill(); return; }
            }
            // A render value the consoles don't use asks first, Cancel the default (RenderMarks); Cancel keeps the old.
            string warn = RenderMarks.Warning(o, v);
            if (warn != null && !AskRender(FindForm(), warn, o.Label)) { Fill(); return; }
            store.Set(o.Key, v);
            store.Save();
            help.Set(o.Label, o.Hint);
            changed();
        }

        // The rows greyed out or not again, after a row's Disabled changed (the Controls page, by the pad found),
        // and shown or hidden again after Developer mode changed (a locked row: Opt.Shown) or the control mode did
        // (Settings.ShownIn).
        public void Grey()
        {
            Lay();
            foreach (Opt o in options)
            {
                ((Control)picks[o.Key]).Enabled = o.Disabled == null;
                labels[o.Key].ForeColor = o.Disabled == null ? Theme.Text : Theme.Faint;
                tips.SetToolTip(labels[o.Key], o.Disabled);
            }
        }

        // A row's control, by the row's key: which value it shows, and picking one as the player does.
        public int Picked(string key) { return picks[key].Picked; }
        public void Pick(string key, int at) { picks[key].Picked = at; }
    }
}
