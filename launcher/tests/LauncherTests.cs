// The launcher's logic, without its windows and without starting anything: the settings-for-this-PC rules
// (Recommended.For), every row against larp's own source (its settings.ini values and the variables larp
// reads), what a run is given (Settings.Environment_, Arguments) and the game's settings.ini (GameIni, Pull,
// Push). Run by scripts\test-launcher.ps1 with the repository's folder; exit code 1 on a failure.
using System;
using System.Collections.Generic;
using System.Diagnostics;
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
        static void Rows(Opt[] opts, string repo)
        {
            string[] branches = { "origin/feat/larp-screenfx", "origin/port/community-features", "origin/feat/larp-mfg" };
            List<string> settings = new List<string>(new string[] { File.ReadAllText(Path.Combine(repo, @"crates\larp-game\src\settings.rs")) });
            foreach (string b in branches) settings.Add(Git(repo, "show " + b + ":crates/larp-game/src/settings.rs"));
            StringBuilder rust = new StringBuilder();
            foreach (string dir in new string[] { "crates", "apps" })
                foreach (string f in Directory.GetFiles(Path.Combine(repo, dir), "*.rs", SearchOption.AllDirectories)) rust.Append(File.ReadAllText(f));
            string all = rust.ToString();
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
                        Match m = Regex.Match(settings[0], "untested\\(\"" + o.Inis[k] + "\",[^\n]*?Kind::\\w+, (\\w+), When");
                        string list = Regex.Match(settings[0], "const " + m.Groups[1].Value + ": &\\[Choice\\] = &\\[(.*?)\\];").Groups[1].Value;
                        Same(o.Key + ": settings.ini has " + o.Inis[k], (m.Success && list.Length > 0).ToString(), "True");
                        foreach (string[] texts in o.Presets)
                            if (texts != null) Same(o.Key + ": " + o.Inis[k] + " takes " + texts[k], (texts[k] == "default" || list.Contains("c(\"" + texts[k] + "\"")).ToString(), "True");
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
            List<string[]> plain = KeyBindings.Merged(keymap, "", false);
            Same("key bindings: the keymap's own", keys(plain, "foot", "melee"), "Mouse1, V | held");
            Same("key bindings: a tap", keys(plain, "foot", "crouch"), "Ctrl, C | tap");
            Same("key bindings: unbound", keys(plain, "vehicle", "lean_forward"), " | held");
            // A line of the file wins; the key it binds leaves the keymap's actions in that section only.
            List<string[]> mine = KeyBindings.Merged(keymap, "[foot]\nreload = Mouse4\njump = R | tap\n", false);
            Same("key bindings: the file's line", keys(mine, "foot", "jump"), "R | tap");
            Same("key bindings: its key leaves the section's others", keys(mine, "foot", "reload"), "Mouse4 | held");
            Same("key bindings: other sections keep it", keys(mine, "general", "radio_menu"), "R | held");
            // Lines before any section: [general], [foot] and [menu].
            List<string[]> old = KeyBindings.Merged(keymap, "pause = P\n", false);
            Same("key bindings: an old file's line", keys(old, "general", "pause") + " / " + keys(old, "menu", "back"), "P | held / Esc, Backspace, Mouse2 | held");
            // melee_on_mouse1 = separate.
            Same("key bindings: melee apart", keys(KeyBindings.Merged(keymap, "", true), "foot", "melee"), "V | held");
            Same("key bindings: melee on F", keys(KeyBindings.Merged(keymap, "[foot]\nmelee = Mouse1\n", true), "foot", "melee"), "F | held");
            // What a run does: separate unless the row or controls.ini says with_shoot (the row wins).
            Same("melee: the default", KeyBindings.SeparateMelee("separate", "").ToString(), "True");
            Same("melee: controls.ini's with_shoot", KeyBindings.SeparateMelee("separate", "[mouse]\nmelee_on_mouse1 = With_Shoot\n").ToString(), "False");
            Same("melee: the row's with_shoot", KeyBindings.SeparateMelee("with_shoot", "melee_on_mouse1 = separate\n").ToString(), "False");
            Same("melee: no row value given", KeyBindings.SeparateMelee(null, "").ToString(), "True");
            Same("melee: the row's default", Array.Find(Settings.Options(), o => o.Key == "melee_on_mouse1").Otherwise, "separate");
            string text = KeyBindings.Text(plain);
            Same("key bindings: the list has every situation", (text.Contains("On foot  [foot]") && text.Contains("Menus and the map  [menu]") && text.Contains("Cycling  [bicycle]")).ToString(), "True");
            // larp can neither read nor set the game's control scheme: the list says which one its keys are for.
            Same("key bindings: the scheme's note first", text.StartsWith(KeyBindings.Scheme).ToString() + KeyBindings.Scheme.Contains("Classic"), "TrueTrue");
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

        static int Main(string[] args)
        {
            // The launcher's own settings file (a panel saves it at every pick): in a folder of this run.
            Environment.SetEnvironmentVariable("LARP_LAUNCHER_DIR", Path.Combine(Path.GetTempPath(), "larp-launcher-test-store-" + Guid.NewGuid().ToString("N")));
            // 8 GB cards, 16 GB of RAM, 6 cores: the lightest settings, never 4K.
            Check("NVIDIA GeForce RTX 4060", 8, 15.8, 12, 1080, "console=series-s resolution=1920x1080 upscaler=dlss upscaler_mode=performance textures=1 level down framegen=off fps=30");
            Check("AMD Radeon RX 6600", 8, 15.8, 6, 1440, "console=series-s resolution=1920x1080 upscaler=fsr upscaler_mode=performance textures=1 level down framegen=off fps=30");
            Check("NVIDIA GeForce RTX 5080", 15.9, 31.6, 16, 1440, "resolution=2560x1440 upscaler=dlss upscaler_mode=balanced framegen=off fps=60");
            Check("NVIDIA GeForce RTX 4090", 24, 64, 32, 2160, "resolution=2560x1440 upscaler=dlss upscaler_mode=quality framegen=off fps=60");
            // No RTX: FSR.
            Check("NVIDIA GeForce GTX 1080 Ti", 11, 32, 12, 1440, "resolution=2560x1440 upscaler=fsr upscaler_mode=balanced framegen=off fps=60");
            Check(null, 0, 16, 8, 0, "resolution=2560x1440 framegen=off fps=30");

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
            Same("coherent: upscaler off, no frame generation", fixedRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "off", "framegen", "2x", "rr", "on")), "off,off,off,default");
            Same("coherent: FSR, no Ray Reconstruction", fixedRows("NVIDIA GeForce RTX 5080", Stored("upscaler", "fsr", "rr", "on")), "fsr,off,off,default");
            Same("coherent: what changed is said", Coherent.Fix(Stored("upscaler", "off", "framegen", "2x"), "NVIDIA GeForce RTX 5080"), "Frame generation needs DLSS or FSR upscaling: off.");
            Same("coherent: nothing to put right", Coherent.Fix(Stored("upscaler", "dlss", "framegen", "2x"), "NVIDIA GeForce RTX 4070"), "");
            // Frame generation on every NVIDIA card (1.2.4): RTX 20/30 keep DLSS and Ray Reconstruction, their DLSS or
            // Skodar generator is Automatic (FSR's there); GTX gets FSR for both; RTX 40/50 as chosen.
            Same("coherent: RTX 30, Skodar", fixedRows("NVIDIA GeForce RTX 3080", Stored("upscaler", "dlss", "rr", "on", "framegen", "3x", "framegen_by", "skodar")), "dlss,on,3x,default");
            Same("coherent: RTX 20, DLSS generator", fixedRows("NVIDIA GeForce RTX 2060", Stored("framegen", "2x", "framegen_by", "dlss")), "dlss,off,2x,default");
            Same("coherent: RTX 30, what changed is said", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "dlss"), "NVIDIA GeForce RTX 3060"),
                "DLSS frame generation needs an RTX 40/50 card: the frame generator is Automatic (FSR frame generation with DLSS upscaling).");
            Same("coherent: GTX 16, DLSS rows", fixedRows("NVIDIA GeForce GTX 1660 SUPER", Stored("upscaler", "dlss", "rr", "on", "framegen", "2x", "framegen_by", "skodar")), "fsr,off,2x,default");
            Same("coherent: GTX, what changed is said", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "dlss"), "NVIDIA GeForce GTX 1080 Ti"),
                "DLSS needs an NVIDIA RTX card: AMD FSR upscales. DLSS frame generation needs an RTX 40/50 card: the frame generator is Automatic (FSR frame generation).");
            Same("coherent: RTX 40, DLSS generator kept", fixedRows("NVIDIA GeForce RTX 4090", Stored("framegen", "2x", "framegen_by", "dlss")), "dlss,off,2x,dlss");
            // MFG Unlocker on: an RTX 30 keeps Skodar / DLSS frame generation (larp.exe asks the driver; FSR if it says no).
            Same("coherent: RTX 30 + MFG Unlocker, Skodar kept", Coherent.Fix(Stored("framegen", "2x", "framegen_by", "skodar", "mfg_unlocker", "on"), "NVIDIA GeForce RTX 3090"), "");
            Same("coherent: RTX 30 + MFG Unlocker off, back to Automatic", fixedRows("NVIDIA GeForce RTX 3090", Stored("framegen", "2x", "framegen_by", "skodar", "mfg_unlocker", "off")), "dlss,off,2x,default");
            foreach (string c in new string[] { "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA GeForce RTX 5090", "NVIDIA RTX 4000 Ada Generation", "NVIDIA RTX PRO 6000 Blackwell Workstation Edition" })
                Same("DLSS frame generation: " + c, Coherent.DlssFg(c).ToString(), "True");
            foreach (string c in new string[] { "NVIDIA GeForce RTX 3090 Ti", "NVIDIA GeForce RTX 2080 Ti", "NVIDIA Quadro RTX 4000", "NVIDIA RTX A4000", "NVIDIA GeForce GTX 1650", "AMD Radeon RX 7900 XTX" })
                Same("no DLSS frame generation: " + c, Coherent.DlssFg(c).ToString(), "False");
            Func<string, string> notes = card =>
            {
                Opt[] o = Settings.Options();
                Coherent.Notes(o, card);
                Opt up = Array.Find(o, x => x.Key == "upscaler"), by = Array.Find(o, x => x.Key == "framegen_by");
                return up.Notes[0] + " | " + by.Notes[0] + " | " + by.Notes[1] + " | " + by.Notes[5];
            };
            const string fgOnly = "RTX 40/50, or this card with the MFG Unlocker on (the game asks NVIDIA's driver); else FSR frame generation.";
            Same("notes: RTX 30", notes("NVIDIA GeForce RTX 3070"), "RTX cards. | FSR frame generation with DLSS upscaling. | " + fgOnly + " | " + fgOnly);
            Same("notes: GTX", notes("NVIDIA GeForce GTX 1660 Ti"), "RTX cards only: this card gets AMD FSR. | FSR frame generation. | " + fgOnly + " | " + fgOnly);
            Same("notes: RTX 50 as they were", notes("NVIDIA GeForce RTX 5080").Split('|')[1].Trim().StartsWith("RTX 40/50: Skodar").ToString(), "True");

            Opt[] opts = Settings.Options();
            Rows(opts, args.Length > 0 ? args[0] : ".");
            // No Ray tracing preset writes what breaks the game: the sun's shadows Low (blocky tiles, N12-122-sunLow).
            Opt rays0 = Array.Find(opts, o => o.Key == "raytracing");
            foreach (string[] p in rays0.Presets)
                if (p != null) Same("ray tracing presets: sun shadows never low", p[Array.IndexOf(rays0.Inis, "rt_directional_shadows")] == "low" ? "low" : "safe", "safe");
            // What Recommended sets is in the rows' lists.
            foreach (KeyValuePair<string, string> p in Recommended.For("NVIDIA GeForce RTX 4060", 8, 15.8, 12, 1080))
                Same("recommended " + p.Key + "=" + p.Value + " is a row's value", (Array.IndexOf(Array.Find(opts, o => o.Key == p.Key).Values, p.Value) >= 0).ToString(), "True");

            // The variables: nothing chosen, every row changed, a stored value no list has (the default runs, as
            // the list shows), Further switches.
            // The F10 menu's About page: the version (three parts) and the log folder.
            Dictionary<string, string> about = Settings.Environment_(new Store(), opts, @"X:\pkg\bin\larp.exe");
            Same("env, F10's About", about["LARP_VERSION"].Split('.').Length + " " + (about["LARP_LOG_DIR"] == Store.LogDir), "3 True");
            Same("env, nothing chosen", Env(new Store(), opts), "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0");
            Same("env, every row changed", Env(Stored("resolution", "1280x720", "vignette", "on", "lumasharpen", "0.65", "vibrance", "-0.3", "sharpen_mode", "cas", "log", "warn"), opts),
                "LARP_LOG=warn LARP_LUMASHARPEN=0.65 LARP_MFG_UNLOCKER=0 LARP_SHARPEN_MODE=cas LARP_VIBRANCE=-0.3");
            Same("env, values no list has", Env(Stored("resolution", "7680x4320", "lumasharpen", "off", "vignette", "menu"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0");
            Same("further switches, several on a line", string.Join("|", Settings.ExtraItems("LARP_MEMORY_LINE=0 LARP_DRIVER_CACHE_PRESSURE_MB=0\nLARP_CACHE_DIR=C:\\My Games\\x\n# c=1\nreflex=boost")),
                "LARP_MEMORY_LINE=0|LARP_DRIVER_CACHE_PRESSURE_MB=0|LARP_CACHE_DIR=C:\\My Games\\x|reflex=boost");
            Same("env, further switches", Env(Stored("extra", "reflex=boost\n# no\nLARP_RESOLUTION = 1920x1080"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_REFLEX=boost LARP_RESOLUTION=1920x1080 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0");
            Same("env, the other rows changed", Env(Stored("gradient", "off", "overlay", "off", "flare", "off", "dof", "off", "hdr", "on", "mfg_unlocker", "on", "fg_backend", "streamline", "movies", "all", "prompts", "keys", "resolution", "3440x1440", "vignette", "on"), opts),
                "LARP_FG_BACKEND=streamline LARP_HDR=1 LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=1 LARP_NO_DOF=1 LARP_NO_LENS_FLARE=1 LARP_NO_SCREEN_OVERLAY=1 LARP_PROMPTS=keys LARP_SHARPEN_MODE=nis LARP_SKIP_BINK=all LARP_VIBRANCE=0");
            // #203: Screen gradient is held On (a stored Off sets nothing); its row says why.
            Opt gradient = Array.Find(opts, o => o.Key == "gradient");
            Same("screen gradient held on", gradient.Of(Stored("gradient", "off")) + " " + gradient.Names[0] + " " + (gradient.Disabled != null), "on On (held: #203) True");
            // The sensitivities are settings.ini's (the F10 menu changes them too), not variables.
            Same("env, the mouse rows", Env(Stored("mouse_mode", "stick", "mouse_sens", "2", "aim_sens", "0.5", "mouse_invert", "on", "vehicle_auto_center", "off", "melee_on_mouse1", "with_shoot", "native_input", "native"), opts),
                "LARP_LUMASHARPEN=0 LARP_MELEE_ON_MOUSE1=with_shoot LARP_MFG_UNLOCKER=0 LARP_MOUSE_INVERT_Y=1 LARP_MOUSE_MODE=stick LARP_NATIVE_INPUT=1 LARP_NO_VIGNETTE=1 LARP_SHARPEN_MODE=nis LARP_VEHICLE_AUTO_CENTER=off LARP_VIBRANCE=0");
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
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0");
            Same("arguments", Settings.Arguments(Stored("game_exe", @"D:\g\game.exe", "console", "series-s"), opts), "run \"D:\\g\\game.exe\" --console series-s --execute -- -skipToIIS");
            Same("arguments, the intro played", Settings.Arguments(Stored("game_exe", "g.exe", "intro", "play"), opts), "run \"g.exe\" --console series-x --execute");
            Same("arguments, console not in the list", Settings.Arguments(Stored("game_exe", "g.exe", "console", "xbox"), opts), "run \"g.exe\" --console series-x --execute -- -skipToIIS");

            // Owned add-ons: store ids only (12 letters and digits), upper-cased, each once; given as LARP_OWNED.
            string dropped;
            Same("owned ids", Settings.OwnedIds(" 9pn4llbr8rch, 9PLVSSH8849X;9PN4LLBR8RCH bad-id 9PN4LLBR8RC\n", out dropped) + " | " + dropped,
                "9PN4LLBR8RCH,9PLVSSH8849X | bad-id, 9PN4LLBR8RC");
            Same("owned ids, none", Settings.OwnedIds("", out dropped) + "|" + dropped, "|");
            Same("env, owned add-ons", Env(Stored("owned_addons", "9pn4llbr8rch, nope"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_OWNED=9PN4LLBR8RCH LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0");
            Same("env, owned add-ons, none valid", Env(Stored("owned_addons", "nope"), opts),
                "LARP_LUMASHARPEN=0 LARP_MFG_UNLOCKER=0 LARP_NO_VIGNETTE=1 LARP_SHARPEN_MODE=nis LARP_VIBRANCE=0");

            // The game folder check: shaders.rpf beside the game's .exe.
            string game = Path.Combine(Path.GetTempPath(), "larp-launcher-test-game-" + Guid.NewGuid().ToString("N"));
            Directory.CreateDirectory(game);
            Same("game folder without shaders.rpf", Settings.MissingGameFiles(Path.Combine(game, "game.exe")), "shaders.rpf");
            File.WriteAllText(Path.Combine(game, "shaders.rpf"), "");
            Same("game folder with shaders.rpf", Settings.MissingGameFiles(Path.Combine(game, "game.exe")), "");
            Directory.Delete(game, true);

            // The first Play's shader heap step: over once set, not needed, or asked (also when cancelled).
            Same("heap: set / nothing to do / failed before asking / not run",
                "" + MainForm.HeapSettled(0, false) + MainForm.HeapSettled(3, false) + MainForm.HeapSettled(1, false) + MainForm.HeapSettled(-1, false), "TrueTrueFalseFalse");
            Same("heap: asked, then No / Windows' question cancelled / failed / set",
                "" + MainForm.HeapSettled(2, true) + MainForm.HeapSettled(-1, true) + MainForm.HeapSettled(1, true) + MainForm.HeapSettled(0, true), "TrueTrueTrueTrue");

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
            Same("prepare: phases", Prepare.Phase("shaders") + "|" + Prepare.Phase("pipelines") + "|" + Prepare.Phase("list"), "Translating the game's shaders|Making pipelines|Checking what changed");
            Same("prepare: counts", Prepare.Count(0, 83000, 0) + "|" + Prepare.Count(1200, 83000, 45) + "|" + Prepare.Count(41500, 83000, 250) + "|" + Prepare.Count(10, 83000, 9000) + "|" + Prepare.Count(0, 0, 0),
                "0 of 83,000  \u00b7  working out the time left|1,200 of 83,000  \u00b7  under a minute left|41,500 of 83,000  \u00b7  about 4 min left|10 of 83,000  \u00b7  about 3 h left|");

            // settings.ini: the file's other lines stay; F10's change comes in; the rows go out.
            string dir = Path.Combine(Path.GetTempPath(), "larp-launcher-test-" + Guid.NewGuid().ToString("N"));
            string ini = Path.Combine(dir, @"7952987A\settings.ini");
            try
            {
                // No file yet: one is made with the rows.
                Settings.Push(Stored("synced", "1", "upscaler", "fsr"), opts, ini);
                Same("a new settings.ini", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "[picture]|prepare_shaders = auto|frame_generator = default|vram_limit = off|vehicle_sensitivity = default|aim_sensitivity = default|mouse_sensitivity = default|ds_lightbar = default|ds_haptics = off|ds_trigger_strength = 100%|ds_triggers = default|pad_rumble = on|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|texture_detail = full|exposure = 0.0|upscaler_sharpening = off|first_person = off|frame_rate = 60|frame_generation = off|upscaler_mode = performance|upscaler = fsr|resolution = 2560x1440|");
                File.WriteAllText(ini, "; larp's settings\n[picture]\nupscaler = dlss-rr ; mine\nupscaler_mode = default\nframe_rate = 40\ngamma = 12\ntexture_detail = 0.25\n[untested]\nwater_quality = high\n");
                Store s = Stored("synced", "1", "upscaler_mode", "quality", "fps", "60");
                Settings.Pull(s, opts, ini);
                Same("pulled", s.Get("upscaler", "") + "," + s.Get("rr", "") + "," + s.Get("upscaler_mode", "") + "," + s.Get("fps", "") + "," + s.Get("textures", "-"), "dlss,on,quality,40,-");
                s.Set("framegen", "2x");
                Settings.Push(s, opts, ini);
                Same("pushed", File.ReadAllText(ini).Replace("\r\n", "|"),
                    "; larp's settings|[picture]|prepare_shaders = auto|frame_generator = default|vram_limit = off|vehicle_sensitivity = default|aim_sensitivity = default|mouse_sensitivity = default|ds_lightbar = default|ds_haptics = off|ds_trigger_strength = 100%|ds_triggers = default|pad_rumble = on|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|exposure = 0.0|upscaler_sharpening = off|first_person = off|frame_generation = 2x|resolution = 2560x1440|upscaler = dlss-rr ; mine|upscaler_mode = quality|frame_rate = 40|gamma = 12|texture_detail = full|[untested]|water_quality = high|");
                DateTime written = File.GetLastWriteTimeUtc(ini);
                Settings.Push(s, opts, ini);
                Same("nothing changed, nothing written", File.GetLastWriteTimeUtc(ini).Ticks.ToString(), written.Ticks.ToString());
                // Ray Reconstruction is its own row; settings.ini keeps it as upscaler = dlss-rr.
                Func<string, string, string> rrPush = (upscaler, rr) => { File.WriteAllText(ini, "[picture]\nupscaler = dlss\n"); Settings.Push(Stored("synced", "1", "upscaler", upscaler, "rr", rr), opts, ini); return GameIni.Read(ini)["upscaler"]; };
                Same("rr on with dlss", rrPush("dlss", "on"), "dlss-rr");
                Same("rr off with dlss", rrPush("dlss", "off"), "dlss");
                Same("rr on with fsr", rrPush("fsr", "on"), "fsr");
                Store old = Stored("synced", "1", "upscaler", "dlss-rr");
                File.WriteAllText(ini, "[picture]\nupscaler_mode = quality\n");
                Settings.Pull(old, opts, ini);
                // F10's size, any WxH, comes in from the file.
                File.WriteAllText(ini, "[picture]\nresolution = 3200x1800\n");
                Store sized = Stored("synced", "1", "resolution", "2560x1440");
                Settings.Pull(sized, opts, ini);
                Same("F10's custom size pulled", sized.Get("resolution", ""), "3200x1800");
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
                    "[picture]|prepare_shaders = auto|frame_generator = dlss|vram_limit = off|vehicle_sensitivity = default|aim_sensitivity = default|mouse_sensitivity = default|ds_lightbar = default|ds_haptics = off|ds_trigger_strength = 100%|ds_triggers = default|pad_rumble = on|perf_size = 100%|perf_position = top left|hud_scale = 100%|hud_placement = centered|texture_detail = 1 level down|exposure = 0.0|upscaler_sharpening = off|first_person = off|frame_generation = 3x|resolution = 2560x1440|upscaler = dlss|upscaler_mode = performance|frame_rate = 40|");
                // From then on the file's (F10's) value comes in.
                File.WriteAllText(ini, File.ReadAllText(ini).Replace("upscaler = dlss", "upscaler = off"));
                Settings.Pull(s, opts, ini);
                Same("F10's change after that", s.Get("upscaler", ""), "off");
                // Ray tracing: each choice's keys; Auto writes nothing; the file's keys name the choice again.
                string rt = Path.Combine(dir, @"rt\settings.ini");
                Opt[] rays = Array.FindAll(opts, o => o.Key == "raytracing");
                Func<string, string> chosen = delegate(string choice)
                {
                    Settings.Push(Stored("raytracing", choice), rays, rt);
                    Store back = Stored("synced", "1");
                    Settings.Pull(back, rays, rt);
                    return (File.Exists(rt) ? File.ReadAllText(rt).Replace("\r\n", "|") : "(no file)") + " -> " + back.Get("raytracing", "");
                };
                Same("ray tracing auto, no file", chosen("auto"), "(no file) -> auto");
                Same("ray tracing ultra", chosen("ultra"), "[picture]|rt_lod_light_shadows = on|rt_dynamic_shadows = on|bvh_quality = ultra|rt_local_shadows = ultra|rt_directional_shadows = ultra| -> ultra");
                Same("ray tracing high", chosen("high"), "[picture]|rt_lod_light_shadows = on|rt_dynamic_shadows = on|bvh_quality = high|rt_local_shadows = high|rt_directional_shadows = high| -> high");
                Same("ray tracing medium", chosen("medium"), "[picture]|rt_lod_light_shadows = default|rt_dynamic_shadows = default|bvh_quality = medium|rt_local_shadows = medium|rt_directional_shadows = medium| -> medium");
                Same("ray tracing low", chosen("low"), "[picture]|rt_lod_light_shadows = off|rt_dynamic_shadows = default|bvh_quality = low|rt_local_shadows = low|rt_directional_shadows = medium| -> low");
                Same("ray tracing auto, over low", chosen("auto"), "[picture]|rt_lod_light_shadows = default|rt_dynamic_shadows = default|bvh_quality = default|rt_local_shadows = default|rt_directional_shadows = default| -> auto");
                // A mix from the F10 menu is Custom, and Play leaves it alone.
                File.WriteAllText(rt, "[untested]\r\nrt_local_shadows = high\r\nbvh_quality = low\r\n");
                Store mix = Stored("synced", "1", "raytracing", "ultra");
                Settings.Pull(mix, rays, rt);
                Settings.Push(mix, rays, rt);
                Same("ray tracing custom", mix.Get("raytracing", "") + " " + File.ReadAllText(rt).Replace("\r\n", "|"), "custom [untested]|rt_local_shadows = high|bvh_quality = low|");
                // No preset lets the sun's shadows below Medium (their Low gives blocky tiles).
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
                foreach (Group g in (Group[])Enum.GetValues(typeof(Group)))   // every page of the sidebar
                {
                    Opt[] rows = Settings.In(opts, g);
                    OptionsPanel window = new OptionsPanel(live, new HelpPane(), 500, rows, delegate { Settings.Push(live, opts, shared); });
                    foreach (Opt o in rows)
                    {
                        if ((o.Ini == null && o.Inis == null) || o.Disabled != null) continue;
                        // MVFG for the generator; else a value that is not the one shown (not Custom).
                        int at = o.Key == "framegen_by" ? Array.IndexOf(o.Values, "mvfg") : window.Picked(o.Key) == 0 ? 1 : 0;
                        window.Pick(o.Key, at);
                        Settings.Pull(live, opts, shared);
                        OptionsPanel again = new OptionsPanel(live, new HelpPane(), 500, rows, delegate { });
                        Store restarted = Store.Load();
                        Settings.Pull(restarted, opts, shared);
                        Same(o.Key + " picked, window closed and opened / launcher restarted", o.Values[again.Picked(o.Key)] + " / " + o.Of(restarted), o.Values[at] + " / " + o.Values[at]);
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

            Console.WriteLine(fails == 0 ? "launcher tests: all pass" : "launcher tests: " + fails + " failed");
            return fails == 0 ? 0 : 1;
        }
    }
}
