// "Save a bug report" (owner, 1.3: one player log explains a bug, sent in one click): one zip on the Desktop with
// the newest larp log (and the one before it when it is from the last 24 h), the game's settings.ini and crashes.log, controls.ini,
// the bindings.ini in use (the default or a picked one), launcher.ini, BUILD.txt and a system.txt (Windows, processor, RAM, card and
// driver, the NVIDIA shader heap's state, displays, versions). No saves, no cache, nothing of the game's folder, no file over 50 MB (said in
// system.txt). The Windows user name in the copied text becomes <user>. Nothing is uploaded.
using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Forms;

namespace Larp
{
    static class BugReport
    {
        public const long MaxBytes = 50L << 20;
        public const string Help = "Makes one zip on your Desktop with your newest log, your settings and your PC's details \u2014 attach it to your bug report. No saves or game files.";

        // The logs to send: the newest larp-*.log, and the one before it when that one was written in the 24 h before `now`.
        public static List<string> Logs(string logDir, DateTime now)
        {
            List<string> logs = new List<string>(Directory.Exists(logDir) ? Directory.GetFiles(logDir, "larp-*.log") : new string[0]);
            logs.Sort((a, b) => File.GetLastWriteTime(b).CompareTo(File.GetLastWriteTime(a)));
            if (logs.Count > 1 && now - File.GetLastWriteTime(logs[1]) > TimeSpan.FromHours(24)) logs.RemoveRange(1, logs.Count - 1);
            if (logs.Count > 2) logs.RemoveRange(2, logs.Count - 2);
            return logs;
        }

        // The zip's files, (name in the zip, path), those that are there: the logs, then the settings files (null paths skipped).
        public static List<KeyValuePair<string, string>> Files(string logDir, DateTime now, params string[] others)
        {
            List<KeyValuePair<string, string>> files = new List<KeyValuePair<string, string>>();
            foreach (string log in Logs(logDir, now)) files.Add(new KeyValuePair<string, string>(Path.GetFileName(log), log));
            foreach (string p in others)
                if (!string.IsNullOrEmpty(p) && File.Exists(p) && !files.Exists(f => f.Key.Equals(Path.GetFileName(p), StringComparison.OrdinalIgnoreCase)))
                    files.Add(new KeyValuePair<string, string>(Path.GetFileName(p), p));
            return files;
        }

        // `text` with the user name `user` in paths (\Users\name, /Users/name, the profile folder wherever it is) as <user>.
        public static string Scrub(string text, string user, string profile)
        {
            if (string.IsNullOrEmpty(user)) return text;
            if (!string.IsNullOrEmpty(profile) && Path.GetFileName(profile).Equals(user, StringComparison.OrdinalIgnoreCase))
            {
                string parent = Path.GetDirectoryName(profile);
                foreach (string sep in new string[] { "\\", "/", "\\\\" })
                    text = Regex.Replace(text, "(" + Regex.Escape(parent.Replace("\\", sep) + sep) + ")" + Regex.Escape(user) + @"(?![\w.-])", "$1<user>", RegexOptions.IgnoreCase);
            }
            return Regex.Replace(text, @"([\\/]Users[\\/]+)" + Regex.Escape(user) + @"(?![\w.-])", "$1<user>", RegexOptions.IgnoreCase);
        }

        // Writes `zip`: each file read shared (the game may still be writing its log) and scrubbed, one over `max`
        // bytes left out and said at the end of system.txt, which comes last.
        public static void Write(string zip, List<KeyValuePair<string, string>> files, string system, long max, string user, string profile)
        {
            StringBuilder skipped = new StringBuilder();
            using (FileStream fs = new FileStream(zip, FileMode.CreateNew))
            using (ZipArchive z = new ZipArchive(fs, ZipArchiveMode.Create))
            {
                foreach (KeyValuePair<string, string> f in files)
                {
                    long size = new FileInfo(f.Value).Length;
                    if (size > max) { skipped.AppendLine("Left out: " + f.Key + " (" + (size >> 20) + " MB, over " + (max >> 20) + " MB)"); continue; }
                    string text;
                    using (FileStream r = new FileStream(f.Value, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                    using (StreamReader sr = new StreamReader(r, Encoding.UTF8)) text = sr.ReadToEnd();
                    Entry(z, f.Key, Scrub(text, user, profile));
                }
                Entry(z, "system.txt", Scrub(system + skipped, user, profile));
            }
        }

        static void Entry(ZipArchive z, string name, string text)
        {
            using (StreamWriter w = new StreamWriter(z.CreateEntry(name).Open(), new UTF8Encoding(false))) w.Write(text);
        }

        // The PC and larp, one line each, for system.txt. `heap`: launcher.ini's shader heap state (MainForm.HeapKept).
        public static string System_(string larp, string buildTxt, bool dev, string heap = "")
        {
            StringBuilder s = new StringBuilder();
            s.AppendLine("Made: " + DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss zzz"));
            s.AppendLine("Developer mode: " + (dev ? "ON (LARP_DEV=1: every settings guard off)" : "off"));
            s.AppendLine("Launcher: " + Assembly.GetExecutingAssembly().GetName().Version.ToString(3));
            try { if (buildTxt != null && File.Exists(buildTxt)) s.AppendLine("Build: " + File.ReadAllLines(buildTxt)[0]); } catch (Exception) { }
            s.AppendLine("larp.exe: " + (larp ?? "not found"));
            s.AppendLine("Windows: " + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName") + " " + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "DisplayVersion")
                + " (build " + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuild") + "." + Reg(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "UBR") + ")");
            s.AppendLine("Processor: " + Reg(@"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").Trim() + ", " + Environment.ProcessorCount + " threads");
            s.AppendLine(string.Format("RAM: {0:0.0} GB", Machine.RamGB()));
            double vram;
            string card = Machine.Card(out vram);
            s.AppendLine(string.Format("Card larp picks: {0}, {1:0.0} GB", card ?? "none found", vram));
            s.AppendLine("NVIDIA shader heap: " + MainForm.HeapWord(heap, MainForm.HeapCheck(card)));
            try
            {
                using (System.Management.ManagementObjectSearcher q = new System.Management.ManagementObjectSearcher("SELECT Name, DriverVersion, DriverDate, ConfigManagerErrorCode FROM Win32_VideoController"))
                    foreach (System.Management.ManagementBaseObject o in q.Get())
                        s.AppendLine("Card: " + o["Name"] + ", driver " + o["DriverVersion"] + " (" + o["DriverDate"] + "), error code " + o["ConfigManagerErrorCode"]);
            }
            catch (Exception e) { s.AppendLine("Cards: WMI failed: " + e.Message); }
            foreach (Screen sc in Screen.AllScreens)
                s.AppendLine("Display " + sc.DeviceName + (sc.Primary ? " (main)" : "") + ": " + sc.Bounds.Width + "x" + sc.Bounds.Height + " at " + Display.Hz(sc.DeviceName) + " Hz");
            return s.ToString();
        }

        static string Reg(string key, string value)
        {
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(key))
                    return k == null ? "?" : (k.GetValue(value) ?? "?").ToString();
            }
            catch (Exception) { return "?"; }
        }

        // The zip on the Desktop for this launcher's folders; its path.
        public static string Save(Store store, string larp)
        {
            string root = larp == null ? null : Settings.Root(larp), here = Path.GetDirectoryName(Application.ExecutablePath);
            string build = root != null && File.Exists(Path.Combine(root, "BUILD.txt")) ? Path.Combine(root, "BUILD.txt") : Path.Combine(here, "BUILD.txt");
            string ini = larp == null ? null : Settings.IniFile(store, larp);
            // crashes.log (beside settings.ini): larp's line per crash of the game.
            List<KeyValuePair<string, string>> files = Files(Store.LogDir, DateTime.Now,
                ini, ini == null ? null : Path.Combine(Path.GetDirectoryName(ini), "crashes.log"), larp == null ? null : KeyBindings.IniPath(larp),
                larp == null ? null : Settings.BindingsFile(store, Settings.Options(), larp), Path.Combine(Store.Dir, "launcher.ini"), build);
            string zip = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "larp-bug-report-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".zip");
            Write(zip, files, System_(larp, build, Settings.Dev(store), store.Get("heap", "")), MaxBytes, Environment.UserName, Environment.GetFolderPath(Environment.SpecialFolder.UserProfile));
            return zip;
        }
    }
}
