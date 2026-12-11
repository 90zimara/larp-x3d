// The launcher's logic, without its windows and without starting anything: the settings-for-this-PC rules
// (Recommended.For), every row against larp's own source (its settings.ini values and the variables larp
// reads), what a run is given (Settings.Environment_, Arguments) and the game's settings.ini (GameIni, Pull,
// Push). Run by scripts\test-launcher.ps1 with the repository's folder; exit code 1 on a failure.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Text.RegularExpressions;

namespace Larp
{
    static class LauncherTests
    {
        static int fails;

        static void Same(string what, string got, string want)
        {
            if (got == want) return;
            fails++;
            Console.WriteLine("FAIL " + what + "\n got  " + got + "\n want " + want);
        }

        static void Check(string card, double vram, double ram, int threads, int height, string want)
        {
            StringBuilder got = new StringBuilder();
            foreach (KeyValuePair<string, string> p in Recommended.For(card, vram, ram, threads, height)) got.Append(p.Key + "=" + p.Value + " ");
            Same(card ?? "no card", got.ToString().Trim(), want);
        }

        // A run's variables that come from rows or Further switches (not the folders), sorted.
        static string Env(Store s, Opt[] opts)
        {
            List<string> parts = new List<string>();
            foreach (KeyValuePair<string, string> p in Settings.Environment_(s, opts, @"X:\pkg\bin\larp.exe"))
                if (p.Key != "LARP_CACHE_DIR" && p.Key != "LARP_DATA_DIR" && p.Key != "LARP_VERSION" && p.Key != "LARP_LOG_DIR") parts.Add(p.Key + "=" + p.Value);
            parts.Sort(StringComparer.Ordinal);
            return string.Join(" ", parts.ToArray());
        }

        static Store Stored(params string[] pairs)
        {
            Store s = new Store();
            for (int n = 0; n < pairs.Length; n += 2) s.Set(pairs[n], pairs[n + 1]);
            return s;
        }

        static string Git(string repo, string arguments)
        {
            try
            {
                ProcessStartInfo i = new ProcessStartInfo("git", arguments);
                i.WorkingDirectory = repo; i.UseShellExecute = false; i.CreateNoWindow = true; i.RedirectStandardOutput = true; i.RedirectStandardError = true;
                using (Process p = Process.Start(i))
                {
                    string said = p.StandardOutput.ReadToEnd();
                    p.WaitForExit();
                    return p.ExitCode == 0 ? said : "";
                }
            }
            catch (Exception) { return ""; }
        }

        // Every row offers what larp takes: the texts of its settings.ini key's choices, a variable larp reads.
        // larp is this tree's, and for a row another branch brings (until it is merged here) that branch's.
        // The render settings' warnings (RenderMarks): its table is larp-game's CONSOLE_DEFAULTS (values, larp's
        // defaults, known issues) with F10's labels; a marked value asks, an unmarked one does not.
        static void Marks(Opt[] opts, string repo)
        {
            string rs = File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs"));
            MatchCollection table = Regex.Matches(rs, "ConsoleDefault \\{\\s*key: \"(\\w+)\",\\s*series_s: ([\\d.]+),\\s*series_x: ([\\d.]+),\\s*larp: (?:None|Some\\(([\\d.]+)\\)),\\s*known: (?:None|Some\\(KnownIssue \\{ from: ([\\d.]+), issue: \"([^\"]*)\", what: \"([^\"]*)\" \\}\\))");
            Same("marks: every console default", table.Count.ToString(), RenderMarks.All.Length.ToString());
            Func<string, double> num = t => t.Length == 0 ? -1 : double.Parse(t, CultureInfo.InvariantCulture);
            foreach (Match m in table)
            {
                RenderMarks.Entry e = Array.Find(RenderMarks.All, x => x.Key == m.Groups[1].Value);
                Same("marks: " + m.Groups[1].Value + " in the launcher", (e != null).ToString(), "True");
                if (e == null) continue;
                Same("marks: " + e.Key + " as larp-game has it", e.S + " " + e.X + " " + e.Larp + " " + e.From + " " + (e.Issue ?? "") + "|" + (e.What ?? ""),
                    num(m.Groups[2].Value) + " " + num(m.Groups[3].Value) + " " + num(m.Groups[4].Value) + " " + num(m.Groups[5].Value) + " " + m.Groups[6].Value + "|" + m.Groups[7].Value);
                Same("marks: " + e.Key + "'s label is F10's", Regex.IsMatch(rs, "console_field\\(\"" + e.Key + "\", \"" + Regex.Escape(e.Label) + "\"").ToString(), "True");
            }
            // F10's question, word for word (larp-game settings.rs tests the same text).
            Same("marks: lamp shadows medium", RenderMarks.Warning(new Opt(Group.Picture, "t", "Ray-traced local shadows", "default", new string[] { "default", "medium" }, new string[] { "Default", "Medium" }, "") { Ini = "rt_local_shadows" }, "medium"),
                "Ray-traced local shadows medium: known issue #244, black 16 x 16 blocks in lamp shadows. Not a console default. Apply anyway?");
            Same("marks: structures ultra+", RenderMarks.Warning(new Opt(Group.Picture, "t", "Ray-tracing structure quality", "default", new string[] { "default", "ultra+" }, new string[] { "Default", "Ultra+" }, "") { Ini = "bvh_quality" }, "ultra+"),
                "Ray-tracing structure quality ultra+: not a console default. Apply anyway?");
            // Unmarked: larp's default (soft shadows Low), a console's (soft shadows High), default.
            foreach (string[] k in new string[][] { new string[] { "shadow_soft_shadows", "low" }, new string[] { "shadow_soft_shadows", "high" }, new string[] { "bvh_quality", "high" }, new string[] { "rt_local_shadows", "default" } })
                Same("marks: " + k[0] + " " + k[1] + " asks nothing", RenderMarks.Why(k[0], k[1]) ?? "(none)", "(none)");
            // The Ray tracing row: Auto and Low ask nothing; Ultra, High and Medium name what they set.
            Opt rays = Array.Find(opts, o => o.Key == "raytracing");
            Same("marks: ray tracing auto", RenderMarks.Warning(rays, "auto") ?? "(none)", "(none)");
            Same("marks: ray tracing low", RenderMarks.Warning(rays, "low") ?? "(none)", "(none)");
            Same("marks: ray tracing custom", RenderMarks.Warning(rays, "custom") ?? "(none)", "(none)");
            Same("marks: ray tracing ultra", RenderMarks.Warning(rays, "ultra"),
                "Ray tracing Ultra sets values the consoles don't use by default: Ray-tracing structure quality ultra: not a console default; Ray-traced distant lights on: not a console default. Apply anyway?");
            Same("marks: ray tracing high", RenderMarks.Warning(rays, "high"),
                "Ray tracing High sets values the consoles don't use by default: Ray-traced distant lights on: not a console default. Apply anyway?");
            Same("marks: ray tracing medium", RenderMarks.Warning(rays, "medium"),
                "Ray tracing Medium sets values the consoles don't use by default: Ray-tracing structure quality medium: not a console default. Apply anyway?");
        }

        static void Rows(Opt[] opts, string repo)
        {
            string[] branches = { "origin/feat/larp-screenfx", "origin/port/community-features", "origin/feat/larp-mfg" };
            List<string> settings = new List<string>(new string[] { File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs")) });
            foreach (string b in branches) settings.Add(Git(repo, "show " + b + ":crates/larp-game/src/settings.rs"));
            StringBuilder rust = new StringBuilder();
            foreach (string dir in new string[] { "crates", "apps" })
                foreach (string f in Directory.GetFiles(Path.Combine(repo, dir), "*.rs", SearchOption.AllDirectories)) rust.Append(File.ReadAllText(f));
            string all = rust.ToString();
            // One rule for "locked" (Opt.Locked, hidden unless Developer mode is on): the game's. settings.rs holds back
            // in a player's run only what HELD_BACK names (1.3.1, as in 1.3 RC4: the ray-tracing structures and sun and
            // lamp shadows Low alone), mirrored here by the Ray tracing row's PlayerValues; no other row that writes
            // settings.ini is locked or offers a player fewer values.
            Same("settings.rs holds back the structures and sun and lamp shadows alone in a player's run",
                Regex.Match(settings[0], "const HELD_BACK: &\\[\\(&str, &\\[Choice\\]\\)\\] = &\\[(.*?)\\];").Groups[1].Value,
                "(\"bvh_quality\", QUALITY_BVH), (\"rt_directional_shadows\", QUALITY), (\"rt_local_shadows\", QUALITY)");
            Same("settings.rs holds nothing else back", Regex.IsMatch(settings[0], "const (QUALITY_UP_TO_HIGH|TITLE_ONLY):").ToString(), "False");
            foreach (Opt o in opts)
                if (o.Ini != null || o.Inis != null)
                    Same(o.Key + ": writes settings.ini, which the game holds nothing of but the held three: shown, every value",
                        (!o.Locked && (o.Key == "raytracing" ? string.Join(" ", o.PlayerValues) == "auto low custom" : o.PlayerValues == null)).ToString(), "True");
            foreach (Opt o in opts)
            {
                Same(o.Key + ": a name for every value", o.Names.Length.ToString(), o.Values.Length.ToString());
                Same(o.Key + ": its default is in its list", (Array.IndexOf(o.Values, o.Otherwise) >= 0).ToString(), "True");
                Same(o.Key + ": no name says (default); the list tags it", string.Join("|", o.Names).Contains("default").ToString(), "False");
                foreach (string[] per in new string[][] { o.Sets, o.Notes, o.Tags, o.NamesFor == null ? null : o.NamesFor(new Store()) })
                    if (per != null) Same(o.Key + ": one for every value", per.Length.ToString(), o.Values.Length.ToString());
                if (o.Ini == null && o.Inis == null && o.Env == null)
                    Same(o.Key + ": used by the launcher itself", (Array.IndexOf(new string[] { "window", "display", "console", "priority", "precompile", "intro", "rr" }, o.Key) >= 0).ToString(), "True");
                if (o.Env != null && !all.Contains("\"" + o.Env + "\""))
                {
                    string on = Array.Find(branches, b => Git(repo, "grep -l -w " + o.Env + " " + b + " -- crates apps").Length > 0);
                    Same(o.Key + ": larp reads " + o.Env, (on != null).ToString(), "True");
                    Console.WriteLine("note " + o.Key + ": " + o.Env + " is read on " + on + ", not in this tree yet");
                }
                if (o.Inis != null)
                {
                    Same(o.Key + ": texts for every value", o.Presets.Length.ToString(), o.Values.Length.ToString());
                    for (int k = 0; k < o.Inis.Length; k++)
                    {
                        // A title's field (untested) or one whose default is the console's (console_field): its list, a
                        // player's; HELD_BACK's whole one for a held key in Developer mode.
                        Match m = Regex.Match(settings[0], "(?:untested|console_field)\\(\"" + o.Inis[k] + "\",[^\n]*?Kind::\\w+, (\\w+), When");
                        string list = Regex.Match(settings[0], "const " + m.Groups[1].Value + ": &\\[Choice\\] = &\\[(.*?)\\];").Groups[1].Value;
                        Match held = Regex.Match(settings[0], "\\(\"" + o.Inis[k] + "\", (\\w+)\\)");
                        string whole = held.Success ? Regex.Match(settings[0], "const " + held.Groups[1].Value + ": &\\[Choice\\] = &\\[(.*?)\\];").Groups[1].Value : list;
                        Same(o.Key + ": settings.ini has " + o.Inis[k], (m.Success && list.Length > 0 && whole.Length > 0).ToString(), "True");
                        for (int n = 0; n < o.Presets.Length; n++)
                        {
                            string[] texts = o.Presets[n];
                            string offered = o.Offers(o.Values[n], false) ? list : whole;
                            if (texts != null) Same(o.Key + " " + o.Values[n] + ": " + o.Inis[k] + " takes " + texts[k], (texts[k] == "default" || offered.Contains("c(\"" + texts[k] + "\"")).ToString(), "True");
                        }
                    }
                }
                if (o.Ini == null) continue;
                List<string> takes = new List<string>(new string[] { "default" });
                for (int n = 0; n < settings.Count; n++)
                {
                    Match m = Regex.Match(settings[n], "key: \"" + o.Ini + "\",.*?choices: (SWITCH|&\\[(.*?)\\]|[A-Z_]+),\\s*when:", RegexOptions.Singleline);
                    if (!m.Success) continue;
                    // A list of its own name (MOUSE_SENS): its const's.
                    string named = m.Groups[1].Value != "SWITCH" && !m.Groups[1].Value.StartsWith("&")
                        ? Regex.Match(settings[n], "const " + m.Groups[1].Value + ": &\\[Choice\\] =\\s*&\\[(.*?)\\];", RegexOptions.Singleline).Groups[1].Value : null;
                    if (takes.Count == 1 && n > 0) Console.WriteLine("note " + o.Key + ": settings.ini has " + o.Ini + " on " + branches[n - 1] + ", not in this tree yet");
                    if (m.Groups[1].Value == "SWITCH") takes.AddRange(new string[] { "off", "on" });
                    foreach (Match c in Regex.Matches(named ?? m.Groups[2].Value, "c\\(\"([^\"]*)\"")) takes.Add(c.Groups[1].Value);
                }
                Same(o.Key + ": settings.ini has " + o.Ini, (takes.Count > 1).ToString(), "True");
                // A row that Takes its own values (resolution's sizes) and its Custom need no entry.
                foreach (string v in o.Values)
                    if (o.Takes == null || !(o.Takes(v) || v == "custom")) Same(o.Key + ": " + o.Ini + " takes " + v, takes.Contains(v).ToString(), "True");
            }
            Same("--console takes series-x and series-s", all.Contains("SeriesX,").ToString() + all.Contains("SeriesS,").ToString(), "TrueTrue");
            // The sizes: auto, Custom, or a size larp takes as it is (resolution.rs fit); larp's own list is such.
            foreach (string v in Array.Find(opts, o => o.Key == "resolution").Values)
                Same("resolution: larp takes " + v, (v == "auto" || v == "custom" || Settings.FitSize(v) == v).ToString(), "True");
            foreach (Match c in Regex.Matches(Regex.Match(settings[0], "key: \"resolution\",.*?when:", RegexOptions.Singleline).Value, @"c\(""(\d+x\d+)"""))
                Same("resolution: larp's " + c.Groups[1].Value + " is a size as it is", Settings.FitSize(c.Groups[1].Value), c.Groups[1].Value);
        }

        static string Touch(string file, string text, int daysAgo)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(file));
            File.WriteAllText(file, text);
            File.SetLastWriteTimeUtc(file, DateTime.UtcNow.AddDays(-daysAgo));
            return file;
        }

        // Bringing things over from an older larp-dilih folder beside this one (CarryOver), in temporary folders.
        // The Controls page's mode (1.3.2, owner: "a simple keyboard and mouse or controller button to select mode then
        // the options for each"): Keyboard & Mouse (1.3.1's default, LARP_CONTROLS unset) or Controller (LARP_CONTROLS=pad).
        static void ControlModeTests(Opt[] opts)
        {
            Opt mode = Array.Find(opts, o => o.Key == "controls");
            Same("mode: the Controls page's first row, two choices", Settings.In(opts, Group.Controls)[0].Key + " " + string.Join("|", mode.Names) + " " + mode.Kind, "controls Keyboard & Mouse|Controller Segments");
            Same("mode: Keyboard & Mouse by default, as 1.3.1 (no LARP_CONTROLS)", Settings.Value(new Store(), opts, "controls") + " " + Env(new Store(), opts).Contains("LARP_CONTROLS"), "kbm False");
            Same("mode: a stored value no list has is Keyboard & Mouse", Settings.Value(Stored("controls", "keyboard+pad"), opts, "controls") + " " + Settings.PadOnly(Stored("controls", "keyboard+pad")), "kbm False");
            // Controller: LARP_CONTROLS=pad, and none of the keyboard and mouse rows' variables.
            Same("mode: Controller", Env(Stored("controls", Settings.PadMode, "mouse_mode", "stick", "mouse_invert", "on", "vehicle_auto_center", "off"), opts),
                "LARP_CONTROLS=pad LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("mode: Keyboard & Mouse keeps the mouse rows", Env(Stored("controls", "kbm", "mouse_invert", "on"), opts).Contains("LARP_MOUSE_INVERT_Y=1") + " " + Env(Stored("controls", "kbm"), opts).Contains("LARP_CONTROLS"), "True False");
            // The prompts row stays in both: Automatic sets nothing (larp follows the device; with Controller the pad's pictures).
            Same("mode: the prompts are the row's", Env(Stored("controls", Settings.PadMode, "prompts", "playstation"), opts).Contains("LARP_PROMPTS=playstation") + " " + Env(Stored("controls", Settings.PadMode), opts).Contains("LARP_PROMPTS"), "True False");
            // Further switches still override it (testers).
            Same("mode: Further switches win", Env(Stored("controls", Settings.PadMode, "extra", "CONTROLS=mnk"), opts).Contains("LARP_CONTROLS=mnk") + " " + Env(Stored("extra", "LARP_CONTROLS=pad"), opts).Contains("LARP_CONTROLS=pad"), "True True");
            // What each mode shows: the keyboard and mouse section with Keyboard & Mouse, a controller's rows with Controller.
            Store kbm = Stored("controls", "kbm"), pad = Stored("controls", Settings.PadMode);
            Func<Store, Group, string> rows = (st, g) => string.Join(",", Array.ConvertAll(Array.FindAll(Settings.In(opts, g), o => Settings.ShownIn(o, st)), o => o.Key));
            Same("mode: Keyboard & Mouse's Controls rows", rows(kbm, Group.Controls), "controls,prompts");
            Same("mode: Controller's Controls rows", rows(pad, Group.Controls), "controls,prompts,pad_rumble,pad_first_person_hold,ds_triggers,ds_trigger_strength,ds_haptics,ds_lightbar");
            Same("mode: the keyboard and mouse rows", rows(kbm, Group.Keyboard) + " / " + rows(pad, Group.Keyboard), "native_input,mouse_mode,mouse_sens,aim_sens,vehicle_sens,mouse_invert,vehicle_auto_center / ");
            Same("mode: the other pages show every row", (rows(pad, Group.Display) == rows(kbm, Group.Display) && rows(kbm, Group.Display).Length > 0).ToString(), "True");
            // As the page lays them out: the panels as tall as the rows each mode shows.
            Func<Store, Group, int> high = (st, g) => new OptionsPanel(st, new HelpPane(), 500, Settings.In(opts, g), delegate { }).Height;
            Same("mode: laid out", high(kbm, Group.Controls) + " " + high(pad, Group.Controls) + " " + (high(kbm, Group.Keyboard) > 0) + " " + high(pad, Group.Keyboard),
                (OptionsPanel.RowPitch + OptionsPanel.RowHeight) + " " + (7 * OptionsPanel.RowPitch + OptionsPanel.RowHeight) + " True 0");
            // A new install's first start: Controller when a controller is connected, else Keyboard & Mouse.
            Same("mode: a new install's", Settings.FirstMode(0) + " " + Settings.FirstMode(1) + " " + Settings.FirstMode(2), "kbm pad pad");
            // Keys reach: hidden in a player's run, which takes the stand-in pad whatever launcher.ini says; Developer mode
            // shows it and honours The game.
            Opt reach = Array.Find(opts, o => o.Key == "native_input");
            Same("keys reach: hidden for players, shown in Developer mode", (reach.Shown(false) == null) + " " + (reach.Shown(true) != null) + " " + reach.Locked, "True True False");
            Same("keys reach: a player's stored The game is the stand-in pad", Settings.Value(Stored("native_input", "native"), opts, "native_input") + " " + Settings.Value(new Store(), opts, "native_input"), "pad pad");
            Same("keys reach: Developer mode keeps The game", Settings.Value(Stored("native_input", "native", "extra", "DEV=1"), opts, "native_input") + " " + Env(Stored("native_input", "native", "extra", "DEV=1"), opts).Contains("LARP_NATIVE_INPUT=1"), "native True");
        }

        static void ResetKeysTests(Opt[] opts)
        {
            Store s = new Store();
            s.Set("mouse_sens", "2"); s.Set("mouse_invert", "on"); s.Set("native_input", "native"); s.Set("bindings", @"X:\gone\bindings.ini");
            s.Set("upscaler", "fsr");
            KeyBindings.ResetRows(s, opts);
            Same("reset keys: section rows back to default, bindings cleared, other pages untouched",
                Settings.Value(s, opts, "mouse_sens") + " " + Settings.Value(s, opts, "mouse_invert") + " " + Settings.Value(s, opts, "native_input") + " [" + s.Get("bindings", "") + "] " + s.Get("upscaler", ""),
                "default off pad [] fsr");
        }

        static void CarryOverTests(Opt[] opts)
        {
            string top = Path.Combine(Path.GetTempPath(), "larp-launcher-test-carry-" + Guid.NewGuid().ToString("N"));
            string here = Path.Combine(top, "larp-dilih-new"), a = Path.Combine(top, "larp-dilih-a"), b = Path.Combine(top, "larp-dilih-b"), game = Path.Combine(top, "game");
            try
            {
                Touch(Path.Combine(here, @"bin\larp.exe"), "", 0);
                Touch(Path.Combine(here, "controls.ini"), "[general]\r\njump = Space\r\n", 0);
                Touch(Path.Combine(a, "larp-launcher.exe"), "", 5);
                Directory.CreateDirectory(Path.Combine(a, "data"));
                Touch(Path.Combine(b, @"bin\larp.exe"), "", 9);
                Touch(Path.Combine(b, @"data\7952987A\saves\0009000000000001\slot"), "save", 9);
                Touch(Path.Combine(b, @"data\7952987A\settings.ini"), "[picture]\nupscaler = fsr\nframe_rate = 40\ngone_option = 1\n", 9);
                Touch(Path.Combine(b, @"cache\pipelines.bin"), "shaders", 9);
                Touch(Path.Combine(b, "controls.ini"), "[general]\njump = Space\n", 9);
                // A game folder that also has a launcher and data\ (and is the newest): never a source.
                Touch(Path.Combine(game, "larp-launcher.exe"), "", 0);
                Touch(Path.Combine(game, "shaders.rpf"), "", 0);
                Directory.CreateDirectory(Path.Combine(game, "data"));
                Directory.CreateDirectory(Path.Combine(top, @"no-data\bin"));
                Touch(Path.Combine(top, @"no-data\larp-launcher.exe"), "", 0);

                Same("carry: newest older folder", Path.GetFileName(CarryOver.Newest(here, false)), "larp-dilih-a");

                // A release unpacked into a folder of its own: Larp-dilih-1.2.4.1\larp-dilih-old beside Larp-dilih-1.3\larp-dilih-new2
                // (players: the bring-over found nothing, and picking the outer folder was refused).
                string nested = Path.Combine(top, "nested"), oldIn = Path.Combine(nested, @"Larp-dilih-1.2.4.1\larp-dilih-old"), newIn = Path.Combine(nested, @"Larp-dilih-1.3\larp-dilih-new2");
                Touch(Path.Combine(oldIn, "larp-launcher.exe"), "", 3);
                Touch(Path.Combine(oldIn, @"data\7952987A\saves\0009000000000001\slot"), "save", 3);
                Touch(Path.Combine(newIn, @"bin\larp.exe"), "", 0);
                Same("carry: nested, found at the first start", Path.GetFileName(CarryOver.Newest(newIn, true) ?? ""), "larp-dilih-old");
                Same("carry: nested, the outer folder picked", Path.GetFileName(CarryOver.Resolve(Path.Combine(nested, "Larp-dilih-1.2.4.1"))), "larp-dilih-old");
                Same("carry: nested, an install picked as it is", CarryOver.Resolve(oldIn) == oldIn ? "same" : "changed", "same");
                Same("carry: nested, the outer folder is not refused once resolved", (CarryOver.Refuse(CarryOver.Resolve(Path.Combine(nested, "Larp-dilih-1.2.4.1")), newIn) ?? "ok"), "ok");
                Same("carry: newest with saves", Path.GetFileName(CarryOver.Newest(here, true)), "larp-dilih-b");
                Same("carry: refused", (CarryOver.Refuse(game, here) ?? "").Contains("game's folder") + " " + (CarryOver.Refuse(here, here) ?? "").Contains("own folder") + " " + (CarryOver.Refuse(here + "\\", here) != null) + " " + (CarryOver.Refuse(top, here) != null) + " " + (CarryOver.Refuse(b, here) == null),
                    "True True True True True");
                Same("carry: backup name", CarryOver.BackupName(@"X:\none\data", new DateTime(2026, 12, 7, 15, 30, 0)), @"X:\none\data.before-carry-over-20261207-1530");
                Directory.CreateDirectory(Path.Combine(here, "data.before-carry-over-20261207-1530"));
                Same("carry: backup name taken", Path.GetFileName(CarryOver.BackupName(Path.Combine(here, "data"), new DateTime(2026, 12, 7, 15, 30, 0))), "data.before-carry-over-20261207-1530-2");
                Directory.Delete(Path.Combine(here, "data.before-carry-over-20261207-1530"));
                Same("carry: move on the same drive only", CarryOver.SameDrive(@"C:\a\x", @"c:\b") + " " + CarryOver.SameDrive(@"C:\a", @"D:\a"), "True False");
                Same("carry: controls differ (line ends no) / text / none here / none there",
                    CarryOver.ControlsDiffer(Path.Combine(b, "controls.ini"), Path.Combine(here, "controls.ini")) + " " + CarryOver.ControlsDiffer(Path.Combine(here, "controls.ini"), Touch(Path.Combine(top, "mine.ini"), "jump = E", 0))
                    + " " + CarryOver.ControlsDiffer(Path.Combine(b, "controls.ini"), Path.Combine(top, "none.ini")) + " " + CarryOver.ControlsDiffer(Path.Combine(top, "none.ini"), Path.Combine(here, "controls.ini")), "False True True False");
                Touch(Path.Combine(b, "BUILD.txt"), "larp-dilih tester package larp-dilih-1a2b3c4\r\nBuilt ...", 9);
                Same("carry: version", CarryOver.Version(b) + " / " + CarryOver.Version(a), "larp-dilih-1a2b3c4 / (version not known)");


                // The first start: asked while there are no saves here; never after "Don't ask again".
                Store s = new Store();
                string source;
                Same("carry: asked at the first start", CarryOver.ShouldAsk(s, here, out source) + " " + Path.GetFileName(source ?? ""), "True larp-dilih-b");
                // A copy cancelled leaves nothing behind; a copy keeps the source and backs up what was here.
                Touch(Path.Combine(here, @"data\7952987A\settings.ini"), "[picture]\nupscaler = dlss\n", 0);
                DateTime now = new DateTime(2026, 12, 7, 15, 30, 0);
                string cancelled = "no";
                try { CarryOver.Carry(Path.Combine(b, "data"), Path.Combine(here, "data"), false, now, n => { }, () => true); }
                catch (OperationCanceledException) { cancelled = "yes"; }
                Same("carry: cancelled copy", cancelled + " " + File.ReadAllText(Path.Combine(here, @"data\7952987A\settings.ini")).Trim() + " " + Directory.Exists(Path.Combine(here, "data.carrying")), "yes [picture]\nupscaler = dlss False");
                long counted = 0;
                string kept = CarryOver.Carry(Path.Combine(b, "data"), Path.Combine(here, "data"), false, now, n => counted += n, () => false);
                Same("carry: data copied, old kept, backup made", Path.GetFileName(kept) + " " + File.Exists(Path.Combine(b, @"data\7952987A\saves\0009000000000001\slot")) + " " + CarryOver.HasSaves(Path.Combine(here, "data")) + " " + (counted == CarryOver.Size(Path.Combine(b, "data"))),
                    "data.before-carry-over-20261207-1530 True True True");
                Same("carry: no question once saves are here", CarryOver.ShouldAsk(new Store(), here, out source).ToString(), "False");
                Same("carry: cache moved", CarryOver.Carry(Path.Combine(b, "cache"), Path.Combine(here, "cache"), true, now, n => { }, () => false) + " " + Directory.Exists(Path.Combine(b, "cache")) + " " + File.Exists(Path.Combine(here, @"cache\pipelines.bin")), " False True");
                // The rows from the carried settings.ini: its values in, a key this version lacks ignored, a row it lacks at its default.
                Store rows = Stored("synced", "1");
                Settings.Pull(rows, opts, Path.Combine(here, @"data\7952987A\settings.ini"));
                Same("carry: settings reloaded", Settings.Value(rows, opts, "upscaler") + " " + Settings.Value(rows, opts, "fps") + " " + Settings.Value(rows, opts, "hud_scale") + " " + rows.Has("gone_option"), "fsr 40 100% False");
                // A data folder set inside the old folder points here after it is carried.
                Store folders = Stored("data_dir", Path.Combine(b, "data"), "cache_dir", @"Z:\elsewhere\cache");
                CarryOver.Repoint(folders, b, here, true, true);
                Same("carry: folders pointed here", folders.Get("data_dir", "") + "|" + folders.Get("cache_dir", ""), Path.Combine(here, "data") + @"|Z:\elsewhere\cache");

                Directory.Delete(Path.Combine(here, "data"), true);
                CarryOver.NeverAsk(Store.Load());
                Same("carry: don't ask again kept", Store.Load().Get(CarryOver.AskKey, "") + " " + CarryOver.ShouldAsk(Store.Load(), here, out source), "never False");
            }
            finally { try { Directory.Delete(top, true); } catch (IOException) { } try { Directory.Delete(Store.Dir, true); } catch (IOException) { } }
        }

        // The Controls page's list: the built-in keymap with a controls.ini over it, as larp merges them.
        static void KeyBindingsTests()
        {
            string keymap = KeyBindings.Default();
            Same("key bindings: the keymap is built in", keymap.Contains("[foot]") && keymap.Contains("move_forward = W") ? "yes" : "no", "yes");
            Func<List<string[]>, string, string, string> keys = (list, sec, action) =>
            {
                string[] r = list.Find(x => x[0] == sec && x[1] == action);
                return r == null ? "(none)" : r[2] + " | " + r[3];
            };
            List<string[]> plain = KeyBindings.Merged(keymap, "");
            Same("key bindings: the keymap's own", keys(plain, "foot", "melee"), "X | held");
            Same("key bindings: a tap", keys(plain, "foot", "crouch"), "Ctrl, C | tap");
            Same("key bindings: unbound", keys(plain, "general", "look_left"), " | held");
            // A line of the file wins; the key it binds leaves the keymap's actions in that section only.
            List<string[]> mine = KeyBindings.Merged(keymap, "[foot]\nreload = Mouse4\njump = R | tap\n");
            Same("key bindings: the file's line", keys(mine, "foot", "jump"), "R | tap");
            Same("key bindings: its key leaves the section's others", keys(mine, "foot", "reload"), "Mouse4 | held");
            Same("key bindings: other sections keep it", keys(mine, "general", "radio_menu"), "R | held");
            // Lines before any section: [general], [foot] and [menu].
            List<string[]> old = KeyBindings.Merged(keymap, "pause = P\n");
            Same("key bindings: an old file's line", keys(old, "general", "pause") + " / " + keys(old, "menu", "back"), "P | held / Esc, Backspace, Mouse2 | held");
            // Melee is X in every situation (1.3 RC4); a file's own melee line shows as written, Mouse1 too.
            Same("key bindings: melee on X", keys(plain, "vehicle", "melee") + " / " + keys(plain, "bicycle", "melee") + " / " + keys(plain, "swim", "melee"), "X | held / X | held / X | held");
            Same("key bindings: a file's Mouse1 melee", keys(KeyBindings.Merged(keymap, "[foot]\nmelee = Mouse1, X\n"), "foot", "melee"), "Mouse1, X | held");
            Same("melee: no left-click row", (Array.Find(Settings.Options(), o => o.Key == "melee_on_mouse1") == null).ToString(), "True");
            string text = KeyBindings.Text(plain);
            Same("key bindings: the list has every situation", (text.Contains("On foot  [foot]") && text.Contains("Menus and the map  [menu]") && text.Contains("Cycling  [bicycle]")).ToString(), "True");
            // larp can neither read nor set the game's control scheme: the list says which one its keys are for.
            Same("key bindings: the scheme's note first", text.StartsWith(KeyBindings.Scheme).ToString() + KeyBindings.Scheme.Contains("default control scheme") + KeyBindings.Scheme.Contains("Classic"), "TrueTrueFalse");
            // controls.ini where larp reads it: above bin\, else beside larp.exe, else the package's folder.
            string root = Path.Combine(Path.GetTempPath(), "larp-keys-test-" + Guid.NewGuid().ToString("N"));
            string bin = Path.Combine(root, "bin");
            Directory.CreateDirectory(bin);
            try
            {
                string larp = Path.Combine(bin, "larp.exe");
                Same("controls.ini: none yet", KeyBindings.IniPath(larp), Path.Combine(root, "controls.ini"));
                File.WriteAllText(Path.Combine(bin, "controls.ini"), "x");
                Same("controls.ini: beside larp.exe", KeyBindings.IniPath(larp), Path.Combine(bin, "controls.ini"));
                KeyBindings.Reset(Path.Combine(bin, "controls.ini"));
                Same("controls.ini: reset keeps the old one", File.ReadAllText(Path.Combine(bin, "controls.ini.bak")), "x");
                Same("controls.ini: reset writes the keymap", File.ReadAllText(Path.Combine(bin, "controls.ini")).Contains("[aircraft]").ToString(), "True");
            }
            finally { Directory.Delete(root, true); }
        }

        // The default keyboard and mouse bindings (1.3): the bindings.ini beside larp.exe unless controls.ini or a file
        // of the player's own is chosen (Folders > Mouse and keys), native input is on or Further switches say pads only.
        // Mouse and keys (1.3): controls.ini by default (the merged keymap); the simple controller layout (the
        // bindings.ini beside larp.exe) or a bindings.ini of the player's own when chosen. And the once-only top-up of
        // a 1.2 controls.ini.
        static void DefaultBindingsTests(Opt[] opts, string repo)
        {
            string shippedText = File.ReadAllText(Path.Combine(repo, @"crates\larp-hle\src\modules\gameinput\bindings.txt"));
            Same("bindings.ini: the simple layout is built in, as the repository has it", (KeyBindings.DefaultBindings().Replace("\r\n", "\n") == shippedText.Replace("\r\n", "\n")).ToString(), "True");
            Same("bindings.ini: the owner's file, with the look keys", (shippedText.Contains("Sensitivity = 0.135") && shippedText.Contains("A = Space, Enter") && shippedText.Contains("Sprint = Shift") && shippedText.Contains("RS = Mouse3") && shippedText.Contains("LookLeft = J")).ToString(), "True");
            string root = Path.Combine(Path.GetTempPath(), "larp-bindings-test-" + Guid.NewGuid().ToString("N"));
            string larp = Path.Combine(root, @"bin\larp.exe"), shipped = Path.Combine(root, @"bin\bindings.ini"), mine = Path.Combine(root, "mine.ini");
            string controls = Path.Combine(root, "controls.ini");
            Func<Store, string> given = s =>
            {
                string v;
                return Settings.Environment_(s, opts, larp).TryGetValue("LARP_MNK_BINDINGS", out v) ? v : "(controls.ini)";
            };
            try
            {
                Touch(larp, "", 0);
                Touch(mine, "A = Space\r\n", 0);
                Same("bindings: the simple layout, but none shipped", given(Stored("bindings", Settings.SimpleKeys)), "(controls.ini)");
                Same("bindings: its row says so", Settings.BindingsShown(Stored("bindings", Settings.SimpleKeys), opts, larp), "(simple controller layout, but no bindings.ini beside larp.exe: controls.ini)");
                Touch(shipped, shippedText, 0);
                Same("bindings: the default is controls.ini (nothing set, every player)", given(new Store()), "(controls.ini)");
                Same("bindings: the default's row", Settings.BindingsShown(new Store(), opts, larp), "(default: controls.ini) " + controls);
                Same("bindings: a 1.3 test build's controls.ini choice is the default", given(Stored("bindings", Settings.ControlsKeys)) + " " + Settings.BindingsShown(Stored("bindings", Settings.ControlsKeys), opts, larp), "(controls.ini) (default: controls.ini) " + controls);
                Same("bindings: the simple layout chosen", given(Stored("bindings", Settings.SimpleKeys)), shipped);
                Same("bindings: its row", Settings.BindingsShown(Stored("bindings", Settings.SimpleKeys), opts, larp), "Simple controller layout (bindings.ini) " + shipped);
                Same("bindings: the simple layout with native input, as chosen", given(Stored("bindings", Settings.SimpleKeys, "native_input", "native")), shipped);
                Same("bindings: a picked file wins", given(Stored("bindings", mine)), mine);
                Same("bindings: Controller gives no bindings.ini (the keyboard stays out)", given(Stored("bindings", mine, "controls", Settings.PadMode)) + " " + given(Stored("bindings", Settings.SimpleKeys, "controls", Settings.PadMode)), "(controls.ini) (controls.ini)");
                Same("bindings: a picked file's row", Settings.BindingsShown(Stored("bindings", mine), opts, larp), mine);
                Same("bindings: a picked file that is gone gives the default (#231)", given(Stored("bindings", Path.Combine(root, "gone.ini"))), "(controls.ini)");
                Same("bindings: Further switches name one", given(Stored("extra", "LARP_MNK_BINDINGS=" + mine)), mine);
                // Reset controls: a changed bindings.ini back to the shipped one, the changed one kept; nothing else written.
                Same("bindings.ini: reset leaves the shipped one alone", KeyBindings.ResetBindings(shipped).ToString(), "False");
                File.WriteAllText(shipped, "A = Space\r\n");
                Same("bindings.ini: reset puts a changed one back", KeyBindings.ResetBindings(shipped) + " " + (File.ReadAllText(shipped).Replace("\r\n", "\n") == shippedText.Replace("\r\n", "\n")) + " " + File.ReadAllText(shipped + ".bak").Trim(), "True True A = Space");
                File.Delete(shipped);
                Same("bindings.ini: reset makes none where there was none", KeyBindings.ResetBindings(shipped) + " " + File.Exists(shipped), "False False");
                Store reset = Stored("bindings", Settings.SimpleKeys);
                KeyBindings.ResetRows(reset, opts);
                Same("bindings: reset controls goes back to the default", reset.Get("bindings", "x"), "");

                // The top-up of an older controls.ini: the keymap of then, pause as it was.
                string keymap = KeyBindings.Default().Replace("\r\n", "\n");
                Same("keymap 1.3 RC5: map, handbrake, bike lean", (keymap.Contains("\nmap = M | held\n") && keymap.Contains("\nhandbrake = Space | held\n") && keymap.Contains("\nlean_forward = Shift | held\nlean_back = Ctrl | held\n")).ToString(), "True");
                Same("keymap 1.3 RC4: look up/down I K, no left/right keys, detonate J", (keymap.Contains("\nlook_left =  | held\n") && keymap.Contains("\nlook_up = I | held\n") && keymap.Contains("\ndetonate = J | tap\n")).ToString(), "True");
                string old = keymap.Replace("pause = Esc, P | held", "pause = Esc | held");
                File.WriteAllText(controls, old.Replace("\n", "\r\n"));
                Same("top-up: an older file", KeyBindings.TopUp(controls), "[general] pause = Esc, P | held");
                Same("top-up: the file is 1.3's keymap now, the old one kept", (File.ReadAllText(controls).Replace("\r\n", "\n") == keymap) + " " + (File.ReadAllText(controls + ".before-1.3").Replace("\r\n", "\n") == old), "True True");
                Same("top-up: a second time does nothing", KeyBindings.TopUp(controls), "");
                // The player's own lines stay: a changed map, an emptied handbrake, V bound to something else.
                File.WriteAllText(controls, "[general]\r\nmap = M, N | held\r\n[vehicle]\r\nhandbrake =  | held\r\n");
                Same("top-up: the player's lines stay", KeyBindings.TopUp(controls) + "|" + File.ReadAllText(controls), "|[general]\r\nmap = M, N | held\r\n[vehicle]\r\nhandbrake =  | held\r\n");
                File.WriteAllText(controls, "[foot]\r\ncover = Q | held\r\nreload = Mouse5 | held\r\n");
                Same("top-up: a key bound in the section keeps the line", KeyBindings.TopUp(controls) + "|" + File.ReadAllText(controls).Contains("cover = Q | held"), "[foot] cover kept (Mouse5 is reload's there)|True");
                // 1.3 RC5's added keys over an RC file's lines; a key the file binds elsewhere in the section keeps the line.
                File.WriteAllText(controls, "[general]\r\npause = Esc | held\r\nweapon_menu = Tab | held\r\nfocus = T | tap\r\nmap = P | held\r\n[foot]\r\ncover = Q | held\r\n[tab_menu]\r\nkeep_open = Tab | held\r\n");
                Same("top-up: RC5's added keys", KeyBindings.TopUp(controls), "[general] pause kept (P is map's there); [general] weapon_menu = Tab, Mouse4 | held; [general] focus = T, CapsLock | tap; [foot] cover = Q, Mouse5 | held; [tab_menu] keep_open = Tab, Mouse4 | held");
                Same("keymap RC5: the added keys", (keymap.Contains("\npause = Esc, P | held\n") && keymap.Contains("\nfocus = T, CapsLock | tap\n") && keymap.Contains("\nweapon_menu = Tab, Mouse4 | held\n") && keymap.Contains("\nkeep_open = Tab, Mouse4 | held\n") && keymap.Contains("\ncover = Q, Mouse5 | held\n")).ToString(), "True");
                File.Delete(controls);
                Same("top-up: no file, nothing", KeyBindings.TopUp(controls) + File.Exists(controls), "False");
                Same("top-up: the off switch", Settings.KeymapTopUpOff(Stored("extra", "LARP_KEYMAP_TOPUP=0")) + " " + Settings.KeymapTopUpOff(Stored("extra", "keymap_topup = 1")) + " " + Settings.KeymapTopUpOff(new Store()), "True False False");
            }
            finally { Directory.Delete(root, true); }
        }

        // Save a bug report: which files go in, the user name scrubbed, a file over the limit left out (and said).
        static void BugReportFiles()
        {
            string root = Path.Combine(Path.GetTempPath(), "larp-bugreport-test-" + Guid.NewGuid().ToString("N")), logs = Path.Combine(root, "logs");
            Directory.CreateDirectory(logs);
            try
            {
                DateTime now = new DateTime(2026, 12, 8, 12, 0, 0);
                Action<string, string, double> file = (name, text, hoursAgo) => { File.WriteAllText(Path.Combine(root, name), text); File.SetLastWriteTime(Path.Combine(root, name), now.AddHours(-hoursAgo)); };
                file(@"logs\larp-1.log", "old", 50);
                file(@"logs\larp-2.log", "yesterday", 20);
                file(@"logs\larp-3.log", @"save at C:\Users\Bob\AppData and c:/users/bob/x, not C:\Users\Bobby", 1);
                file(@"logs\precompile.log", "not a run", 0);
                file("settings.ini", "fps = 60", 0);
                file("launcher.ini", "game_exe=D:\\Profiles\\bob\\game.exe", 0);
                Func<DateTime, string> names = at => string.Join(" ", BugReport.Files(logs, at, Path.Combine(root, "settings.ini"), null, Path.Combine(root, "missing.ini"), Path.Combine(root, "launcher.ini"))
                    .ConvertAll(f => f.Key).ToArray());
                Same("bug report: files", names(now), "larp-3.log larp-2.log settings.ini launcher.ini");
                Same("bug report: the previous log only from the last 24 h", names(now.AddHours(10)), "larp-3.log settings.ini launcher.ini");
                Same("bug report: scrub", BugReport.Scrub(File.ReadAllText(Path.Combine(logs, "larp-3.log")), "bob", @"C:\Users\Bob"), @"save at C:\Users\<user>\AppData and c:/users/<user>/x, not C:\Users\Bobby");
                Same("bug report: scrub a profile elsewhere", BugReport.Scrub(@"D:\Profiles\bob\game.exe D:\\Profiles\\bob\\x", "bob", @"D:\Profiles\bob"), @"D:\Profiles\<user>\game.exe D:\\Profiles\\<user>\\x");
                string sys = BugReport.System_(null, null, false);
                Same("bug report: system.txt has its lines", (sys.Contains("Windows: ") && sys.Contains("Processor: ") && sys.Contains("RAM: ") && sys.Contains("Card: ") && sys.Contains(" Hz")).ToString(), "True");
                Same("bug report: system.txt says Developer mode", sys.Contains("Developer mode: off") + " " + BugReport.System_(null, null, true).Contains("Developer mode: ON (LARP_DEV=1"), "True True");
                // The shader heap's state is in system.txt (the line is there on any card; its words are tested with HeapWord).
                Same("bug report: system.txt says the shader heap", (sys.Contains("NVIDIA shader heap: ") && BugReport.System_(null, null, false, "declined -1").Contains("NVIDIA shader heap: ")).ToString(), "True");
                string zip = Path.Combine(root, "report.zip");
                BugReport.Write(zip, BugReport.Files(logs, now, Path.Combine(root, "settings.ini")), "Windows: test\r\n", 12, "bob", @"C:\Users\Bob");
                using (System.IO.Compression.ZipArchive z = new System.IO.Compression.ZipArchive(File.OpenRead(zip)))
                {
                    List<string> got = new List<string>();
                    foreach (System.IO.Compression.ZipArchiveEntry e in z.Entries) got.Add(e.FullName);
                    Same("bug report: zip entries (larp-3.log over the 12-byte test limit)", string.Join(" ", got.ToArray()), "larp-2.log settings.ini system.txt");
                    using (StreamReader r = new StreamReader(z.GetEntry("system.txt").Open()))
                        Same("bug report: the left-out file is said", r.ReadToEnd(), "Windows: test\r\nLeft out: larp-3.log (0 MB, over 0 MB)\r\n");
                }
            }
            finally { Directory.Delete(root, true); }
        }

        // The settings tier (1.3): recommended from the card, what each tier sets (its rows only), the shadow floors,
        // and when the first start asks.
        static void SettingsTiers(Opt[] opts)
        {
            Same("tier: 8 GB laptop", Tiers.FromSignature("NVIDIA GeForce RTX 4060 Laptop GPU|8|1080|16|16"), "low");
            Same("tier: 12 GB", Tiers.FromSignature("NVIDIA GeForce RTX 4070|12|1440|32|16"), "medium");
            Same("tier: 24 GB", Tiers.FromSignature("NVIDIA GeForce RTX 4090|24|1440|32|16"), "high");
            Same("tier: a decimal comma", Tiers.FromSignature("AMD Radeon RX 6700 XT|11,9|1440|32|16"), "medium");
            Same("tier: no card in the signature", Tiers.FromSignature("|0|1080|16|8"), "medium");
            Same("tier: as Machine.Card reads sizes", Tiers.Recommend("AMD Radeon RX 6600", 7.99) + " " + Tiers.Recommend("NVIDIA GeForce RTX 3080", 9.99)
                + " " + Tiers.Recommend("NVIDIA GeForce RTX 5080", 15.9) + " " + Tiers.Recommend("NVIDIA GeForce RTX 4090 Laptop GPU", 16)
                + " " + Tiers.Recommend("NVIDIA GeForce GTX 1080 Ti", 11) + " " + Tiers.Recommend(null, 0), "low medium high low medium medium");
            Func<string, string, string> values = (tier, card) =>
            {
                List<string> parts = new List<string>();
                foreach (KeyValuePair<string, string> p in Tiers.Values(tier, card)) parts.Add(p.Key + "=" + p.Value);
                return string.Join(" ", parts.ToArray());
            };
            Same("tier: low", values("low", "NVIDIA GeForce RTX 4060"), "textures=1 level down upscaler=dlss upscaler_mode=performance raytracing=auto framegen=off");
            Same("tier: low, AMD", values("low", "AMD Radeon RX 6600"), "textures=1 level down upscaler=fsr upscaler_mode=performance raytracing=auto framegen=off");
            Same("tier: medium", values("medium", "NVIDIA GeForce RTX 4070"), "textures=full upscaler=dlss upscaler_mode=balanced raytracing=auto framegen=2x");
            Same("tier: high", values("high", "NVIDIA GeForce RTX 4090"), "textures=full upscaler=dlss upscaler_mode=quality raytracing=auto framegen=2x");
            Same("tier: high, AMD", values("high", "AMD Radeon RX 7900 XTX"), "textures=full upscaler=fsr upscaler_mode=quality raytracing=auto framegen=2x");
            // Every value is its row's own; Ray tracing is Auto in every tier, which leaves each key at default (the game's
            // own for the console chosen), and no tier (nor a preset) writes soft shadows.
            Opt rays = Array.Find(opts, o => o.Key == "raytracing");
            Same("tier: no preset writes soft shadows", (Array.IndexOf(rays.Inis, "shadow_soft_shadows") < 0).ToString(), "True");
            foreach (string tier in Tiers.All)
                foreach (string card in new string[] { "NVIDIA GeForce RTX 4090", "NVIDIA GeForce GTX 1080 Ti", "AMD Radeon RX 7900 XTX", "Intel(R) Arc(TM) A770", null })
                {
                    foreach (KeyValuePair<string, string> p in Tiers.Values(tier, card))
                    {
                        Opt o = Array.Find(opts, x => x.Key == p.Key);
                        Same("tier " + tier + ": " + p.Key + "=" + p.Value + " is a row's value", (o != null && Array.IndexOf(o.Values, p.Value) >= 0).ToString(), "True");
                        Same("tier " + tier + ": no soft shadows", (p.Key.IndexOf("soft", StringComparison.Ordinal) < 0).ToString(), "True");
                        if (p.Key != "raytracing") continue;
                        Same("tier " + tier + ": ray tracing Auto", p.Value, "auto");
                        Same("tier " + tier + ": Auto leaves every key at default", string.Join(" ", rays.Presets[Array.IndexOf(rays.Values, p.Value)]), "default default default default default");
                    }
                    // Nothing the safe-settings rules would put right (frame generation 2x has its upscaler).
                    Store st = new Store();
                    Tiers.Apply(st, tier, card);
                    Same("tier " + tier + " on " + (card ?? "no card") + ": coherent", Coherent.Fix(st, card), "");
                }
            // Applying sets the tier's rows and nothing else; the picker's "now" follows the rows.
            Store s = Stored("fps", "60", "rr", "on", "resolution", "1920x1080", "framegen_by", "dlss", "textures", "2 levels down");
            Same("tier: the status line", Tiers.Apply(s, "low", "NVIDIA GeForce RTX 4060"), "Settings tier: Low end. DLSS Performance, textures 1 level down, ray tracing Auto, no frame generation. Each can still be changed in the lists.");
            Same("tier: only its rows", s.Get("fps", "") + " " + s.Get("rr", "") + " " + s.Get("resolution", "") + " " + s.Get("framegen_by", "") + " " + s.Get("textures", "") + " " + s.Get(Tiers.Key, ""),
                "60 on 1920x1080 dlss 1 level down low");
            Same("tier: now low", Tiers.Current(s, opts, "NVIDIA GeForce RTX 4060") ?? "none", "low");
            Tiers.Apply(s, "high", "NVIDIA GeForce RTX 4060");
            Same("tier: now high", Tiers.Current(s, opts, "NVIDIA GeForce RTX 4060") ?? "none", "high");
            s.Set("textures", "1 level down");
            Same("tier: a row changed, no tier", Tiers.Current(s, opts, "NVIDIA GeForce RTX 4060") ?? "none", "none");
            Same("tier: a new store's rows are no tier", Tiers.Current(new Store(), opts, "NVIDIA GeForce RTX 4090") ?? "none", "none");
            // The first start: a new store asks; a store from before (a launch recorded, a row set, a game picked, the
            // game's settings.ini there) is marked kept without asking; a chosen or kept tier is not asked again.
            Store fresh = new Store();
            Same("tier: a new store asks", Tiers.FirstRun(fresh, false) + " " + fresh.Get(Tiers.Key, "(none)"), "True (none)");
            Same("tier: a new store asks while unanswered", Tiers.FirstRun(fresh, false).ToString(), "True");
            foreach (Store old in new Store[] { Stored("synced", "1"), Stored("hw_signature", "NVIDIA GeForce RTX 4090|24|1440|32|16"), Stored("textures", "1 level down"),
                Stored("raytracing", "high"), Stored("game_exe", @"D:\game\game.exe") })
                Same("tier: a store from before keeps its settings", Tiers.FirstRun(old, false) + " " + old.Get(Tiers.Key, "(none)"), "False kept");
            Store withIni = new Store();
            Same("tier: the game's settings.ini there", Tiers.FirstRun(withIni, true) + " " + withIni.Get(Tiers.Key, "(none)"), "False kept");
            Store chosen = Stored(Tiers.Key, "medium");
            Same("tier: chosen, not asked again", Tiers.FirstRun(chosen, false) + " " + chosen.Get(Tiers.Key, ""), "False medium");
            Same("tier: kept, not asked again", Tiers.FirstRun(Stored(Tiers.Key, Tiers.Kept), false).ToString(), "False");
        }

        // The small-card question (SmallCard, 1.4): off by default, once, on 8 GB and less, only above the suggestion.
        static void SmallCardTests(Opt[] opts)
        {
            // The size as the registry reads it: 8 GB 7.99, 6 GB 5.99, 10 GB 9.99; no card or no size: not small.
            Same("small card: sizes", SmallCard.Small("NVIDIA GeForce RTX 3070", 7.99) + " " + SmallCard.Small("NVIDIA GeForce RTX 4060 Ti", 8.0) + " "
                + SmallCard.Small("NVIDIA GeForce RTX 4050 Laptop GPU", 5.99) + " " + SmallCard.Small("NVIDIA GeForce RTX 3080", 9.99) + " "
                + SmallCard.Small("NVIDIA GeForce RTX 4070", 11.99) + " " + SmallCard.Small("NVIDIA GeForce RTX 3070", 0) + " " + SmallCard.Small(null, 8),
                "True True True False False False False");
            // The switch: Further switches (with or without LARP_, among other items, the last one winning) or the
            // launcher's environment; off when neither says so.
            Same("small card: switch off by default", SmallCard.On("", null) + " " + SmallCard.On(new Store().Get("extra", ""), null), "False False");
            Same("small card: switch in Further switches", SmallCard.On("LARP_SMALL_CARD_PROMPT=1", null) + " " + SmallCard.On("REFLEX=boost small_card_prompt=on", null) + " "
                + SmallCard.On("LARP_SMALL_CARD_PROMPT=1\nLARP_SMALL_CARD_PROMPT=0", null) + " " + SmallCard.On("# LARP_SMALL_CARD_PROMPT=1", null), "True True False False");
            Same("small card: switch in the environment", SmallCard.On("", "1") + " " + SmallCard.On("", "0") + " " + SmallCard.On("LARP_SMALL_CARD_PROMPT=0", "1") + " " + SmallCard.On("LARP_SMALL_CARD_PROMPT=1", "0"),
                "True False False True");
            // Asked: switch on, unanswered, 8 GB or less, texture detail or frame generation above the suggestion.
            const string c8 = "NVIDIA GeForce RTX 3070";
            Same("small card: asked on an 8 GB card, full and 2x", SmallCard.Ask(c8, 7.99, "full", "2x", false, true).ToString(), "True");
            Same("small card: asked, 1 level down and 2x (the 3070 report)", SmallCard.Ask(c8, 7.99, "1 level down", "2x", false, true).ToString(), "True");
            Same("small card: asked, textures already down, frame generation on", SmallCard.Ask(c8, 7.99, "2 levels down", "3x", false, true).ToString(), "True");
            Same("small card: asked, frame generation off, textures full", SmallCard.Ask(c8, 7.99, "full", "off", false, true).ToString(), "True");
            Same("small card: asked on a 6 GB card", SmallCard.Ask("NVIDIA GeForce RTX 4050 Laptop GPU", 5.99, "full", "off", false, true).ToString(), "True");
            Same("small card: not asked with the switch off", SmallCard.Ask(c8, 7.99, "full", "2x", false, false).ToString(), "False");
            Same("small card: not asked once answered", SmallCard.Ask(c8, 7.99, "full", "2x", true, true).ToString(), "False");
            Same("small card: not asked when both are at the suggestion", SmallCard.Ask(c8, 7.99, "2 levels down", "off", false, true).ToString(), "False");
            Same("small card: not asked on 10 GB and more", SmallCard.Ask("NVIDIA GeForce RTX 3080", 9.99, "full", "2x", false, true) + " " + SmallCard.Ask("NVIDIA GeForce RTX 4090", 23.99, "full", "2x", false, true), "False False");
            Same("small card: not asked without a card or its size", SmallCard.Ask(null, 8, "full", "2x", false, true) + " " + SmallCard.Ask(c8, 0, "full", "2x", false, true), "False False");
            // A new store's rows (the defaults, Full and Off) on an 8 GB card: asked.
            Same("small card: a new store's rows", SmallCard.Ask(c8, 7.99, Settings.Value(new Store(), opts, "textures"), Settings.Value(new Store(), opts, "framegen"), false, true).ToString(), "True");
            // The suggestions are the rows' own values.
            Opt tex = Array.Find(opts, o => o.Key == "textures"), fg = Array.Find(opts, o => o.Key == "framegen");
            Same("small card: suggestions are row values", (Array.IndexOf(tex.Values, SmallCard.Textures) >= 0) + " " + (Array.IndexOf(fg.Values, SmallCard.FrameGen) >= 0), "True True");
            Same("small card: the text", SmallCard.Text(7.99, "1 level down", "2x"),
                "This card has 8 GB of video memory. On cards with 8 GB or less it can fill up within minutes of play, and the frame rate then drops to a few frames a second; "
                + "texture detail 2 levels down and frame generation off use much less of it.\n\nTexture detail: 1 level down \u2192 2 levels down\nFrame generation: 2x \u2192 Off"
                + "\n\nBoth can be changed again in the lists. This is asked once.");
            Same("small card: the text, one already there", SmallCard.Text(5.99, "2 levels down", "2x").Contains("Texture detail: 2 levels down (already)\nFrame generation: 2x \u2192 Off").ToString(), "True");
            // Apply sets the two rows and the answer, nothing else; Keep only the answer.
            Store s = Stored("textures", "full", "framegen", "2x", "framegen_by", "dlss", "fps", "60", "upscaler", "dlss", "upscaler_mode", "quality");
            Same("small card: apply's status line", SmallCard.Apply(s), "Settings for a card with 8 GB or less: texture detail 2 levels down, frame generation off. Each can still be changed in the lists.");
            Same("small card: apply sets the two rows", Settings.Value(s, opts, "textures") + "," + Settings.Value(s, opts, "framegen") + "," + s.Get(SmallCard.Key, "")
                + "," + s.Get("framegen_by", "") + "," + s.Get("fps", "") + "," + s.Get("upscaler", "") + "," + s.Get("upscaler_mode", ""), "2 levels down,off,applied,dlss,60,dlss,quality");
            Same("small card: applied, not asked again", SmallCard.Ask(c8, 7.99, "full", "2x", s.Get(SmallCard.Key, "").Length > 0, true).ToString(), "False");
            Same("small card: applied is coherent", Coherent.Fix(s, "NVIDIA GeForce RTX 4060 Ti"), "");
            Store k = Stored("textures", "full", "framegen", "2x");
            SmallCard.Keep(k);
            Same("small card: keep changes nothing", k.Get("textures", "") + "," + k.Get("framegen", "") + "," + k.Get(SmallCard.Key, ""), "full,2x,kept");
        }

        static int Main(string[] args)
        {
            // The launcher's own settings file (a panel saves it at every pick): in a folder of this run.
            Environment.SetEnvironmentVariable("LARP_LAUNCHER_DIR", Path.Combine(Path.GetTempPath(), "larp-launcher-test-store-" + Guid.NewGuid().ToString("N")));
            // The render-value warning (RenderMarks) is answered OK here, never a pop-up waiting on a click; the
            // tests of the warning itself set their own answer.
            OptionsPanel.AskRender = delegate (System.Windows.Forms.IWin32Window owner, string text, string title) { return true; };
            // 8 GB cards, 16 GB of RAM, 6 cores: the lightest settings, never 4K.
            Check("NVIDIA GeForce RTX 4060", 8, 15.8, 12, 1080, "console=series-s resolution=1920x1080 upscaler=dlss rr=on upscaler_mode=performance textures=1 level down framegen=off fps=30");
            Check("AMD Radeon RX 6600", 8, 15.8, 6, 1440, "console=series-s resolution=1920x1080 upscaler=fsr rr=off upscaler_mode=performance textures=1 level down framegen=off fps=30");
            Check("NVIDIA GeForce RTX 5080", 15.9, 31.6, 16, 1440, "resolution=2560x1440 upscaler=dlss rr=on upscaler_mode=balanced framegen=off fps=60");
            Check("NVIDIA GeForce RTX 4090", 24, 64, 32, 2160, "resolution=2560x1440 upscaler=dlss rr=on upscaler_mode=quality framegen=off fps=60");
            // No RTX: FSR.
            Check("NVIDIA GeForce GTX 1080 Ti", 11, 32, 12, 1440, "resolution=2560x1440 upscaler=fsr rr=off upscaler_mode=balanced framegen=off fps=60");
            Check(null, 0, 16, 8, 0, "resolution=2560x1440 framegen=off fps=30");

            // Clean old cache: larp.exe's line in the status, the cache's size beside the button.
            Same("cache clean: line", CacheClean.Said("some log\r\ncache: freed 3.10 GB (2 old set(s): ...); 9.00 GB left (cap 24.00 GB)\r\n", 0),
                "Clean old cache: freed 3.10 GB (2 old set(s): ...); 9.00 GB left (cap 24.00 GB)");
            Same("cache clean: no line", CacheClean.Said("error: something\n", 2), "Clean old cache: larp.exe gave no answer (code 2).");
            string cacheDir = Path.Combine(Path.GetTempPath(), "larp-launcher-test-cache-" + Guid.NewGuid().ToString("N"));
            Same("cache size: none", CacheClean.SizeText(cacheDir), "Cache: empty");
            Directory.CreateDirectory(Path.Combine(cacheDir, @"shaders\aaaaaaaaaaaaaaaa\ab"));
            File.WriteAllBytes(Path.Combine(cacheDir, @"shaders\aaaaaaaaaaaaaaaa\ab\cd"), new byte[3 << 20]);
            Same("cache size", CacheClean.SizeText(cacheDir), "Cache: 3 MB");
            Directory.Delete(cacheDir, true);

            // Safe settings: rows that contradict each other, or need a card this PC lacks, are put right before Play.
            Func<string, Store, string> fixedRows = (card, st) =>
            {
                Coherent.Fix(st, card);
                return st.Get("upscaler", "dlss") + "," + st.Get("rr", "off") + "," + st.Get("framegen", "off") + "," + st.Get("framegen_by", "default");
            };
            Same("coherent: AMD, DLSS rows", fixedRows("AMD Radeon RX 7900 XTX", Stored("upscaler", "dlss", "rr", "on", "framegen", "2x", "framegen_by", "skodar")), "fsr,off,2x,default");
            Same("coherent: AMD, the default upscaler", fixedRows("AMD Radeon RX 6600", Stored()), "fsr,off,off,default");
            Same("coherent: GTX, no DLSS", fixedRows("NVIDIA GeForce GTX 1080 Ti", Stored("framegen_by", "dlss")), "fsr,off,off,default");
            Same("coherent: Intel keeps MVFG", fixedRows("Intel(R) Arc(TM) A770", Stored("upscaler", "fsr", "framegen", "2x", "framegen_by", "mvfg")), "fsr,off,2x,mvfg");
            Same("coherent: RTX keeps them", fixedRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "dlss", "rr", "on", "framegen", "3x", "framegen_by", "skodar")), "dlss,on,3x,skodar");
            Same("coherent: no card found, as chosen", fixedRows(null, Stored("upscaler", "dlss", "framegen_by", "dlss")), "dlss,off,off,dlss");
            // 1.3: frame generation runs with Upscaler off (the game's own TAA gives it its inputs).
            Same("coherent: upscaler off keeps frame generation", fixedRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "off", "framegen", "2x", "rr", "on")), "off,off,2x,default");
            Same("coherent: FSR, no Ray Reconstruction", fixedRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "fsr", "rr", "on")), "fsr,off,off,default");
            Same("coherent: what changed is said", Coherent.Fix(Stored("upscaler", "off", "rr", "on"), "NVIDIA GeForce RTX 5080"), "Ray Reconstruction works only with NVIDIA DLSS: off.");
            Same("coherent: native TAA with frame generation is left", Coherent.Fix(Stored("upscaler", "off", "taa_scale", "1/1", "framegen", "3x"), "NVIDIA GeForce RTX 5080"), "");
            Same("coherent: nothing to put right", Coherent.Fix(Stored("upscaler", "dlss", "framegen", "2x"), "NVIDIA GeForce RTX 4070"), "");
            // Frame generation (1.4): only the hardware's limits. A card with no RTX gets Automatic for DLSS and Skodar;
            // RTX cards keep what was chosen (larp.exe asks NGX and Streamline, and runs Automatic's generator where
            // the one named is not there), with or without the MFG Unlocker.
            Same("coherent: RTX 30, Skodar kept", fixedRows("NVIDIA GeForce RTX 3080", Stored("upscaler", "dlss", "rr", "on", "framegen", "3x", "framegen_by", "skodar")), "dlss,on,3x,skodar");
            Same("coherent: RTX 20, DLSS generator kept", fixedRows("NVIDIA GeForce RTX 2060", Stored("framegen", "2x", "framegen_by", "dlss")), "dlss,off,2x,dlss");
            Same("coherent: RTX 30, nothing said", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "dlss"), "NVIDIA GeForce RTX 3060"), "");
            Same("coherent: GTX 16, DLSS rows", fixedRows("NVIDIA GeForce GTX 1660 SUPER", Stored("upscaler", "dlss", "rr", "on", "framegen", "2x", "framegen_by", "skodar")), "fsr,off,2x,default");
            Same("coherent: GTX, what changed is said", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "dlss"), "NVIDIA GeForce GTX 1080 Ti"),
                "DLSS needs an NVIDIA RTX card: AMD FSR upscales. DLSS frame generation needs an NVIDIA RTX card: the frame generator is Automatic (FSR frame generation).");
            Same("coherent: RTX 40, DLSS generator kept", fixedRows("NVIDIA GeForce RTX 4090", Stored("framegen", "2x", "framegen_by", "dlss")), "dlss,off,2x,dlss");
            Same("coherent: RTX 40, 4x kept", fixedRows("NVIDIA GeForce RTX 4060 Laptop GPU", Stored("framegen", "4x", "framegen_by", "skodar")), "dlss,off,4x,skodar");
            Same("coherent: RTX 30 + MFG Unlocker, Skodar kept", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "skodar", "mfg_unlocker", "on"), "NVIDIA GeForce RTX 3090"), "");
            Same("coherent: RTX 30 + MFG Unlocker, DLSS frame generation kept", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "dlss", "mfg_unlocker", "on"), "NVIDIA GeForce RTX 3090"), "");
            Same("coherent: RTX 30 + MFG Unlocker off, kept", fixedRows("NVIDIA GeForce RTX 3090", Stored("framegen", "2x", "framegen_by", "skodar", "mfg_unlocker", "off")), "dlss,off,2x,skodar");
            foreach (string c in new string[] { "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA GeForce RTX 5090", "NVIDIA RTX 4000 Ada Generation", "NVIDIA RTX PRO 6000 Blackwell Workstation Edition" })
                Same("DLSS frame generation: " + c, Coherent.DlssFg(c).ToString(), "True");
            foreach (string c in new string[] { "NVIDIA GeForce RTX 3090 Ti", "NVIDIA GeForce RTX 2080 Ti", "NVIDIA Quadro RTX 4000", "NVIDIA RTX A4000", "NVIDIA GeForce GTX 1650", "AMD Radeon RX 7900 XTX" })
                Same("no DLSS frame generation: " + c, Coherent.DlssFg(c).ToString(), "False");
            // The card families and what DLSS frame generation makes there, with the MFG Unlocker and without.
            string[][] families = {
                new string[] { "NVIDIA GeForce RTX 5070 Ti", "50", "4", "4" }, new string[] { "NVIDIA RTX PRO 6000 Blackwell Workstation Edition", "50", "4", "4" },
                new string[] { "NVIDIA GeForce RTX 4060 Laptop GPU", "40", "2", "4" }, new string[] { "NVIDIA RTX 5000 Ada Generation", "40", "2", "4" },
                new string[] { "NVIDIA GeForce RTX 3060", "20/30", "0", "2" }, new string[] { "NVIDIA GeForce RTX 2080 Ti", "20/30", "0", "2" },
                new string[] { "NVIDIA RTX A4000", "20/30", "0", "2" }, new string[] { "NVIDIA GeForce GTX 1080 Ti", "", "0", "0" },
                new string[] { "AMD Radeon RX 7900 XTX", "", "0", "0" }, new string[] { "Intel(R) Arc(TM) A770", "", "0", "0" } };
            foreach (string[] f in families)
                Same("family: " + f[0], Coherent.Family(f[0]) + " " + Coherent.DlssMost(f[1], false) + " " + Coherent.DlssMost(f[1], true), f[1] + " " + f[2] + " " + f[3]);
            Same("family: no card found", (Coherent.Family(null) == null) + " " + Coherent.DlssMost(null, false), "True 4");
            Func<string, double, bool, string> notes = (card, gb, unlocker) =>
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, card, gb, unlocker);
                Opt up = Array.Find(o, x => x.Key == "upscaler"), by = Array.Find(o, x => x.Key == "framegen_by");
                return up.Notes[0] + " | " + by.Notes[0] + " | " + by.Notes[1] + " | " + by.Notes[5];
            };
            Func<string, double, bool, string> tags = (card, gb, unlocker) =>
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, card, gb, unlocker);
                Opt fg = Array.Find(o, x => x.Key == "framegen"), mfg = Array.Find(o, x => x.Key == "mfg_unlocker");
                return (fg.Tags == null ? "-" : fg.Tags[2] ?? "-") + " | " + (mfg.Notes[1] ?? "-");
            };
            Same("notes: RTX 30", notes("NVIDIA GeForce RTX 3070", 8, false), "RTX cards. | FSR frame generation with DLSS upscaling (DLSS frame generation needs the MFG Unlocker on this card). | "
                + "Needs the MFG Unlocker on this card (then 2x at most); without it FSR generates. | Streamline checks the card itself and refuses RTX 20/30, with the MFG Unlocker too (#247): FSR frame generation runs instead.");
            Same("notes: RTX 30 + MFG Unlocker", notes("NVIDIA GeForce RTX 3080", 10, true), "RTX cards. | DLSS through the MFG Unlocker, 2x (Streamline refuses Skodar on RTX 20/30; FSR if NVIDIA's driver says no). | "
                + "2x at most on RTX 20/30, through the MFG Unlocker. | Streamline checks the card itself and refuses RTX 20/30, with the MFG Unlocker too (#247): DLSS through the unlocker runs instead.");
            Same("notes: GTX", notes("NVIDIA GeForce GTX 1660 Ti", 6, false), "RTX cards only: this card gets AMD FSR. | FSR frame generation. | RTX cards only: this card gets FSR frame generation. | RTX 40 and 50 cards only: this card gets FSR frame generation.");
            Same("notes: RTX 40", notes("NVIDIA GeForce RTX 4070", 12, false).Split('|')[2].Trim(), "2x on this card; 3x and 4x need the MFG Unlocker (or F10's RTX 40: DLSS 3x and 4x).");
            Same("notes: RTX 40 + MFG Unlocker", notes("NVIDIA GeForce RTX 4070", 12, true).Split('|')[2].Trim(), "Up to 4x with the MFG Unlocker.");
            Same("notes: RTX 50", notes("NVIDIA GeForce RTX 5080", 16, false).Split('|')[2].Trim(), "Up to 4x on this card.");
            Same("notes: no card found, the rows' own", notes(null, 0, false), "RTX cards. | " + Coherent.AutoNote + " | " + Coherent.DlssNote + " | " + Coherent.SkodarNote);
            // 3x and 4x: a tag where only MVFG makes them, or where larp.exe holds a card under 10 GB to 2x (safety net).
            Same("tags: RTX 50", tags("NVIDIA GeForce RTX 5080", 16, false), "- | Not needed on this card: DLSS makes up to 4x already.");
            Same("tags: RTX 40", tags("NVIDIA GeForce RTX 4070", 12, false), "MVFG | Unlocks DLSS 3x and 4x on this card.");
            Same("tags: RTX 40 + MFG Unlocker", tags("NVIDIA GeForce RTX 4070", 12, true), "- | -");
            Same("tags: RTX 30", tags("NVIDIA GeForce RTX 3080", 10, true), "MVFG | Unlocks DLSS frame generation (2x) on this card.");
            Same("tags: AMD", tags("AMD Radeon RX 7900 XTX", 24, false), "MVFG | Does nothing on this card: DLSS frame generation needs an NVIDIA RTX card.");
            Same("tags: 8 GB RTX 50", tags("NVIDIA GeForce RTX 5060", 7.99, false), "2x here | Not needed on this card: DLSS makes up to 4x already.");
            Same("tags: no card found", tags(null, 0, false), "- | -");
            // The help says this card's line once, before F10's, however often the notes are made again.
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, "NVIDIA GeForce RTX 4070", 12, false);
                Coherent.Notes(o, "NVIDIA GeForce RTX 4070", 12, true);
                string hint = Array.Find(o, x => x.Key == "framegen").Hint;
                Same("help: this card's line once", hint, Settings.FrameGenHint + " This card: DLSS up to 4x with the MFG Unlocker. Also in the game's F10 menu: a change made there shows here.");
            }
            // The generators' names (owner, 1.4: Skodar is Skodar, DLSS is DLSS); the stored values stay as they were.
            {
                Opt by = Array.Find(Settings.Options(), x => x.Key == "framegen_by");
                Same("generators: names", string.Join(",", by.Names), "Automatic,DLSS,AMD FSR,MVFG,Ditto,Skodar");
                Same("generators: values", string.Join(",", by.Values), "default,dlss,fsr,mvfg,ditto,skodar");
            }
            // No frame generation row asks first or is held to Developer mode.
            foreach (Opt o in Settings.Options())
                if (o.Group == Group.FrameGen)
                {
                    Same("frame generation row not held: " + o.Key, (o.Held == null && o.PlayerValues == null && !o.Locked).ToString(), "True");
                    foreach (string v in o.Values) Same("frame generation row asks nothing: " + o.Key + " " + v, (RenderMarks.Warning(o, v) == null).ToString(), "True");
                }

            Opt[] opts = Settings.Options();
            Rows(opts, args.Length > 0 ? args[0] : ".");
            // The HDR tone mapper (1.3): right after HDR on the Display page, F10's settings.ini key with F10's values,
            // off by default, no variable of its own (HDR's stays as it was), and in no tier.
            Opt toneMapper = Array.Find(opts, o => o.Key == "hdr_tonemap");
            Same("tone mapper: after HDR on the Display page", (toneMapper != null && toneMapper.Group == Group.Display
                && Array.IndexOf(opts, toneMapper) == Array.FindIndex(opts, o => o.Key == "hdr") + 1).ToString(), "True");
            Same("tone mapper: its key and default", toneMapper.Ini + " " + toneMapper.Otherwise + " " + (toneMapper.Env == null), "hdr_tonemap off True");
            Same("tone mapper: F10's values", string.Join(" ", toneMapper.Values), "off game renodrt aces dice reinhard");
            Same("tone mapper: in no tier", (Array.IndexOf(Tiers.Rows, "hdr_tonemap") < 0).ToString(), "True");
            Same("tone mapper: no variable", Env(Stored("hdr", "on", "hdr_tonemap", "aces"), opts), Env(Stored("hdr", "on"), opts));
            Marks(opts, args.Length > 0 ? args[0] : ".");
            // Every Ray tracing preset writes the sun's and the lamps' shadows Low, or leaves them at default (Auto: the
            // consoles' own, Low): above Low hair casts no shadow in the sun, and lamp shadows draw black 16 x 16 blocks (#244).
            Opt rays0 = Array.Find(opts, o => o.Key == "raytracing");
            Func<string, string> lowOrDefault = v => v == "low" || v == "default" ? "low or default" : v;
            foreach (string[] p in rays0.Presets)
                if (p != null)
                {
                    Same("ray tracing presets: sun shadows low", lowOrDefault(p[Array.IndexOf(rays0.Inis, "rt_directional_shadows")]), "low or default");
                    Same("ray tracing presets: lamp shadows low", lowOrDefault(p[Array.IndexOf(rays0.Inis, "rt_local_shadows")]), "low or default");
                }
            // What Recommended sets is in the rows' lists.
            foreach (KeyValuePair<string, string> p in Recommended.For("NVIDIA GeForce RTX 4060", 8, 15.8, 12, 1080))
                Same("recommended " + p.Key + "=" + p.Value + " is a row's value", (Array.IndexOf(Array.Find(opts, o => o.Key == p.Key).Values, p.Value) >= 0).ToString(), "True");

            // The variables: nothing chosen, every row changed, a stored value no list has (the default runs, as
            // the list shows), Further switches.
            // The F10 menu's About page: the version (three parts) and the log folder.
            Dictionary<string, string> about = Settings.Environment_(new Store(), opts, @"X:\pkg\bin\larp.exe");
            Same("env, F10's About", about["LARP_VERSION"].Split('.').Length + " " + (about["LARP_LOG_DIR"] == Store.LogDir), "3 True");
            Same("env, nothing chosen", Env(new Store(), opts), "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("env, every row changed", Env(Stored("resolution", "1280x720", "vignette", "off", "lumasharpen", "0.65", "vibrance", "-0.3", "sharpen_mode", "cas", "log", "warn", "native_menus", "on", "vise", "on"), opts),
                "LARP_GRAPHICS_MENU=1 LARP_LOG=warn LARP_LUMASHARPEN=0.65 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_SHARPEN_MODE=cas LARP_VIBRANCE=-0.3 LARP_VISE=1");
            Same("env, values no list has", Env(Stored("resolution", "7680x4320", "lumasharpen", "off", "vignette", "menu"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("further switches, several on a line", string.Join("|", Settings.ExtraItems("LARP_MEMORY_LINE=0 LARP_DRIVER_CACHE_PRESSURE_MB=0\nLARP_CACHE_DIR=C:\\My Games\\x\n# c=1\nreflex=boost")),
                "LARP_MEMORY_LINE=0|LARP_DRIVER_CACHE_PRESSURE_MB=0|LARP_CACHE_DIR=C:\\My Games\\x|reflex=boost");
            Same("env, further switches", Env(Stored("extra", "reflex=boost\n# no\nLARP_RESOLUTION = 1920x1080"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_REFLEX=boost LARP_RESOLUTION=1920x1080 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            // The developer override: DEV=1 in Further switches is LARP_DEV=1, which unlocks every setting in larp.exe.
            Same("env, the developer override", Env(Stored("extra", "DEV=1"), opts).Contains("LARP_DEV=1").ToString(), "True");
            // Locked settings are not shown unless Developer mode is on (owner, 1.3): a held row or one of a single
            // value is hidden; a row with some values locked offers a player only the others; in Developer mode all.
            Opt rtRow = Array.Find(opts, o => o.Key == "raytracing"), grad = Array.Find(opts, o => o.Key == "gradient"), vig = Array.Find(opts, o => o.Key == "vignette");
            // Ray tracing: shown to every player, Auto, Low and Custom alone off-dev (1.3.1: larp holds the structures at
            // Low), every preset in Developer mode. Screen gradient (held On, #203, one value) is hidden unless
            // Developer mode is on.
            Same("locked: ray tracing shown (some values off-dev), screen gradient (one value) hidden off-dev and shown in dev; vignette always",
                string.Join(",", rtRow.Shown(false).Values) + " " + (rtRow.Shown(true) == rtRow) + " " + rtRow.Locked + " " + (grad.Shown(false) == null) + " " + (grad.Shown(true) == grad) + " " + (vig.Shown(false) == vig),
                "auto,low,custom True False True True True");
            Opt some = new Opt(Group.Picture, "test_quality", "Test quality", "low", new string[] { "low", "medium", "high", "ultra" }, new string[] { "Low", "Medium", "High", "Ultra" }, "")
                { PlayerValues = new string[] { "low", "medium", "high" }, Notes = new string[] { "l", "m", "h", "u" } };
            Opt shownSome = some.Shown(false);
            Same("locked values: filtered off-dev", string.Join(",", shownSome.Values) + " " + string.Join(",", shownSome.Names) + " " + string.Join(",", shownSome.Notes) + " " + shownSome.Key, "low,medium,high Low,Medium,High l,m,h test_quality");
            Same("locked values: all in dev", string.Join(",", some.Shown(true).Values), "low,medium,high,ultra");
            Same("locked values: a stored locked value runs as the default off-dev, as stored in dev",
                some.Of(Stored("test_quality", "ultra")) + " " + some.Of(Stored("test_quality", "ultra", "extra", "DEV=1")) + " " + some.Of(Stored("test_quality", "high")), "low ultra high");
            Opt one = new Opt(Group.Picture, "test_one", "Test", "a", new string[] { "a", "b" }, new string[] { "A", "B" }, "") { PlayerValues = new string[] { "a" } };
            Same("locked values: one left is a locked row", (one.Shown(false) == null) + " " + (one.Shown(true) == one), "True True");

            // The Developer mode box: kept as DEV=1 in Further switches (one place), so the env follows it.
            Same("dev box: env on / off", Env(Stored("extra", Settings.WithDev("", true)), opts).Contains("LARP_DEV=1") + " " + Env(Stored("extra", Settings.WithDev("DEV=1", false)), opts).Contains("LARP_DEV"), "True False");
            Same("dev box: off by default", Settings.Dev(new Store()) + " " + Env(new Store(), opts).Contains("LARP_DEV"), "False False");
            // Ticking adds one DEV=1; unticking takes out every DEV / LARP_DEV item, also one typed on a line of several;
            // other switches stay. What is typed shows in the box (Settings.Dev reads the same text).
            Same("dev box: on", Settings.WithDev("REFLEX=boost", true).Replace("\n", "|"), "REFLEX=boost|DEV=1");
            Same("dev box: on again keeps one", Settings.WithDev("LARP_DEV=on\nREFLEX=boost", true).Replace("\n", "|"), "REFLEX=boost|DEV=1");
            Same("dev box: off", Settings.WithDev("# mine\nREFLEX=boost dev=yes FOO=1\nLARP_DEV=1\nDEVICE=2\nDEV=1", false).Replace("\n", "|"), "# mine|REFLEX=boost FOO=1|DEVICE=2");
            Same("dev box: typed shows ticked", Settings.Dev(Stored("extra", "dev=yes")) + " " + Settings.Dev(Stored("extra", Settings.WithDev("dev=yes", false))), "True False");
            // The warning: only when turning it on.
            Same("dev box: warns", "" + Settings.DevWarns(false, true) + Settings.DevWarns(true, false) + Settings.DevWarns(true, true) + Settings.DevWarns(false, false), "TrueFalseFalseFalse");
            Same("dev box: the warning", (Settings.DevWarning.Contains("break the picture or crash the game") && Settings.DevWarning.EndsWith("Turn it on?")).ToString(), "True");

            // DEV=1 (or LARP_DEV=1, a switch word that is on) in Further switches.
            Same("dev: the switch words", Settings.Dev(Stored("extra", "DEV=1")) + " " + Settings.Dev(Stored("extra", "LARP_DEV=on")) + " " + Settings.Dev(Stored("extra", "reflex=boost dev=yes"))
                + " " + Settings.Dev(Stored("extra", "DEV=0")) + " " + Settings.Dev(Stored("extra", "DEV=1\nDEV=off")) + " " + Settings.Dev(Stored("extra", "DEVICE=1")) + " " + Settings.Dev(new Store()),
                "True True True False False False False");
            // Ray tracing is not held (console defaults): Auto, the game's own for the console chosen, by default; a
            // player's run offers Auto, Low and Custom (1.3.1), Developer mode every preset; F10 marks the values neither
            // console uses.
            Opt rays1 = Array.Find(opts, o => o.Key == "raytracing");
            Same("ray tracing: Auto by default, not held", (rays1.Held ?? "(not held)") + " " + rays1.Otherwise, "(not held) auto");
            Same("ray tracing: the note says Auto is the console's", rays1.Hint.Contains("Auto is the game's own for the console chosen").ToString(), "True");
            foreach (string v in new string[] { "auto", "ultra", "high", "medium", "low", "custom" })
            {
                Same("ray tracing: a player's stored " + v, Settings.Value(Stored("raytracing", v), opts, "raytracing"), v == "auto" || v == "low" || v == "custom" ? v : "auto");
                Same("ray tracing: DEV=1 keeps " + v, Settings.Value(Stored("raytracing", v, "extra", "DEV=1"), opts, "raytracing"), v);
            }
            Same("ray tracing: a stored value no list has reads as auto", Settings.Value(Stored("raytracing", "bogus"), opts, "raytracing"), "auto");
            Opt[] heldOpts = Settings.Options();
            Settings.Hold(heldOpts, new Store());
            Same("ray tracing: offered in a player's run", Array.Find(heldOpts, o => o.Key == "raytracing").Disabled ?? "(offered)", "(offered)");
            Same("no row is held", string.Join(",", Array.ConvertAll(Array.FindAll(heldOpts, o => o.Held != null), o => o.Key)), "");
            // "movies" is a row no more (green TV screens): an old saved choice sets nothing.
            Same("env, the other rows changed", Env(Stored("gradient", "off", "overlay", "off", "flare", "off", "dof", "off", "hdr", "on", "mfg_unlocker", "on", "fg_backend", "streamline", "movies", "all", "prompts", "keys", "resolution", "3440x1440", "vignette", "off"), opts),
                "LARP_FG_BACKEND=streamline LARP_HDR=1 LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=1 LARP_NO_DOF=1 LARP_NO_LENS_FLARE=1 LARP_NO_SCREEN_OVERLAY=1 LARP_NO_VIGNETTE=1 LARP_PROMPTS=keys LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            // #203: Screen gradient is held On (a stored Off sets nothing); its row says why.
            Opt gradient = Array.Find(opts, o => o.Key == "gradient");
            Same("screen gradient held on", gradient.Of(Stored("gradient", "off")) + " " + gradient.Names[0] + " " + (gradient.Disabled != null), "on On (held: #203) True");
            // The sensitivities are settings.ini's (the F10 menu changes them too), not variables.
            // Keys reach is a player's choice no more (1.3.2): a stored The game runs the stand-in pad (no variable).
            Same("env, the mouse rows", Env(Stored("mouse_mode", "stick", "mouse_sens", "2", "aim_sens", "0.5", "mouse_invert", "on", "vehicle_auto_center", "off", "native_input", "native"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_MOUSE_INVERT_Y=1 LARP_MOUSE_MODE=stick LARP_SHARPEN_MODE=nis LARP_VEHICLE_AUTO_CENTER=off LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            ControlModeTests(opts);
            KeyBindingsTests();
            // The names of Upscaler quality: the render sizes larp makes (dlss.rs render_size), also of a wide size.
            Same("quality names, 1440p", string.Join("|", Settings.QualityNames("2560x1440")), "DLAA 100% \u00B7 2560x1440|Ultra quality 77% \u00B7 1968x1104|Quality 67% \u00B7 1712x960|Balanced 58% \u00B7 1488x832|Performance 50% \u00B7 1280x720|Ultra performance 33% \u00B7 848x480");
            Same("quality names, 1080p", string.Join("|", Settings.QualityNames("1920x1080")), "DLAA 100% \u00B7 1920x1072|Ultra quality 77% \u00B7 1472x832|Quality 67% \u00B7 1280x720|Balanced 58% \u00B7 1120x624|Performance 50% \u00B7 960x544|Ultra performance 33% \u00B7 640x368");
            // Resolution: any size larp takes (resolution.rs fit) is kept, as larp would make it; others give the default.
            Opt res = Array.Find(opts, o => o.Key == "resolution");
            Same("resolution kept / made / refused", res.Of(Stored("resolution", "7680x4320")) + " " + res.Of(Stored("resolution", "3200x1800")) + " " + res.Of(Stored("resolution", "3441x1441")) + " " + res.Of(Stored("resolution", "banana")),
                "7680x4320 3200x1800 2560x1440 2560x1440");
            Same("sizes fitted", string.Join(",", new string[] { Settings.FitSize("3441x1441"), Settings.FitSize("1366x768"), Settings.FitSize("1600x1200"), Settings.FitSize("1280x1024"), Settings.FitSize("1024x768") ?? "null", Settings.FitSize("15360x4320") ?? "null", Settings.FitSize("2560 X 1600") }),
                "3440x1440,1360x768,1600x896,1280x720,null,null,2560x1600");
            Same("sizes listed", string.Join(",", Settings.Listed(new string[] { "1920x1080", "800x600", "2560x1440", "1920x1080", "1366x768", "1360x768", "3840x2160", "3440x1440" }).ToArray()),
                "3840x2160,3440x1440,2560x1440,1920x1080,1360x768");
            Same("resolution's list: auto first, custom last, each once", res.Values[0] + " " + res.Values[res.Values.Length - 1] + " " + (new HashSet<string>(res.Values).Count == res.Values.Length), "auto custom True");
            Same("custom's name", res.NamesFor(Stored("resolution", "3200x1800"))[res.Values.Length - 1] + " / " + res.NamesFor(new Store())[res.Values.Length - 1], "Custom: 3200x1800 / Custom size...");
            Same("quality names, auto", Settings.QualityNames("auto")[0].StartsWith("DLAA 100% · ").ToString(), "True");
            Same("shapes", Settings.Shape("2560x1440") + "," + Settings.Shape("3440x1440") + "," + Settings.Shape("2560x1080") + "," + Settings.Shape("5120x1440"), ",21:9,21:9,32:9");
            // The rows the F10 menu has are never given as variables (a variable fixes them there).
            Same("env, F10's rows", Env(Stored("upscaler", "fsr", "upscaler_mode", "dlaa", "framegen", "4x", "fps", "30", "textures", "2 levels down", "sharpening", "0.5", "framegen_by", "fsr", "exposure", "+1.0", "first_person", "on", "hud_scale", "150%", "hud_placement", "screen edges"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("arguments", Settings.Arguments(Stored("game_exe", @"D:\g\game.exe", "console", "series-s"), opts), "run \"D:\\g\\game.exe\" --console series-s --execute -- -skipToIIS");
            Same("arguments, the intro played", Settings.Arguments(Stored("game_exe", "g.exe", "intro", "play"), opts), "run \"g.exe\" --console series-x --execute");
            Same("arguments, console not in the list", Settings.Arguments(Stored("game_exe", "g.exe", "console", "xbox"), opts), "run \"g.exe\" --console series-x --execute -- -skipToIIS");

            // Owned add-ons: store ids only (12 letters and digits), upper-cased, each once; given as LARP_OWNED.
            string dropped;
            Same("owned ids", Settings.OwnedIds(" 9pn4llbr8rch, 9PLVSSH8849X;9PN4LLBR8RCH bad-id 9PN4LLBR8RC\n", out dropped) + " | " + dropped,
                "9PN4LLBR8RCH,9PLVSSH8849X | bad-id, 9PN4LLBR8RC");
            Same("owned ids, none", Settings.OwnedIds("", out dropped) + "|" + dropped, "|");
            Same("env, owned add-ons", Env(Stored("owned_addons", "9pn4llbr8rch, nope"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_OWNED=9PN4LLBR8RCH LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");
            Same("env, owned add-ons, none valid", Env(Stored("owned_addons", "nope"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0 VISE_DISABLE_BOOTSTRAP=1");

            // The game folder check: shaders.rpf beside the game's .exe.
            string game = Path.Combine(Path.GetTempPath(), "larp-launcher-test-game-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(game);
            Same("game folder without shaders.rpf", Settings.MissingGameFiles(Path.Combine(game, "game.exe")), "shaders.rpf");
            File.WriteAllText(Path.Combine(game, "shaders.rpf"), "");
            Same("game folder with shaders.rpf", Settings.MissingGameFiles(Path.Combine(game, "game.exe")), "");
            Directory.Delete(game, true);

            // The shader heap step before every Play: run on NVIDIA cards (and when no card was found), not on others.
            Same("heap: checked on", "" + MainForm.HeapCheck("NVIDIA GeForce RTX 5080") + MainForm.HeapCheck("NVIDIA GeForce GTX 1080 Ti") + MainForm.HeapCheck(null)
                + MainForm.HeapCheck("AMD Radeon RX 7900 XTX") + MainForm.HeapCheck("Intel(R) Arc(TM) A770 Graphics"), "TrueTrueTrueFalseFalse");
            // larp nvprofile's code -> asked: only for 2 (needs administrator rights), and not after a No.
            Same("heap: asked for codes 0 / 1 / 2 / 3 / -1",
                "" + MainForm.HeapAskNow(0, "") + MainForm.HeapAskNow(1, "") + MainForm.HeapAskNow(2, "") + MainForm.HeapAskNow(3, "") + MainForm.HeapAskNow(-1, ""), "FalseFalseTrueFalseFalse");
            Same("heap: asked again after set / declined / an old value",
                "" + MainForm.HeapAskNow(2, "set") + MainForm.HeapAskNow(2, "declined") + MainForm.HeapAskNow(2, "none"), "TrueFalseTrue");
            // What is kept: done only on 0 (set) and 3 (nothing to do); else not done, with the code.
            Func<string, int, bool, string> kept = MainForm.HeapKept;
            Same("heap: kept after 0 / 3", kept("", 0, false) + "|" + kept("failed 1", 0, false) + "|" + kept("", 3, false) + "|" + kept("set", 3, false), "set|set|none|none");
            // Asked: No (2), Windows' question cancelled (-1), a failure after Yes (1), no end in 60 s (-2): declined, with the code.
            Same("heap: kept after a question",
                kept("", 2, true) + "|" + kept("set", -1, true) + "|" + kept("", 1, true) + "|" + kept("failed 1", -2, true) + "|" + kept("declined 2", 2, true),
                "declined 2|declined -1|declined 1|declined -2|declined 2");
            // Not asked and not done: a failure (never "set" kept while it fails); a No stays as it is.
            Same("heap: kept after a failure without a question",
                kept("set", 1, false) + "|" + kept("", -1, false) + "|" + kept("none", -2, false) + "|" + kept("declined -1", 2, false) + "|" + kept("declined", 1, false),
                "failed 1|failed -1|failed -2|declined -1|declined");
            // Asked again only where it needs the rights and no No is kept (the 1.3 pre launcher's bare "declined" too).
            Same("heap: asked after failed / declined with a code / old declined",
                "" + MainForm.HeapAskNow(2, "failed 1") + MainForm.HeapAskNow(2, "declined 2") + MainForm.HeapAskNow(2, "declined -1") + MainForm.HeapAskNow(2, "declined") + MainForm.HeapAskNow(1, "failed 1"),
                "TrueFalseFalseFalseFalse");
            // A whole Play: No, then the next Plays go on without asking, the mark stays; the button's Yes sets it and the mark goes.
            string state = kept("", 2, true);
            bool askedAgain = MainForm.HeapAskNow(2, state);
            state = kept(state, 2, false);
            string mark = "" + MainForm.HeapUnset(state);
            state = kept(state, 0, true);   // Advanced > Set NVIDIA shader heap (admin): Yes, larp nvprofile 0
            Same("heap: No, next Play, then the button", askedAgain + " " + mark + " " + state + " " + MainForm.HeapUnset(state) + " " + MainForm.HeapAskNow(2, state), "False True set False True");
            // The button's retry that fails again stays declined, with the new code.
            Same("heap: the button fails again", kept("declined 2", -1, true) + " " + kept("declined 2", 1, true), "declined -1 declined 1");
            Same("heap: mark", "" + MainForm.HeapUnset("") + MainForm.HeapUnset("set") + MainForm.HeapUnset("none") + MainForm.HeapUnset("declined 2") + MainForm.HeapUnset("failed -2") + MainForm.HeapUnset(null),
                "FalseFalseFalseTrueTrueFalse");
            // In words, for the run's log and system.txt.
            Same("heap: words",
                string.Join("|", new string[] { MainForm.HeapWord("set", true), MainForm.HeapWord("none", true), MainForm.HeapWord("declined -1", true), MainForm.HeapWord("failed 1", true),
                    MainForm.HeapWord("declined", true), MainForm.HeapWord("", true), MainForm.HeapWord("set", false) }),
                "set|nothing to set (no NVIDIA driver settings)|NOT set, declined (larp nvprofile code -1)|NOT set, failed (larp nvprofile code 1)"
                + "|NOT set, declined (larp nvprofile code ?)|not checked yet (Play checks it)|not an NVIDIA card (not checked)");
            Same("heap: log line", MainForm.HeapLog(2, true, "declined 2") + "\n" + MainForm.HeapLog(0, false, "set"),
                "# NVIDIA shader heap: larp nvprofile code 2, the player was asked; NOT set, declined (larp nvprofile code 2)\n# NVIDIA shader heap: larp nvprofile code 0; set");
            Same("heap: said", MainForm.HeapSaid(0, false) + "|" + MainForm.HeapSaid(3, false) + "|" + MainForm.HeapSaid(2, false).Substring(0, 52),
                "||NVIDIA shader heap left at the driver's default (can");
            Same("heap: said after a question", MainForm.HeapSaid(2, true).Substring(0, 80) + "|" + (MainForm.HeapSaid(-1, true) == MainForm.HeapSaid(2, true)) + "|" + MainForm.HeapSaid(-2, false).Substring(0, 60),
                "NVIDIA shader heap left at the driver's default (administrator rights not given)|True|NVIDIA shader heap: larp nvprofile did not end within 60 s (");

            // Preparing shaders before Play: auto asks larp whether anything is stale (--if-needed: a first install,
            // a larp, game or driver update, other switches, new pipelines; larp's stamp decides), on checks all,
            // off and no game picked skip it.
            Func<bool?, string> said = b => b.HasValue ? (b.Value ? "if-needed" : "full") : "skip";
            Same("prepare: auto / on / off / no game",
                said(Prepare.Before("auto", true)) + " " + said(Prepare.Before("on", true)) + " " + said(Prepare.Before("off", true)) + " " + said(Prepare.Before("auto", false)),
                "if-needed full skip skip");
            Same("prepare: a value no list has is auto", said(Prepare.Before("sometimes", true)), "if-needed");
            Func<string, string> line = l => { long d, t, left; string ph; return Prepare.Progress(l, out d, out t, out ph, out left) ? d + "/" + t + " " + ph + " " + left : "-"; };
            Same("prepare: progress lines", line("progress 50/200 pipelines 3725") + "|" + line("progress 0/0 list 0") + "|" + line("precompile: up to date") + "|" + line("progress x/2 shaders 1") + "|" + line("progress 1/2 shaders"),
                "50/200 pipelines 3725|0/0 list 0|-|-|-");
            // `?`: larp has no estimate yet (-1); a negative number is no line.
            Same("prepare: progress lines without a time", line("progress 0/0 list ?") + "|" + line("progress 9/90 pipelines ?") + "|" + line("progress 9/90 pipelines -5"), "0/0 list -1|9/90 pipelines -1|-");
            Same("prepare: phases", Prepare.Phase("shaders") + "|" + Prepare.Phase("pipelines") + "|" + Prepare.Phase("list"), "Translating the game's shaders|Making pipelines|Checking what changed");
            Same("prepare: counts", Prepare.Count(1200, 83000, "about 6 min left") + "|" + Prepare.Count(0, 0, "x"), "1,200 of 83,000  \u00b7  about 6 min left|");
            // The time left in words, rounded: minutes, 5 minutes from 15, 10 minutes from an hour.
            Func<double, string> words = sec => Countdown.Words(Countdown.Round(sec));
            Same("prepare: time in words", string.Join("|", new string[] { words(0), words(-40), words(59), words(61), words(400), words(890), words(1000), words(3400), words(3500), words(4800), words(4850), words(10800) }),
                "under a minute left|under a minute left|under a minute left|about 1 min left|about 7 min left|about 15 min left|about 15 min left|about 55 min left|about 1 h left|about 1 h 20 min left|about 1 h 20 min left|about 3 h left");
            // The countdown: nothing said before larp's first estimate; then it counts down by itself between estimates,
            // follows a new estimate over some seconds (not at once), never goes up by one step, never says 0.
            Countdown cd = new Countdown();
            List<string> seen = new List<string>();
            seen.Add(cd.Say(0, -1));
            seen.Add(cd.Say(0.5, 400));
            seen.Add(cd.Say(60.5, -1));
            seen.Add(cd.Say(61, 1000));          // a sudden new estimate: moved by a few percent only
            for (double t = 61.5; t < 120; t += 0.5) cd.Say(t, (long)(1000 - (t - 61)));
            seen.Add(cd.Say(120, 941));          // half a minute or more later: well toward it
            seen.Add(cd.Say(5000, -1));          // long past its end, work still going: never 0
            Same("prepare: countdown", string.Join("|", seen.ToArray()),
                "working out the time left|about 7 min left|about 6 min left|about 6 min left|about 14 min left|under a minute left");
            Countdown flick = new Countdown();
            flick.Say(0, 420);
            Same("prepare: no flicking up by a step", flick.Say(1, 480) + "|" + flick.Say(2, 480) + "|" + flick.Say(80, 900), "about 7 min left|about 7 min left|about 15 min left");

            // settings.ini: the file's other lines stay; F10's change comes in; the rows go out.
            string dir = Path.Combine(Path.GetTempPath(), "larp-launcher-test-" + Guid.NewGuid().ToString("N"));
            string ini = Path.Combine(dir, @"7952987A\settings.ini");
            try
            {
                // No file yet: one is made with the rows.
                Settings.Push(Stored("synced", "1", "upscaler", "fsr"), opts, ini);
                Same("a new settings.ini", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "[picture]|prepare_shaders = auto|upscaler_auto_exposure = off|frame_generator = default|vram_limit = off|vehicle_sensitivity = default|aim_sensitivity = default|mouse_sensitivity = default|ds_lightbar = default|ds_haptics = on|ds_trigger_strength = 100%|ds_triggers = default|pad_first_person_hold = off|pad_rumble = on|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|texture_detail = full|exposure = 0.0|upscaler_sharpening = off|first_person = off|frame_rate = 60|frame_generation = off|scaling_mode = default|upscaler_mode = performance|upscaler = fsr|hdr_tonemap = off|resolution = 2560x1440|");
                File.WriteAllText(ini, "; larp's settings\n[picture]\nupscaler = dlss-rr ; mine\nupscaler_mode = default\nframe_rate = 40\ngamma = 12\ntexture_detail = 0.25\n[untested]\nwater_quality = high\n");
                Store s = Stored("synced", "1", "upscaler_mode", "quality", "fps", "60");
                Settings.Pull(s, opts, ini);
                Same("pulled", s.Get("upscaler", "") + "," + s.Get("rr", "") + "," + s.Get("upscaler_mode", "") + "," + s.Get("fps", "") + "," + s.Get("textures", "-"), "dlss,on,quality,40,-");
                s.Set("framegen", "2x");
                Settings.Push(s, opts, ini);
                Same("pushed", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "; larp's settings|[picture]|prepare_shaders = auto|upscaler_auto_exposure = off|frame_generator = default|vram_limit = off|vehicle_sensitivity = default|aim_sensitivity = default|mouse_sensitivity = default|ds_lightbar = default|ds_haptics = on|ds_trigger_strength = 100%|ds_triggers = default|pad_first_person_hold = off|pad_rumble = on|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|exposure = 0.0|upscaler_sharpening = off|first_person = off|frame_generation = 2x|scaling_mode = default|hdr_tonemap = off|resolution = 2560x1440|upscaler = dlss-rr ; mine|upscaler_mode = quality|frame_rate = 40|gamma = 12|texture_detail = full|[untested]|water_quality = high|");
                DateTime written = File.GetLastWriteTimeUtc(ini);
                Settings.Push(s, opts, ini);
                Same("nothing changed, nothing written", File.GetLastWriteTimeUtc(ini).Ticks.ToString(), written.Ticks.ToString());
                // 1.3: the haptics' old default (off, written by every earlier Play) becomes on once, in the file
                // too; an off chosen after that stays.
                File.WriteAllText(ini, "[picture]\nds_haptics = off\n");
                Store carried = Stored("synced", "1", "ds_haptics", "off");
                Settings.Pull(carried, opts, ini);
                Same("haptics carried on", Settings.Value(carried, opts, "ds_haptics") + "," + GameIni.Read(ini)["ds_haptics"] + "," + carried.Get("haptics_on_13", ""), "on,on,1");
                File.WriteAllText(ini, "[picture]\nds_haptics = off\n");
                Settings.Pull(carried, opts, ini);
                Same("haptics off again stays off", Settings.Value(carried, opts, "ds_haptics") + "," + GameIni.Read(ini)["ds_haptics"], "off,off");
                Store fresh = Stored("synced", "1");
                Same("haptics on for a new player", Settings.Value(fresh, opts, "ds_haptics"), "on");
                // 1.3 (owner): the controller's camera button held for first person, a Controls row, off by default;
                // On goes to settings.ini as pad_first_person_hold, and F10's change comes back in.
                Opt hold = Array.Find(opts, o => o.Key == "pad_first_person_hold");
                Same("view hold: its row", hold.Group + "," + hold.Otherwise + "," + string.Join("/", hold.Values) + "," + hold.Ini, "Controls,off,off/on,pad_first_person_hold");
                File.WriteAllText(ini, "[picture]\n");
                Settings.Push(Stored("synced", "1", "pad_first_person_hold", "on"), opts, ini);
                Same("view hold: on written", GameIni.Read(ini)["pad_first_person_hold"], "on");
                File.WriteAllText(ini, "[picture]\n");
                Settings.Push(Stored("synced", "1"), opts, ini);
                Same("view hold: off by default", GameIni.Read(ini)["pad_first_person_hold"], "off");
                File.WriteAllText(ini, "[picture]\npad_first_person_hold = on\n");
                Store held = Stored("synced", "1");
                Settings.Pull(held, opts, ini);
                Same("view hold: F10's on pulled", Settings.Value(held, opts, "pad_first_person_hold"), "on");
                // Ray Reconstruction is its own row; settings.ini keeps it as upscaler = dlss-rr.
                Func<string, string, string> rrPush = (upscaler, rr) => { File.WriteAllText(ini, "[picture]\nupscaler = dlss\n"); Settings.Push(Stored("synced", "1", "upscaler", upscaler, "rr", rr), opts, ini); return GameIni.Read(ini)["upscaler"]; };
                Same("rr on with dlss", rrPush("dlss", "on"), "dlss-rr");
                Same("rr off with dlss", rrPush("dlss", "off"), "dlss");
                Same("rr on with fsr", rrPush("fsr", "on"), "fsr");
                // The HDR tone mapper (1.3): the row writes F10's hdr_tonemap, and F10's choice comes in.
                File.WriteAllText(ini, "[picture]\nhdr_tonemap = off\n");
                Settings.Push(Stored("synced", "1", "hdr", "on", "hdr_tonemap", "aces"), opts, ini);
                Same("tone mapper pushed", GameIni.Read(ini)["hdr_tonemap"], "aces");
                File.WriteAllText(ini, "[picture]\nhdr_tonemap = renodrt\n");
                Store mapped = Stored("synced", "1", "hdr", "on");
                Settings.Pull(mapped, opts, ini);
                Same("tone mapper: F10's pulled / default", Settings.Value(mapped, opts, "hdr_tonemap") + "," + Settings.Value(Stored("synced", "1"), opts, "hdr_tonemap"), "renodrt,off");
                Store old = Stored("synced", "1", "upscaler", "dlss-rr");
                File.WriteAllText(ini, "[picture]\nupscaler_mode = quality\n");
                Settings.Pull(old, opts, ini);
                // F10's size, any WxH, comes in from the file.
                File.WriteAllText(ini, "[picture]\nresolution = 3200x1800\n");
                Store sized = Stored("synced", "1", "resolution", "2560x1440");
                Settings.Pull(sized, opts, ini);
                Same("F10's custom size pulled", sized.Get("resolution", ""), "3200x1800");
                // RC4.1: the upscalers' auto exposure, off by default; F10's on comes in.
                File.WriteAllText(ini, "[picture]\nupscaler_auto_exposure = on\n");
                Store exposed = Stored("synced", "1");
                Settings.Pull(exposed, opts, ini);
                Same("upscaler auto exposure: F10's on pulled / default", Settings.Value(exposed, opts, "upscaler_auto_exposure") + "," + Settings.Value(Stored("synced", "1"), opts, "upscaler_auto_exposure"), "on,off");
                Same("an older store's dlss-rr", old.Get("upscaler", "") + "," + old.Get("rr", ""), "dlss,on");
                File.WriteAllText(ini, "[picture]\nupscaler = dlss\n");
                Settings.Pull(old, opts, ini);
                Same("F10 turned rr off", old.Get("upscaler", "") + "," + old.Get("rr", ""), "dlss,off");
                // An older launcher's store (variables: the file never had its choices): its choices win once.
                File.WriteAllText(ini, "[picture]\nupscaler = fsr\nupscaler_mode = default\nframe_rate = 40\n");
                s = Stored("upscaler", "dlss", "upscaler_mode", "0.5", "textures", "1", "framegen", "dlss-3x", "sharpening", "menu");
                Settings.Pull(s, opts, ini);
                Settings.Push(s, opts, ini);
                Same("an older launcher's choices", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "[picture]|prepare_shaders = auto|upscaler_auto_exposure = off|frame_generator = dlss|vram_limit = off|vehicle_sensitivity = default|aim_sensitivity = default|mouse_sensitivity = default|ds_lightbar = default|ds_haptics = on|ds_trigger_strength = 100%|ds_triggers = default|pad_first_person_hold = off|pad_rumble = on|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|texture_detail = 1 level down|exposure = 0.0|upscaler_sharpening = off|first_person = off|frame_generation = 3x|scaling_mode = default|hdr_tonemap = off|resolution = 2560x1440|upscaler = dlss-rr|upscaler_mode = performance|frame_rate = 40|");
                // From then on the file's (F10's) value comes in. (No rr choice in the old store: Ray Reconstruction's default, on.)
                File.WriteAllText(ini, File.ReadAllText(ini).Replace("upscaler = dlss-rr", "upscaler = off"));
                Settings.Pull(s, opts, ini);
                Same("F10's change after that", s.Get("upscaler", ""), "off");
                // Ray tracing: each choice's keys; Auto writes nothing; the file's keys name the choice again. Ultra, High
                // and Medium in Developer mode alone (1.3.1: larp holds the structures at Low in a player's run); a mix
                // set in F10 is Custom, left alone.
                string rt = Path.Combine(dir, @"rt\settings.ini");
                Opt[] rays = Array.FindAll(opts, o => o.Key == "raytracing");
                Func<string, string> chosen = delegate(string choice)
                {
                    Settings.Push(Stored("raytracing", choice, "extra", "DEV=1"), rays, rt);
                    Store back = Stored("synced", "1");
                    Settings.Pull(back, rays, rt);
                    return (File.Exists(rt) ? File.ReadAllText(rt).Replace("\r\n", "|") : "(no file)") + " -> " + back.Get("raytracing", "");
                };
                const string allDefault = "[picture]|rt_lod_light_shadows = default|rt_dynamic_shadows = default|bvh_quality = default|rt_local_shadows = default|rt_directional_shadows = default| -> auto";
                Same("ray tracing auto, no file", chosen("auto"), "(no file) -> auto");
                Same("ray tracing ultra", chosen("ultra"), "[picture]|rt_lod_light_shadows = on|rt_dynamic_shadows = on|bvh_quality = ultra|rt_local_shadows = low|rt_directional_shadows = low| -> ultra");
                Same("ray tracing high", chosen("high"), "[picture]|rt_lod_light_shadows = on|rt_dynamic_shadows = on|bvh_quality = high|rt_local_shadows = low|rt_directional_shadows = low| -> high");
                Same("ray tracing medium", chosen("medium"), "[picture]|rt_lod_light_shadows = default|rt_dynamic_shadows = default|bvh_quality = medium|rt_local_shadows = low|rt_directional_shadows = low| -> medium");
                Same("ray tracing low", chosen("low"), "[picture]|rt_lod_light_shadows = off|rt_dynamic_shadows = default|bvh_quality = low|rt_local_shadows = low|rt_directional_shadows = low| -> low");
                Same("ray tracing auto, over low", chosen("auto"), allDefault);
                // A player's run: Ultra, High and Medium (an older launcher's choice, or the file's) run as Auto, and
                // the file's structures go back to default.
                foreach (string devOnly in new string[] { "ultra", "high", "medium" })
                {
                    chosen(devOnly);
                    Settings.Push(Stored("raytracing", devOnly), rays, rt);
                    Store player = Stored("synced", "1");
                    Settings.Pull(player, rays, rt);
                    Same("ray tracing " + devOnly + ", a player's run", File.ReadAllText(rt).Replace("\r\n", "|") + " -> " + player.Get("raytracing", ""), allDefault);
                }
                Settings.Push(Stored("raytracing", "low"), rays, rt);
                Same("ray tracing low, a player's run", File.ReadAllText(rt).Replace("\r\n", "|"), "[picture]|rt_lod_light_shadows = off|rt_dynamic_shadows = default|bvh_quality = low|rt_local_shadows = low|rt_directional_shadows = low|");
                chosen("auto");
                // A mix from the F10 menu is Custom, and Play leaves it alone: in a player's run as in a developer's.
                foreach (Store mix in new Store[] { Stored("synced", "1", "raytracing", "ultra"), Stored("synced", "1", "raytracing", "ultra", "extra", "DEV=1") })
                {
                    File.WriteAllText(rt, "[untested]\r\nrt_local_shadows = high\r\nbvh_quality = low\r\n");
                    Settings.Pull(mix, rays, rt);
                    Settings.Push(mix, rays, rt);
                    Same("ray tracing custom " + mix.Get("extra", "(a player's run)"), mix.Get("raytracing", "") + " " + File.ReadAllText(rt).Replace("\r\n", "|"), "custom [untested]|rt_local_shadows = high|bvh_quality = low|");
                }
                // A player's F10 values outside every preset (sun shadows High, lamp shadows Ultra) are Custom too: kept.
                File.WriteAllText(rt, "[untested]\r\nrt_directional_shadows = high\r\nrt_local_shadows = ultra\r\n");
                Store f10 = Stored("synced", "1", "raytracing", "high");
                Settings.Pull(f10, rays, rt);
                Settings.Push(f10, rays, rt);
                Same("ray tracing, a player's F10 values kept", f10.Get("raytracing", "") + " " + File.ReadAllText(rt).Replace("\r\n", "|"), "custom [untested]|rt_directional_shadows = high|rt_local_shadows = ultra|");
                // No preset sets the old sun-shadow floor switch.
                foreach (string other in new string[] { "auto", "ultra", "high", "medium", "low", "custom" })
                    Same("env, ray tracing " + other, Env(Stored("raytracing", other), opts).Contains("SUN_FLOOR").ToString(), "False");

                // A pick in any window stays: after the window closes (the main window reads settings.ini again),
                // in a window opened again, and in a launcher started again. (1.2.x: MVFG picked in Advanced was
                // AMD FSR again after Close, the file's old value: Advanced did not write the file.)
                string shared = Path.Combine(dir, @"shared\settings.ini");
                Directory.CreateDirectory(Path.GetDirectoryName(shared));
                File.WriteAllText(shared, "[picture]\r\nframe_generator = fsr\r\nhud_scale = 75%\r\nupscaler = fsr\r\n");
                Store live = Store.Load();
                live.Set("synced", "1");
                Settings.Pull(live, opts, shared);
                // As the main window holds them: the held rows (Ray tracing, at Auto) are greyed out, no pick of theirs.
                Settings.Hold(opts, live);
                foreach (Group g in (Group[])Enum.GetValues(typeof(Group)))   // every page of the sidebar
                {
                    Opt[] rows = Settings.In(opts, g);
                    OptionsPanel window = new OptionsPanel(live, new HelpPane(), 500, rows, delegate { Settings.Push(live, opts, shared); });
                    foreach (Opt o in rows)
                    {
                        if ((o.Ini == null && o.Inis == null) || o.Disabled != null) continue;
                        // The Controls page shows the rows of its mode (Settings.ShownIn): a controller's rows with Controller.
                        live.Set("controls", o.Mode ?? "kbm");
                        // MVFG for the generator; else a value that is not the one shown (not Custom). The window's
                        // list is the row as shown (Opt.Shown: a player's Ray tracing is Auto, Low and Custom).
                        Opt view = o.Shown(Settings.Dev(live)) ?? o;
                        int at = o.Key == "framegen_by" ? Array.IndexOf(view.Values, "mvfg") : window.Picked(o.Key) == 0 ? 1 : 0;
                        window.Pick(o.Key, at);
                        Settings.Pull(live, opts, shared);
                        OptionsPanel again = new OptionsPanel(live, new HelpPane(), 500, rows, delegate { });
                        Store restarted = Store.Load();
                        Settings.Pull(restarted, opts, shared);
                        Same(o.Key + " picked, window closed and opened / launcher restarted", view.Values[again.Picked(o.Key)] + " / " + o.Of(restarted), view.Values[at] + " / " + view.Values[at]);
                    }
                }
                try { Directory.Delete(Store.Dir, true); } catch (IOException) { }

                // The logs button's folder: made if missing; a log file's own folder.
                string logs = Path.Combine(dir, "logs");
                Same("logs folder, missing", Settings.LogFolder(logs) + "," + Directory.Exists(logs), logs + ",True");
                File.WriteAllText(Path.Combine(logs, "larp-1.log"), "");
                Same("logs folder, of a file", Settings.LogFolder(Path.Combine(logs, "larp-1.log")), logs);
            }
            finally { try { Directory.Delete(dir, true); } catch (IOException) { } }

            CarryOverTests(opts);
            ResetKeysTests(opts);
            DefaultBindingsTests(opts, args.Length > 0 ? args[0] : ".");
            // `larp pads`: its lines read, the sidebar's word and the Controls page's line.
            string nl = Environment.NewLine;
            List<Pads.Pad> ds = Pads.Parse("sdl SDL 3.4.22 (X:/pkg/bin/SDL3.dll)" + nl + "pad ps5 sdl DualSense Wireless Controller" + nl + "pad xboxone sdl Xbox Series X Controller" + nl);
            Same("pads: two read", ds.Count + " " + ds[0].Type + "|" + ds[0].Source + "|" + ds[0].Name, "2 ps5|sdl|DualSense Wireless Controller");
            Same("pads: the PlayStation pad named first", Pads.Summary(ds), "DualSense");
            Same("pads: an Xbox pad", Pads.Summary(Pads.Parse("sdl SDL 3.4.22" + nl + "pad xboxone sdl Xbox Wireless Controller")), "Xbox");
            Same("pads: the Edge", Pads.Summary(Pads.Parse("pad ps5 sdl DualSense Edge Wireless Controller")), "DualSense Edge");
            Same("pads: none", Pads.Summary(Pads.Parse("sdl SDL 3.4.22" + nl)), "Keyboard");
            Same("pads: line", Pads.Status(ds, true), "Connected: DualSense Wireless Controller (PlayStation 5), Xbox Series X Controller (Xbox).");
            List<Pads.Pad> nosdl = Pads.Parse("sdl missing SDL3.dll not loaded from X:/pkg/bin/SDL3.dll" + nl + "pad ps4 hid DualShock 4" + nl);
            Same("pads: without SDL3.dll", Pads.Summary(nosdl) + " / " + Pads.Status(nosdl, false), "DualShock 4 / Connected: DualShock 4 (PlayStation 4). Adaptive triggers and haptics are DualSense only. PlayStation controllers need SDL3.dll beside larp.exe.");
            Same("pads: no answer", Pads.Parse(null).Count.ToString(), "0");
            // A DualShock 4 alone greys out the DualSense's rows; with a DualSense too, or none, they stay.
            List<Pads.Pad> ds4 = Pads.Parse("sdl SDL 3.4.22" + nl + "pad ps4 sdl-bluetooth PS4 Controller" + nl);
            Same("pads: DS4 summary and line", Pads.Summary(ds4) + " / " + Pads.Status(ds4, true), "DualShock 4 / Connected: PS4 Controller (PlayStation 4, Bluetooth). Adaptive triggers and haptics are DualSense only.");
            Same("pads: DS4 greys the DualSense rows", (Pads.DualSenseOnly(ds4) != null).ToString(), "True");
            Same("pads: DualSense keeps them", (Pads.DualSenseOnly(ds) != null).ToString() + (Pads.DualSenseOnly(new List<Pads.Pad>()) != null).ToString(), "FalseFalse");
            ds4.AddRange(ds);
            Same("pads: DS4 and DualSense keep them", (Pads.DualSenseOnly(ds4) != null).ToString(), "False");

            // The card: present ones only, an NVIDIA RTX first (an Intel Arc laptop with a docked RTX was held on FSR).
            List<KeyValuePair<string, double>> reg = new List<KeyValuePair<string, double>>();
            reg.Add(new KeyValuePair<string, double>("Intel(R) Arc(TM) A770M Graphics", 16));
            reg.Add(new KeyValuePair<string, double>("NVIDIA GeForce RTX 4070", 12));
            reg.Add(new KeyValuePair<string, double>("NVIDIA GeForce RTX 2060", 6));
            double cardGb;
            Same("card: present RTX over a bigger Arc", Machine.PickCard(reg, new List<string> { "Intel(R) Arc(TM) A770M Graphics", "NVIDIA GeForce RTX 4070" }, out cardGb) + " " + cardGb, "NVIDIA GeForce RTX 4070 12");
            Same("card: an absent RTX is passed over", Machine.PickCard(reg, new List<string> { "Intel(R) Arc(TM) A770M Graphics" }, out cardGb), "Intel(R) Arc(TM) A770M Graphics");
            Same("card: two RTX present, the bigger", Machine.PickCard(reg, new List<string> { "NVIDIA GeForce RTX 2060", "NVIDIA GeForce RTX 4070" }, out cardGb), "NVIDIA GeForce RTX 4070");
            Same("card: no present list, RTX first as before but by memory among them", Machine.PickCard(reg, new List<string>(), out cardGb), "NVIDIA GeForce RTX 4070");

            // MFG Unlocker: the release's SHA256SUMS.txt (v1.7.3's), a name that can't go into a URL, a missing DLL line
            string sums = "004A22747FD00AA0EA906B5D9A6F2F7EF35578631B7F3849DA73CBA811CD1222  MFGUnlocker-v1.7.3.zip" + nl
                + "AE31D1D40AD47C017E7A61C94B40EE828475EBC544BF4A84711C70B7FA46DB7C  MFGUnlocker.dll" + nl;
            string mz, mzs, mds;
            Same("mfg: sums", MfgUnlocker.ParseSums(sums, out mz, out mzs, out mds) + " " + mz + " " + MfgUnlocker.Version(mz) + " " + mzs.Substring(0, 4) + " " + mds.Substring(0, 4),
                "True MFGUnlocker-v1.7.3.zip v1.7.3 004A AE31");
            Same("mfg: odd zip name refused", MfgUnlocker.ParseSums(sums.Replace("v1.7.3.zip", "v1/../x.zip"), out mz, out mzs, out mds).ToString(), "False");
            Same("mfg: no DLL line", MfgUnlocker.ParseSums(sums.Split('\n')[0], out mz, out mzs, out mds).ToString(), "False");

            // VISE: the v0.3.1 release's SHA256SUMS.txt (the Windows runner bundle among the others), an odd name refused
            string vsums = "51bf89faa709dd8a0fb91a3e392993adf425c35bc7b0d08006ea2aa6973b8fa7  VISE-Linux-Runner-Bundle-0.3.1-linux-x64.tar.gz" + nl
                + "daf73a8ae12ce62e2544fc83d1e457f3094874e6bd3243b6e0dc55fd2eeafab6  VISE-Offline-Luau-0.3.1-windows-x64.zip" + nl
                + "22ff9ffba72709a61097597b82c5112a81e2294e123d322492bd9913b0493031  VISE-Runner-Bundle-0.3.1-windows-x64.zip" + nl;
            string vz, vzs;
            Same("vise: sums", Vise.ParseSums(vsums, out vz, out vzs) + " " + vz + " " + Vise.Version(vz) + " " + vzs.Substring(0, 4), "True VISE-Runner-Bundle-0.3.1-windows-x64.zip 0.3.1 22FF");
            Same("vise: odd zip name refused", Vise.ParseSums(vsums.Replace("Bundle-0.3.1-windows", "Bundle-../x-windows"), out vz, out vzs).ToString(), "False");
            Same("vise: no bundle line", Vise.ParseSums(vsums.Split('\n')[0], out vz, out vzs).ToString(), "False");
            // Which of the bundle's files go into bin\vise\ (+ kept if the player has one), which not (-).
            string top = "VISE-Runner-Bundle-0.3.1-windows-x64", picked = "";
            foreach (string e in new string[] { "vise_core.dll", "vise.ini", "xinput1_4.dll", "Install-VISE.cmd", "README.md", "vise-bundle.json", "SHA256SUMS.txt",
                "plugins/vise-menu.asi", "plugins/vise-mnk.asi", "profiles/1.0.2.1.json", "scripts/lib/vise_helpers.luau", "mods/stream/README.txt",
                "licenses/VISE.txt", "tools/vise-manage.py", "sdk/luau/vise.d.luau", "plugins/../xinput1_4.dll", "plugins/", "plugins/x.dll" })
            {
                bool keep;
                string t = Vise.Target(top + "/" + e, top, out keep);
                picked += (t == null ? "-" : t + (keep ? "+" : "")) + " ";
            }
            Same("vise: files", picked.Trim(), @"vise_core.dll vise.ini+ - - - - - plugins\vise-menu.asi plugins\vise-mnk.asi profiles\1.0.2.1.json scripts\lib\vise_helpers.luau+ mods\stream\README.txt+ licenses\VISE.txt - - - - -");
            bool k;
            Same("vise: another folder refused", (Vise.Target("other/vise_core.dll", top, out k) == null).ToString(), "True");
            // vise-mnk.asi new: disabled\; a plugin the player moved stays where it is.
            Same("vise: plugin places", Vise.Place(@"plugins\vise-mnk.asi", r => false) + " " + Vise.Place(@"plugins\vise-mnk.asi", r => r == @"plugins\vise-mnk.asi")
                + " " + Vise.Place(@"plugins\vise-menu.asi", r => false) + " " + Vise.Place(@"plugins\vise-menu.asi", r => r == @"plugins\disabled\vise-menu.asi") + " " + Vise.Place(@"profiles\1.0.2.1.json", r => false),
                @"plugins\disabled\vise-mnk.asi plugins\vise-mnk.asi plugins\vise-menu.asi plugins\disabled\vise-menu.asi profiles\1.0.2.1.json");
            // 1.3: off by default (LARP_VISE unset, its proxy stopped too); On is LARP_VISE=1; LARP_VISE=0 typed is off.
            Same("vise: off by default, and off also stops its proxy", Env(new Store(), opts).Contains("LARP_VISE") + " " + Env(new Store(), opts).Contains("VISE_DISABLE_BOOTSTRAP=1")
                + " " + Env(Stored("vise", "off"), opts).Contains("VISE_DISABLE_BOOTSTRAP=1") + " " + Env(Stored("vise", "on"), opts).Contains("LARP_VISE=1") + " " + Env(Stored("vise", "on"), opts).Contains("VISE_DISABLE")
                + " " + Env(Stored("vise", "on", "extra", "LARP_VISE=0"), opts).Contains("VISE_DISABLE_BOOTSTRAP=1"), "False True True True False True");
            // 1.3's defaults: the hidden menus off (owner; LARP_GRAPHICS_MENU=1 for on), VISE off, the vignette on as the
            // game ships (LARP_NO_VIGNETTE=1 only for off), the render scale the game's own.
            Same("defaults: hidden menus, VISE, vignette, render scale", string.Join(" ", new string[] { Settings.Value(new Store(), opts, "native_menus"), Settings.Value(new Store(), opts, "vise"),
                Settings.Value(new Store(), opts, "vignette"), Settings.Value(new Store(), opts, "taa_scale") }), "off off on default");
            Same("hidden menus: on", Env(Stored("native_menus", "on"), opts).Contains("LARP_GRAPHICS_MENU=1") + " " + Env(Stored("native_menus", "off"), opts).Contains("LARP_GRAPHICS_MENU"), "True False");
            // First Person in the View cycle is not the hidden menus' (larp: LARP_VIEW_FIRST_PERSON=1, off by default):
            // neither On nor Off here sets it.
            Same("hidden menus on: no first person in the View cycle", Env(Stored("native_menus", "on"), opts).Contains("LARP_VIEW_FIRST_PERSON").ToString(), "False");
            Same("hidden menus off: first person in the View cycle untouched", Env(Stored("native_menus", "off"), opts).Contains("LARP_VIEW_FIRST_PERSON").ToString(), "False");
            Same("vignette: off still turns it off", Env(Stored("vignette", "off"), opts).Contains("LARP_NO_VIGNETTE=1") + " " + Env(Stored("vignette", "on"), opts).Contains("LARP_NO_VIGNETTE"), "True False");

            SettingsTiers(opts);
            SmallCardTests(opts);
            BugReportFiles();

            Console.WriteLine(fails == 0 ? "launcher tests: all pass" : "launcher tests: " + fails + " failed");
            return fails == 0 ? 0 : 1;
        }
    }
}
