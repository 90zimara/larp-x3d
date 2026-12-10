// The render settings whose default is the console's (larp-game settings.rs CONSOLE_DEFAULTS, the one source; the
// launcher tests check this copy against it): a value neither Series S nor Series X runs by default, nor larp's own
// default, asks first (owner, 1.3: "changing render settings will give a warning"), as F10 does, with Cancel the
// default answer. settings.ini edits ask nothing.
using System;
using System.Collections.Generic;

namespace Larp
{
    static class RenderMarks
    {
        // A setting: its settings.ini key, F10's label, Series S's and Series X's own values, larp's default (-1: the
        // console's), and its known issue from a value up (-1: none; the issue's number, empty where none was filed).
        public sealed class Entry
        {
            public string Key, Label, Issue, What;
            public double S, X, Larp, From;
        }

        public static readonly Entry[] All = {
            new Entry { Key = "global_illumination_quality", Label = "Global illumination quality", S = 1, X = 1, Larp = -1, From = 3, Issue = "PR #248", What = "an 8 x 8 grid on cars and glass" },
            new Entry { Key = "bvh_quality", Label = "Ray-tracing structure quality", S = 0, X = 2, Larp = 0, From = -1 },
            new Entry { Key = "rt_directional_shadows", Label = "Ray-traced sun shadows", S = 0, X = 0, Larp = -1, From = 1, Issue = "", What = "hair casts no shadow in the sun" },
            new Entry { Key = "rt_local_shadows", Label = "Ray-traced local shadows", S = 0, X = 0, Larp = -1, From = 1, Issue = "#244", What = "black 16 x 16 blocks in lamp shadows" },
            new Entry { Key = "rt_lod_light_shadows", Label = "Ray-traced distant lights", S = 0, X = 0, Larp = -1, From = -1 },
            new Entry { Key = "rt_dynamic_shadows", Label = "Ray-traced moving shadows", S = 1, X = 1, Larp = -1, From = -1 },
            new Entry { Key = "shadow_soft_shadows", Label = "Soft shadows", S = 2, X = 2, Larp = 0, From = 1, Issue = "#180", What = "16 x 16 shadow blocks" },
        };

        // A choice's text as the title's number (low 0 to ultra+ 4, off 0, on 1); -1: not one ("default").
        static double Number(string text)
        {
            int at = Array.IndexOf(new string[] { "low", "medium", "high", "ultra", "ultra+" }, text);
            if (at >= 0) return at;
            return text == "off" ? 0 : text == "on" ? 1 : -1;
        }

        // What value `text` of `key` is, as F10 says it before applying it ("Ray-traced local shadows medium: known
        // issue #244, ..."), without the question; null: unmarked (larp's or a console's default, or not one of these).
        public static string Why(string key, string text)
        {
            Entry e = Array.Find(All, x => x.Key == key);
            double v = Number(text);
            if (e == null || v < 0 || v == e.S || v == e.X || v == e.Larp) return null;
            if (e.From >= 0 && v >= e.From)
                return e.Label + " " + text + ": known issue" + (e.Issue.Length > 0 ? " " + e.Issue : "") + ", " + e.What;
            return e.Label + " " + text + ": not a console default";
        }

        // The question before row `o` takes `value` (null: it asks none): for a key of these, F10's; for a row over
        // several keys (Ray tracing), each key its preset sets to a marked value.
        public static string Warning(Opt o, string value)
        {
            if (o.Inis == null)
            {
                string why = o.Ini == null ? null : Why(o.Ini, value);
                if (why == null) return null;
                return why + (why.Contains(": known issue") ? ". Not a console default. Apply anyway?" : ". Apply anyway?");
            }
            int at = Array.IndexOf(o.Values, value);
            string[] texts = at < 0 || o.Presets == null ? null : o.Presets[at];
            if (texts == null) return null;
            List<string> each = new List<string>();
            for (int k = 0; k < o.Inis.Length; k++)
            {
                string why = Why(o.Inis[k], texts[k]);
                if (why != null) each.Add(why);
            }
            if (each.Count == 0) return null;
            return o.Label + " " + o.Names[at] + " sets values the consoles don't use by default: " + string.Join("; ", each.ToArray()) + ". Apply anyway?";
        }
    }
}
