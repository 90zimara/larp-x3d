// The keyboard and mouse bindings for the Controls page's "Keyboard and mouse" section: larp's built-in keymap
// (crates\larp-hle\src\modules\gameinput\keymap.txt, compiled into this program as a resource) with the
// player's controls.ini over it, as a read-only list by situation; and the controls.ini larp reads, opened or
// put back to the default.
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Text;

namespace Larp
{
    static class KeyBindings
    {
        // The sections in the keymap's order and what each is called on the page.
        static readonly string[][] Situations = {
            new[] { "general", "Everywhere" }, new[] { "foot", "On foot" }, new[] { "aim", "Aiming (right mouse held)" },
            new[] { "vehicle", "Driving" }, new[] { "aircraft", "Flying" }, new[] { "bicycle", "Cycling" },
            new[] { "swim", "Swimming" }, new[] { "parachute", "Parachute" }, new[] { "phone", "Phone" },
            new[] { "tab_menu", "Weapon wheel (Tab held)" }, new[] { "minigame", "Minigame (U switches it)" }, new[] { "menu", "Menus and the map" },
        };

        // The built-in keymap (the package's controls.ini is the same file).
        public static string Default()
        {
            using (Stream s = Assembly.GetExecutingAssembly().GetManifestResourceStream("keymap.txt"))
            {
                if (s == null) return "";
                using (StreamReader r = new StreamReader(s, Encoding.UTF8)) return r.ReadToEnd();
            }
        }

        // An ini's `key = value` lines as (section, key, value), the section "" before the first; `;` and `#`
        // start a comment, as larp reads it.
        static List<string[]> Lines(string text)
        {
            List<string[]> out_ = new List<string[]>();
            string section = "";
            foreach (string raw in (text ?? "").Split('\n'))
            {
                string line = raw.Split(';', '#')[0].Trim();
                if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1, line.Length - 2).Trim().ToLowerInvariant(); continue; }
                int eq = line.IndexOf('=');
                if (eq > 0) out_.Add(new[] { section, line.Substring(0, eq).Trim().ToLowerInvariant(), line.Substring(eq + 1).Trim() });
            }
            return out_;
        }

        static List<string> Keys(string value)
        {
            List<string> keys = new List<string>();
            foreach (string k in value.Split('|')[0].Split(','))
                if (k.Trim().Length > 0 && !keys.Exists(x => string.Equals(x, k.Trim(), StringComparison.OrdinalIgnoreCase))) keys.Add(k.Trim());
            return keys;
        }

        static string How(string value)
        {
            int bar = value.IndexOf('|');
            return bar < 0 ? "" : value.Substring(bar + 1).Trim().ToLowerInvariant();
        }

        // Each situation's bindings: (section, action, keys, how), the keymap's with `user` (controls.ini's text)
        // over it line by line. As larp: lines before any section are [general]'s, [foot]'s and [menu]'s, an
        // action's lines add up, and a key the file binds in a section leaves the keymap's actions there.
        // `separateMelee`: melee_on_mouse1 = separate (Mouse1 leaves [foot]'s melee; F if nothing is left).
        // shortcut: other names of an action (sprint for run) and a trigger keeping its mouse button are larp's
        // alone; mirror them here if the list must show them.
        public static List<string[]> Merged(string keymap, string user, bool separateMelee)
        {
            List<string[]> defaults = Lines(keymap), mine = Lines(user);
            List<string[]> result = new List<string[]>();
            foreach (string[] situation in Situations)
            {
                string sec = situation[0];
                bool old = sec == "general" || sec == "foot" || sec == "menu";
                Func<string[], bool> here = l => l[0] == sec || (old && l[0] == "");
                List<string> taken = new List<string>();
                List<string[]> rows = new List<string[]>();
                foreach (string[] d in defaults)
                {
                    if (d[0] != sec) continue;
                    List<string[]> given = mine.FindAll(l => here(l) && l[1] == d[1]);
                    List<string> keys = new List<string>();
                    string how = "";
                    bool fromFile = given.Count > 0;
                    foreach (string[] g in fromFile ? given : new List<string[]> { d })
                    {
                        foreach (string k in Keys(g[2])) if (!keys.Exists(x => string.Equals(x, k, StringComparison.OrdinalIgnoreCase))) keys.Add(k);
                        if (how.Length == 0) how = How(g[2]);
                    }
                    if (how.Length == 0) how = How(d[2]);
                    if (fromFile) taken.AddRange(keys);
                    rows.Add(new[] { sec, d[1], string.Join(", ", keys.ToArray()), how.Length == 0 ? "held" : how, fromFile ? "1" : "" });
                }
                foreach (string[] r in rows)
                {
                    List<string> keys = Keys(r[2]);
                    if (r[4] != "1") keys.RemoveAll(k => taken.Exists(t => string.Equals(t, k, StringComparison.OrdinalIgnoreCase)));
                    if (separateMelee && sec == "foot" && r[1] == "melee")
                    {
                        keys.RemoveAll(k => string.Equals(k, "Mouse1", StringComparison.OrdinalIgnoreCase));
                        if (keys.Count == 0) keys.Add("F");
                    }
                    result.Add(new[] { r[0], r[1], string.Join(", ", keys.ToArray()), r[3] });
                }
            }
            return result;
        }

        // What a run does with melee_on_mouse1: the launcher's row when it says with_shoot (its variable), else
        // controls.ini's value; separate unless with_shoot (larp's default since 1.2.4).
        public static bool SeparateMelee(string row, string user)
        {
            if (row == "with_shoot") return false;
            string[] line = Lines(user).FindLast(l => l[1] == "melee_on_mouse1");
            return line == null || !string.Equals(line[2].Trim(), "with_shoot", StringComparison.OrdinalIgnoreCase);
        }

        // The game's control scheme the stand-in pad is laid out for: larp can neither read nor set it.
        public const string Scheme = "These keys are for the game's Classic control scheme: set Settings > Controls > Control scheme to Classic in the game.";

        // The list as the page's window shows it: the scheme's note, a heading per situation, an action a line.
        public static string Text(List<string[]> merged)
        {
            StringBuilder b = new StringBuilder(Scheme + "\r\n");
            foreach (string[] situation in Situations)
            {
                List<string[]> rows = merged.FindAll(r => r[0] == situation[0]);
                if (rows.Count == 0) continue;
                b.Append("\r\n");
                b.Append(situation[1] + "  [" + situation[0] + "]\r\n");
                foreach (string[] r in rows)
                    b.Append("  " + r[1].Replace('_', ' ').PadRight(18) + (r[2].Length == 0 ? "-" : r[2]).PadRight(34) + (r[3] == "held" ? "" : r[3]) + "\r\n");
            }
            return b.ToString();
        }

        // The controls.ini larp reads for `larp` (larp.exe): the one in the folder above larp.exe's, else the
        // one beside it (larp's order); with neither, where the package keeps it (Settings.Root).
        public static string IniPath(string larp)
        {
            string dir = Path.GetDirectoryName(larp), up = Path.GetDirectoryName(dir);
            foreach (string p in new[] { up == null ? null : Path.Combine(up, "controls.ini"), Path.Combine(dir, "controls.ini") })
                if (p != null && File.Exists(p)) return p;
            return Path.Combine(Settings.Root(larp), "controls.ini");
        }

        // controls.ini as the default keymap; the file it replaces is kept as controls.ini.bak.
        public static void Reset(string path)
        {
            if (File.Exists(path)) File.Copy(path, path + ".bak", true);
            File.WriteAllText(path, Default().Replace("\r\n", "\n").Replace("\n", "\r\n"), new UTF8Encoding(false));
        }
    }
}
