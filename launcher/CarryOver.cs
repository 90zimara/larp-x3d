// Bringing a player's things over from an older larp-dilih folder after an update (owner 2026-12-07: "a button so
// its easier for users to carry over to new updates"). A release is unpacked into a folder of its own; beside its
// launcher are data\ (the game's settings.ini and saves), cache\ (translated shaders and pipelines, often GBs) and
// controls.ini. The launcher's own settings (launcher.ini) are in %LOCALAPPDATA%\larp-launcher, shared by every
// version already. data\ and controls.ini are copied (the old version keeps working); cache\ is moved on the same
// drive (instant, no extra space), else copied. What this folder had is kept as <name>.before-carry-over-<time>;
// nothing in the old folder is deleted, and a game folder or this folder itself is refused as the source.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    static class CarryOver
    {
        public const string AskKey = "carry_over_ask";   // "never": the first-start question is not asked again

        // This install's folder: where larp.exe's runs keep data\ and cache\ (the folder above bin\).
        public static string Here()
        {
            string larp = Settings.LarpExe();
            return larp != null ? Settings.Root(larp) : Path.GetDirectoryName(Application.ExecutablePath);
        }

        static string Full(string dir) { return Path.GetFullPath(dir).TrimEnd('\\', '/'); }

        public static bool IsInstall(string dir)
        {
            return File.Exists(Path.Combine(dir, "larp-launcher.exe")) || File.Exists(Path.Combine(dir, @"bin\larp.exe"));
        }

        // Why `source` cannot be brought over into `here` (null: it can).
        public static string Refuse(string source, string here)
        {
            if (string.IsNullOrEmpty(source) || !Directory.Exists(source)) return "That folder is not there.";
            if (string.Equals(Full(source), Full(here), StringComparison.OrdinalIgnoreCase)) return "That is this version's own folder.";
            foreach (string f in new string[] { "shaders.rpf", "game.exe", "game_scarlett_master.exe" })
                if (File.Exists(Path.Combine(source, f))) return "That is the game's folder, not a larp-dilih folder: nothing is taken from it.";
            if (!IsInstall(source)) return "No larp-dilih in that folder (no larp-launcher.exe or bin\\larp.exe).";
            if (!Directory.Exists(Path.Combine(source, "data")) && !Directory.Exists(Path.Combine(source, "cache")) && !File.Exists(Path.Combine(source, "controls.ini")))
                return "That larp-dilih folder has no data\\, cache\\ or controls.ini to bring over.";
            return null;
        }

        // Any file in a title's saves folder (data\<title id>\saves\...).
        public static bool HasSaves(string data)
        {
            try
            {
                foreach (string title in Directory.GetDirectories(data))
                {
                    string saves = Path.Combine(title, "saves");
                    if (Directory.Exists(saves) && Directory.GetFiles(saves, "*", SearchOption.AllDirectories).Length > 0) return true;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return false;
        }

        // When a folder's larp was built: its launcher's or larp.exe's time (unpacking keeps the zip's times).
        static DateTime Built(string dir)
        {
            DateTime t = DateTime.MinValue;
            foreach (string f in new string[] { "larp-launcher.exe", @"bin\larp.exe" })
            {
                string p = Path.Combine(dir, f);
                if (File.Exists(p) && File.GetLastWriteTimeUtc(p) > t) t = File.GetLastWriteTimeUtc(p);
            }
            return t;
        }

        static string[] Dirs(string dir)
        {
            try { return Directory.GetDirectories(dir); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return new string[0];
        }

        // Where an older larp-dilih folder may be: beside `here`, and one level inside each folder beside it. A release
        // is often unpacked into a folder of its own (Downloads\Larp-dilih-1.2.4.1\larp-dilih-c02ab34dc\ beside
        // Downloads\Larp-dilih-1.3\larp-dilih-...\; players reported the bring-over finding nothing): when `here` is
        // the only larp-dilih in its folder, the folders beside that folder are looked in too.
        static List<string> Around(string here)
        {
            List<string> found = new List<string>();
            string parent = Path.GetDirectoryName(Full(here));
            if (parent == null) return found;
            foreach (string dir in Dirs(parent))
            {
                found.Add(dir);
                found.AddRange(Dirs(dir));
            }
            string grand = Path.GetDirectoryName(parent);
            bool alone = found.TrueForAll(d => string.Equals(Full(d), Full(here), StringComparison.OrdinalIgnoreCase) || !IsInstall(d));
            if (grand != null && alone)
                foreach (string dir in Dirs(grand))
                    if (!string.Equals(Full(dir), Full(parent), StringComparison.OrdinalIgnoreCase)) found.AddRange(Dirs(dir));
            return found;
        }

        // A picked folder that is no larp-dilih folder itself but holds one (the folder a release was unpacked into):
        // the newest one in it; else the folder as it is.
        public static string Resolve(string dir)
        {
            if (string.IsNullOrEmpty(dir) || !Directory.Exists(dir) || IsInstall(dir)) return dir;
            string best = null;
            foreach (string sub in Dirs(dir))
                if (IsInstall(sub) && (best == null || Built(sub) > Built(best))) best = sub;
            return best ?? dir;
        }

        // The newest other larp-dilih folder near `here` ([`Around`]) with a data\ folder (with saves in it if `saves`);
        // null: none.
        public static string Newest(string here, bool saves)
        {
            string best = null;
            foreach (string dir in Around(here))
            {
                string data = Path.Combine(dir, "data");
                if (Refuse(dir, here) != null || !Directory.Exists(data) || (saves && !HasSaves(data))) continue;
                if (best == null || Built(dir) > Built(best)) best = dir;
            }
            return best;
        }

        // "1.2.3 (larp-dilih-1a2b3c4)": its launcher's version and BUILD.txt's package name.
        public static string Version(string dir)
        {
            string v = "", exe = Path.Combine(dir, "larp-launcher.exe"), build = Path.Combine(dir, "BUILD.txt");
            try
            {
                if (File.Exists(exe))
                {
                    string[] parts = (FileVersionInfo.GetVersionInfo(exe).FileVersion ?? "").Split('.');
                    if (parts.Length >= 3) v = parts[0] + "." + parts[1] + "." + parts[2];
                }
                if (File.Exists(build))
                {
                    string[] lines = File.ReadAllLines(build), words = (lines.Length > 0 ? lines[0] : "").Split(' ');
                    string name = words[words.Length - 1];
                    if (name.StartsWith("larp-dilih")) v = v.Length > 0 ? v + " (" + name + ")" : name;
                }
            }
            catch (Exception) { }
            return v.Length > 0 ? v : "(version not known)";
        }

        public static long Size(string path)
        {
            long n = 0;
            try
            {
                if (File.Exists(path)) return new FileInfo(path).Length;
                if (!Directory.Exists(path)) return 0;
                foreach (string f in Directory.GetFiles(path, "*", SearchOption.AllDirectories)) n += new FileInfo(f).Length;
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return n;
        }

        public static string Bytes(long n)
        {
            return n >= 1L << 30 ? string.Format("{0:0.0} GB", n / 1073741824.0) : n >= 1L << 20 ? string.Format("{0:0} MB", n / 1048576.0) : string.Format("{0:0} KB", Math.Ceiling(n / 1024.0));
        }

        // A folder moves (a rename, instant) only on its own drive; to another it is copied.
        public static bool SameDrive(string a, string b)
        {
            return string.Equals(Path.GetPathRoot(Path.GetFullPath(a)), Path.GetPathRoot(Path.GetFullPath(b)), StringComparison.OrdinalIgnoreCase);
        }

        // The old controls.ini is the player's own: it differs from the one here (the package's default), or there is none here.
        public static bool ControlsDiffer(string old, string here)
        {
            if (!File.Exists(old)) return false;
            if (!File.Exists(here)) return true;
            Func<string, string> text = f => File.ReadAllText(f).Replace("\r\n", "\n").Trim();
            return text(old) != text(here);
        }

        // `path`.before-carry-over-<yyyyMMdd-HHmm>, with -2, -3 ... when that is taken.
        public static string BackupName(string path, DateTime now)
        {
            string name = path.TrimEnd('\\', '/') + ".before-carry-over-" + now.ToString("yyyyMMdd-HHmm"), at = name;
            for (int n = 2; File.Exists(at) || Directory.Exists(at); n++) at = name + "-" + n;
            return at;
        }

        // What is at `path` renamed out of the way (an empty folder is removed); the backup's path, null: none made.
        public static string Backup(string path, DateTime now)
        {
            if (File.Exists(path)) { string b = BackupName(path, now); File.Move(path, b); return b; }
            if (!Directory.Exists(path)) return null;
            if (Directory.GetFileSystemEntries(path).Length == 0) { Directory.Delete(path); return null; }
            string d = BackupName(path, now);
            Directory.Move(path, d);
            return d;
        }

        // `from` (a file or a folder) to `to`: moved, or copied into `to`.carrying and renamed when whole, so a copy
        // cancelled (OperationCanceledException) or failed leaves `to` as it was. What was at `to` is backed up.
        public static string Carry(string from, string to, bool move, DateTime now, Action<long> copied, Func<bool> cancelled)
        {
            bool file = File.Exists(from);
            if (move)
            {
                string kept = Backup(to, now);
                if (file) File.Move(from, to); else Directory.Move(from, to);
                return kept;
            }
            string temp = to + ".carrying";
            if (Directory.Exists(temp)) Directory.Delete(temp, true);   // a copy of ours cut short before
            if (File.Exists(temp)) File.Delete(temp);
            try
            {
                if (file) CopyFile(from, temp, copied, cancelled);
                else CopyTree(from, temp, copied, cancelled);
            }
            catch (Exception)
            {
                try { if (file) File.Delete(temp); else Directory.Delete(temp, true); } catch (Exception) { }
                throw;
            }
            string backup = Backup(to, now);
            if (file) File.Move(temp, to); else Directory.Move(temp, to);
            return backup;
        }

        static void CopyTree(string from, string to, Action<long> copied, Func<bool> cancelled)
        {
            Directory.CreateDirectory(to);
            foreach (string f in Directory.GetFiles(from)) CopyFile(f, Path.Combine(to, Path.GetFileName(f)), copied, cancelled);
            foreach (string d in Directory.GetDirectories(from)) CopyTree(d, Path.Combine(to, Path.GetFileName(d)), copied, cancelled);
        }

        static void CopyFile(string from, string to, Action<long> copied, Func<bool> cancelled)
        {
            byte[] buffer = new byte[1 << 20];
            using (FileStream i = new FileStream(from, FileMode.Open, FileAccess.Read, FileShare.Read))
            using (FileStream o = new FileStream(to, FileMode.CreateNew, FileAccess.Write))
            {
                int n;
                while ((n = i.Read(buffer, 0, buffer.Length)) > 0)
                {
                    if (cancelled()) throw new OperationCanceledException();
                    o.Write(buffer, 0, n);
                    copied(n);
                }
            }
            File.SetLastWriteTimeUtc(to, File.GetLastWriteTimeUtc(from));
        }

        // The launcher's data or cache folder set inside the old folder (Folders page) pointed at this folder's.
        public static void Repoint(Store s, string source, string here, bool data, bool cache)
        {
            string root = Full(source) + "\\";
            foreach (string key in new string[] { data ? "data_dir" : null, cache ? "cache_dir" : null })
            {
                string v = key == null ? "" : s.Get(key, "");
                if (v.Length > 0 && (Full(v) + "\\").StartsWith(root, StringComparison.OrdinalIgnoreCase))
                    s.Set(key, Path.Combine(here, (Full(v) + "\\").Substring(root.Length).TrimEnd('\\')));
            }
            s.Save();
        }

        // Whether to ask at this start: not turned off, no saves here yet, and an older folder beside this one has some.
        public static bool ShouldAsk(Store s, string here, out string source)
        {
            source = null;
            if (s.Get(AskKey, "") == "never") return false;
            if (HasSaves(Settings.Folder(s, "data_dir", Path.Combine(here, "data")))) return false;
            source = Newest(here, true);
            return source != null;
        }

        public static void NeverAsk(Store s) { s.Set(AskKey, "never"); s.Save(); }

        // ---- the windows ----

        // The first start of a new version: asked once a start until saves are here or "Don't ask again".
        public static void FirstStart(IWin32Window owner, Store store, Action<string> done)
        {
            string source;
            if (!ShouldAsk(store, Here(), out source)) return;
            int answer = Choose(owner, "Bring over from an older version",
                "Found larp-dilih " + Version(source) + " in " + source + ".\n\nBring over your settings, saves and shaders?",
                "Yes", "Not now", "Don't ask again");
            if (answer == 0) Ask(owner, store, source, done);
            else if (answer == 2) NeverAsk(store);
        }

        // The Folders page's button: a folder picker at this folder's parent, on the newest older folder.
        public static void Pick(IWin32Window owner, Store store, Action<string> done)
        {
            string here = Here();
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = "The older larp-dilih folder to bring your settings, saves, shaders and controls over from.";
                d.ShowNewFolderButton = false;
                d.SelectedPath = Newest(here, false) ?? Path.GetDirectoryName(Full(here)) ?? here;
                if (d.ShowDialog(owner) != DialogResult.OK) return;
                Ask(owner, store, d.SelectedPath, done);
            }
        }

        // What was found and what to bring, with checkboxes; then the carry-over with a progress bar.
        public static void Ask(IWin32Window owner, Store store, string source, Action<string> done)
        {
            source = Resolve(source);
            string here = Here(), why = Refuse(source, here);
            if (why != null) { MessageBox.Show(owner, why, "Bring over", MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (Process.GetProcessesByName("larp").Length > 0) { MessageBox.Show(owner, "larp is running: close it first.", "Bring over", MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            string oldData = Path.Combine(source, "data"), oldCache = Path.Combine(source, "cache"), oldControls = Path.Combine(source, "controls.ini");
            long cacheSize = Size(oldCache);
            bool move = SameDrive(source, here);
            using (Form f = Dialog("Bring over from an older version", 520, 300))
            {
                Label from = Theme.Label("From " + source + "\nlarp-dilih " + Version(source), Theme.Small, Theme.Dim);
                from.AutoSize = false; from.SetBounds(16, 12, 488, 36);
                CheckBox data = Check("Settings and saves (data\\, " + Bytes(Size(oldData)) + ")", Directory.Exists(oldData), 56);
                CheckBox cache = Check(Directory.Exists(oldCache) ? "Shaders (cache\\, " + Bytes(cacheSize) + "): makes the first start fast. " + (move ? "Moved: same drive, instant." : "Copied: another drive.") : "Shaders: no cache\\ there (moved already, or never made)", Directory.Exists(oldCache), 84);
                bool own = ControlsDiffer(oldControls, Path.Combine(here, "controls.ini"));
                CheckBox controls = Check(own ? "Controls (controls.ini): keep your own controls" : File.Exists(oldControls) ? "Controls: the old controls.ini is the same as this one" : "Controls: no controls.ini there", own, 112);
                Label note = Theme.Label("Launcher settings are shared by every version. Old shaders are safe: a shader an update changed is made again, the rest are reused; delete cache\\ only to troubleshoot. Nothing in the old folder is deleted; what is replaced here is kept as <name>.before-carry-over-<date>.", Theme.Small, Theme.Dim);
                note.AutoSize = false; note.SetBounds(16, 148, 488, 72);
                Button go = Theme.Button("Bring over", true), cancel = Theme.Button("Cancel", false);
                go.SetBounds(316, 248, 104, 34);
                cancel.SetBounds(428, 249, 76, 32);
                go.Click += delegate { f.DialogResult = DialogResult.OK; f.Close(); };
                cancel.Click += delegate { f.Close(); };
                f.AcceptButton = go; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { from, data, cache, controls, note, go, cancel });
                if (f.ShowDialog(owner) != DialogResult.OK || !(data.Checked || cache.Checked || controls.Checked)) return;
                Run(owner, store, source, here, data.Checked, cache.Checked, controls.Checked, move, cacheSize, done);
            }
        }

        // Checked when there is something to bring; else faint and fixed (a disabled box's text is unreadable here).
        static CheckBox Check(string text, bool on, int y)
        {
            CheckBox c = new CheckBox();
            c.Text = text; c.Font = Theme.Body; c.ForeColor = on ? Theme.Text : Theme.Faint; c.BackColor = Theme.Back; c.UseMnemonic = false;
            c.FlatStyle = FlatStyle.Flat; c.FlatAppearance.BorderColor = Theme.BorderHot;
            c.Checked = on; c.AutoCheck = on;
            c.SetBounds(16, y, 488, 24);
            return c;
        }

        static Form Dialog(string title, int w, int h)
        {
            Form f = new ScaledForm();
            f.Text = title;
            f.FormBorderStyle = FormBorderStyle.FixedDialog;
            f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
            f.StartPosition = FormStartPosition.CenterParent;
            f.BackColor = Theme.Back;
            f.AutoScaleMode = AutoScaleMode.None;
            f.ClientSize = new Size(w, h);
            return f;
        }

        // A question with buttons of its own: the index of the one pressed (-1: closed).
        static int Choose(IWin32Window owner, string title, string text, params string[] buttons)
        {
            using (Form f = Dialog(title, 520, 150))
            {
                Label said = Theme.Label(text, Theme.Body, Theme.Text);
                said.AutoSize = false; said.SetBounds(16, 14, 488, 84);
                f.Controls.Add(said);
                int answer = -1, x = 504;
                for (int n = buttons.Length - 1; n >= 0; n--)
                {
                    Button b = Theme.Button(buttons[n], n == 0);
                    int w = Math.Max(84, TextRenderer.MeasureText(buttons[n], b.Font).Width * 96 / (int)Scaling.Dpi + 28);
                    x -= w;
                    b.SetBounds(x, 108, w, n == 0 ? 34 : 32);
                    x -= 8;
                    int at = n;
                    b.Click += delegate { answer = at; f.Close(); };
                    f.Controls.Add(b);
                    if (n == 0) f.AcceptButton = b;
                }
                f.ShowDialog(owner);
                return answer;
            }
        }

        // The carry-over off the window's thread, with a progress bar and Cancel; `done` gets what came over.
        static void Run(IWin32Window owner, Store store, string source, string here, bool data, bool cache, bool controls, bool move, long cacheSize, Action<string> done)
        {
            long total = 1 + (data ? Size(Path.Combine(source, "data")) : 0) + (controls ? Size(Path.Combine(source, "controls.ini")) : 0) + (cache && !move ? cacheSize : 0), copied = 0;
            bool stop = false;
            List<string> came = new List<string>(), kept = new List<string>();
            string error = null, topped = "";
            DateTime now = DateTime.Now;
            using (Form f = Dialog("Bringing over", 440, 112))
            {
                Label said = Theme.Label("Starting...", Theme.Small, Theme.Dim);
                said.AutoSize = false; said.SetBounds(16, 12, 408, 20);
                ProgressBar bar = new ProgressBar();
                bar.SetBounds(16, 38, 408, 16); bar.Maximum = 1000;
                Button cancel = Theme.Button("Cancel", false);
                cancel.SetBounds(348, 68, 76, 32);
                cancel.Click += delegate { stop = true; cancel.Enabled = false; said.Text = "Cancelling..."; };
                f.Controls.AddRange(new Control[] { said, bar, cancel });
                f.ControlBox = false;
                Action<string> step = text => f.BeginInvoke((MethodInvoker)delegate { if (!stop) said.Text = text; });
                f.Shown += delegate
                {
                    ThreadPool.QueueUserWorkItem(delegate
                    {
                        Action<long> add = n =>
                        {
                            long was = copied; copied += n;
                            if (copied * 1000 / total != was * 1000 / total)
                                f.BeginInvoke((MethodInvoker)delegate { bar.Value = (int)Math.Min(1000, copied * 1000 / total); });
                        };
                        Func<bool> cancelled = () => stop;
                        try
                        {
                            Action<string, string, bool, string> one = (name, what, moved, text) =>
                            {
                                if (stop) throw new OperationCanceledException();
                                step(text);
                                string b = Carry(Path.Combine(source, name), Path.Combine(here, name), moved, now, add, cancelled);
                                if (b != null) kept.Add(Path.GetFileName(b));
                                came.Add(what);
                            };
                            if (controls) one("controls.ini", "your controls", false, "Copying controls.ini...");
                            // An older version's controls.ini: brought up to 1.3's keymap (KeyBindings.TopUp).
                            if (controls && !Settings.KeymapTopUpOff(store)) topped = KeyBindings.TopUp(Path.Combine(here, "controls.ini"));
                            if (data)
                            {
                                one("data", "settings and saves", false, "Copying settings and saves (data\\)...");
                                // configure.cmd's game folder, for the package's own scripts.
                                if (File.Exists(Path.Combine(source, "game-dir.txt")) && !File.Exists(Path.Combine(here, "game-dir.txt")))
                                    File.Copy(Path.Combine(source, "game-dir.txt"), Path.Combine(here, "game-dir.txt"));
                            }
                            if (cache) one("cache", "shaders (" + Bytes(cacheSize) + (move ? ", moved)" : ", copied)"), move, move ? "Moving shaders (cache\\)..." : "Copying shaders (cache\\, " + Bytes(cacheSize) + ")...");
                        }
                        catch (OperationCanceledException) { error = "cancelled"; }
                        catch (Exception e) { error = e.Message; }
                        f.BeginInvoke((MethodInvoker)delegate { f.Close(); });
                    });
                };
                f.ShowDialog(owner);
            }
            Repoint(store, source, here, came.Contains("settings and saves"), came.Exists(c => c.StartsWith("shaders")));
            string report = came.Count == 0 ? "Nothing brought over" : "Brought over from " + Path.GetFileName(Full(source)) + ": " + string.Join(", ", came.ToArray());
            if (error == "cancelled") report += ". Cancelled: what was not finished stays in the old folder";
            else if (error != null) report += ". Stopped: " + error;
            if (kept.Count > 0) report += ". What was here is kept as " + string.Join(", ", kept.ToArray());
            if (topped.Length > 0) report += ". controls.ini brought up to 1.3's keymap: " + topped;
            done(report + ".");
        }
    }
}
