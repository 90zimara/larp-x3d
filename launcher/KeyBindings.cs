// The keyboard and mouse bindings for the Controls page's "Keyboard and mouse" section: larp's built-in keymap
// (crates\larp-hle\src\modules\gameinput\keymap.txt, compiled into this program as a resource) with the
// player's controls.ini over it, as a read-only list by situation; and the controls.ini larp reads, opened or
// put back to the default, and brought up to 1.3's keymap once (TopUp). Also the simple controller layout's
// bindings.ini (bindings.txt there, a resource too; the package ships it beside larp.exe), which larp is given
// instead of controls.ini when the player picks it (Settings.BindingsFile).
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
        public static string Default() { return Resource("keymap.txt"); }

        // The simple controller layout's bindings.ini (the package's bin\bindings.ini is the same file).
        public static string DefaultBindings() { return Resource("bindings.txt"); }

        static string Resource(string name)
        {
            using (Stream s = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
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
        // shortcut: other names of an action (sprint for run) and a trigger keeping its mouse button are larp's
        // alone; mirror them here if the list must show them.
        public static List<string[]> Merged(string keymap, string user)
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
                    result.Add(new[] { r[0], r[1], string.Join(", ", keys.ToArray()), r[3] });
                }
            }
            return result;
        }

        // The game's control scheme the stand-in pad is laid out for: larp can neither read nor set it.
        public const string Scheme = "These keys are for the game's default control scheme: use the game's default control scheme (Settings > Controls > Control scheme).";

        // A bindings.ini as the page's window shows it: the scheme's note, what the file is, then its lines as they are.
        public static string BindingsText(string path, string text)
        {
            return Scheme + "\r\n\r\n" + path + "\r\nbindings.ini: each line a controller button, trigger or stick direction = the keys "
                + "and mouse buttons that press it, the same keys in every situation. Read at the game's start; controls.ini "
                + "is not used while a bindings.ini is (Folders > Mouse and keys).\r\n\r\n" + (text ?? "").Replace("\r\n", "\n").Replace("\n", "\r\n");
        }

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

        // The whole "Keyboard and mouse" section back to its defaults (players: "Reset" left their settings as they
        // were): every row of the section to its default and the Folders page's Mouse and keys to its default
        // (controls.ini; a bindings.ini picked there was read instead, so resetting controls.ini alone changed
        // nothing in the game). The caller saves the store.
        public static void ResetRows(Store s, Opt[] opts)
        {
            foreach (Opt o in Settings.In(opts, Group.Keyboard)) s.Set(o.Key, o.Otherwise);
            s.Set("bindings", "");
        }

        // controls.ini as the default keymap; the file it replaces is kept as controls.ini.bak.
        public static void Reset(string path)
        {
            if (File.Exists(path)) File.Copy(path, path + ".bak", true);
            File.WriteAllText(path, Default().Replace("\r\n", "\n").Replace("\n", "\r\n"), new UTF8Encoding(false));
        }

        // 1.3's changes to keymap lines a controls.ini of 1.2 (the keymap of then, as the package shipped it) has:
        // (section, action, 1.2's value, 1.3's). The other new keys of 1.3 are lines a 1.2 file does not have, which
        // larp takes from the keymap by itself (minus keys the file binds in that section). 1.3 RC5's added keys (P
        // pauses, CapsLock focuses, Mouse4 the weapon wheel, Mouse5 cover) over the lines the earlier keymaps had.
        // (1.3's Shift handbrake is gone again: RC5's Shift leans forward on a bike, owner.)
        static readonly string[][] Changed13 = {
            new[] { "general", "pause", "Esc | held", "Esc, P | held" },
            new[] { "general", "focus", "T | tap", "T, CapsLock | tap" },
            new[] { "general", "weapon_menu", "Tab | held", "Tab, Mouse4 | held" },
            new[] { "tab_menu", "keep_open", "Tab | held", "Tab, Mouse4 | held" },
            new[] { "foot", "cover", "Q | held", "Q, Mouse5 | held" },
        };

        // A line's value as keys and how, for comparing: "m,v|held".
        static string Norm(string value)
        {
            string how = How(value);
            return string.Join(",", Keys(value).ConvertAll(k => k.ToLowerInvariant()).ToArray()) + "|" + (how.Length == 0 ? "held" : how);
        }

        // Brings a controls.ini up to 1.3's keymap (Changed13): a line still exactly as 1.2's keymap had it (the
        // player did not change it) takes 1.3's value, unless a key 1.3 adds is bound by another line of its section
        // (then the line stays: the key would do both). A line the player changed, emptied or left out is not
        // touched. The file is kept as controls.ini.before-1.3 first. What it did, "" for nothing.
        public static string TopUp(string path)
        {
            if (!File.Exists(path)) return "";
            string text = File.ReadAllText(path);
            string[] lines = text.Replace("\r\n", "\n").Split('\n');
            List<string[]> all = Lines(text);
            List<string> said = new List<string>();
            bool changed = false;
            string section = "";
            for (int n = 0; n < lines.Length; n++)
            {
                string line = lines[n].Split(';', '#')[0].Trim();
                if (line.StartsWith("[") && line.EndsWith("]")) { section = line.Substring(1, line.Length - 2).Trim().ToLowerInvariant(); continue; }
                int eq = line.IndexOf('=');
                if (eq <= 0) continue;
                string action = line.Substring(0, eq).Trim().ToLowerInvariant(), value = line.Substring(eq + 1).Trim();
                foreach (string[] c in Changed13)
                {
                    if (c[0] != section || c[1] != action || Norm(value) != Norm(c[2])) continue;
                    List<string> before = Keys(c[2]);
                    List<string> added = Keys(c[3]).FindAll(k => !before.Exists(b => string.Equals(b, k, StringComparison.OrdinalIgnoreCase)));
                    string[] other = all.Find(l => l[0] == section && l[1] != action && Keys(l[2]).Exists(k => added.Exists(a => string.Equals(a, k, StringComparison.OrdinalIgnoreCase))));
                    if (other != null) { said.Add("[" + section + "] " + action + " kept (" + string.Join(", ", added.ToArray()) + " is " + other[1] + "'s there)"); continue; }
                    lines[n] = c[1] + " = " + c[3];
                    said.Add("[" + section + "] " + lines[n]);
                    changed = true;
                }
            }
            if (changed)
            {
                File.Copy(path, path + ".before-1.3", true);
                File.WriteAllText(path, string.Join("\r\n", lines), new UTF8Encoding(false));
            }
            return string.Join("; ", said.ToArray());
        }

        // The bindings.ini beside larp.exe (the simple controller layout) back to the shipped one when it is there and
        // differs (the file it replaces is kept as bindings.ini.bak); whether it was written. One that is not there
        // stays away.
        public static bool ResetBindings(string path)
        {
            string want = DefaultBindings().Replace("\r\n", "\n");
            if (want.Length == 0 || !File.Exists(path) || File.ReadAllText(path).Replace("\r\n", "\n") == want) return false;
            File.Copy(path, path + ".bak", true);
            File.WriteAllText(path, want.Replace("\n", "\r\n"), new UTF8Encoding(false));
            return true;
        }
    }
}
