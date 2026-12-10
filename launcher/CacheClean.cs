// The Folders page's cache size and its Clean old cache button: `larp clean-cache` with the run's variables (its
// LARP_CACHE_DIR, LARP_CACHE_MAX_GB), which deletes what no run will use again by the rule a run's start uses
// (crates\larp-pipeline\src\prune.rs: old shader sets of other versions and switch combinations, pipeline folders
// of other drivers, old pipelines, a crash's temporary files; the sets used last stay). Never the game's files,
// saves or settings: only larp's own folders in the cache folder.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;

namespace Larp
{
    static class CacheClean
    {
        // "Cache: 12.3 GB" for the folder (nothing there yet: "Cache: empty").
        public static string SizeText(string dir)
        {
            long n = Directory.Exists(dir) ? CarryOver.Size(dir) : 0;
            return n == 0 ? "Cache: empty" : "Cache: " + CarryOver.Bytes(n);
        }

        // The line larp.exe printed ("cache: freed ..."), or a note when it gave none.
        public static string Said(string output, int code)
        {
            string last = null;
            foreach (string line in (output ?? "").Split('\n'))
                if (line.Trim().StartsWith("cache:")) last = line.Trim();
            if (last != null) return "Clean old cache: " + last.Substring("cache:".Length).Trim();
            return "Clean old cache: larp.exe gave no answer (code " + code + ").";
        }

        // Runs `larp clean-cache` (`dry`: only says) with the run's variables, up to 10 minutes; its answer.
        public static string Run(string larp, Dictionary<string, string> env, bool dry)
        {
            try
            {
                ProcessStartInfo i = new ProcessStartInfo(larp, dry ? "clean-cache --dry" : "clean-cache");
                i.WorkingDirectory = Settings.Root(larp);
                i.UseShellExecute = false; i.CreateNoWindow = true; i.RedirectStandardOutput = true; i.RedirectStandardError = true;
                List<string> inherited = new List<string>();
                foreach (System.Collections.DictionaryEntry e in i.EnvironmentVariables)
                    if (e.Key.ToString().StartsWith("LARP_", StringComparison.OrdinalIgnoreCase)) inherited.Add(e.Key.ToString());
                foreach (string k in inherited) i.EnvironmentVariables.Remove(k);
                foreach (KeyValuePair<string, string> p in env) i.EnvironmentVariables[p.Key] = p.Value;
                using (Process p = Process.Start(i))
                {
                    System.Threading.Tasks.Task<string> said = p.StandardOutput.ReadToEndAsync();
                    p.StandardError.ReadToEndAsync();
                    if (!p.WaitForExit(600000)) { try { p.Kill(); } catch (InvalidOperationException) { } return "Clean old cache: stopped after 10 minutes."; }
                    return Said(said.Wait(5000) ? said.Result : "", p.ExitCode);
                }
            }
            catch (Exception e) { return "Clean old cache: " + e.Message; }
        }
    }
}
