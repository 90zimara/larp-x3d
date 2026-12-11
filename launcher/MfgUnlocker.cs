// The MFG Unlocker button (owner 2026-12-07: "a button that downloads this latest version then renames it winmm.dll then
// place it in the correct folder"). Downloads the newest release of github.com/dashdogy/MFG-Unlocker (MIT; someone else's
// mod, nothing of it ships in the package), checks the zip and the DLL in it against the release's SHA256SUMS.txt, and
// writes the DLL as bin\mfg\winmm.dll, or over a winmm.dll already beside larp.exe (larp's mod loader,
// apps/larp/src/mods.rs, takes that one first).
using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Security.Cryptography;
using System.Threading;
using System.Windows.Forms;

namespace Larp
{
    static class MfgUnlocker
    {
        // GitHub sends latest/download/<name> to the newest release's file of that name.
        const string Latest = "https://github.com/dashdogy/MFG-Unlocker/releases/latest/download/";
        const string Dll = "MFGUnlocker.dll";
        const string ZipStart = "MFGUnlocker-";

        // SHA256SUMS.txt: "<sha256>  <name>" a line, for the zip (MFGUnlocker-v1.7.3.zip) and the DLL in it.
        // The zip's name goes into a URL, so only letters, digits, '.', '-' and '_' are taken.
        public static bool ParseSums(string text, out string zip, out string zipSha, out string dllSha)
        {
            zip = zipSha = dllSha = null;
            foreach (string raw in (text ?? "").Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length < 66 || !Hex(line.Substring(0, 64)) || line[64] != ' ') continue;
                string sha = line.Substring(0, 64).ToUpperInvariant();
                string name = line.Substring(64).Trim().TrimStart('*');
                if (name.Equals(Dll, StringComparison.OrdinalIgnoreCase)) dllSha = sha;
                else if (name.StartsWith(ZipStart, StringComparison.OrdinalIgnoreCase) && name.EndsWith(".zip", StringComparison.OrdinalIgnoreCase)
                    && name.Length > ZipStart.Length + 4 && Plain(name)) { zip = name; zipSha = sha; }
            }
            return zip != null && dllSha != null;
        }

        // Whether the MFG Unlocker is installed where larp.exe (`larpExe`; null: none) loads it from (apps/larp mods.rs:
        // winmm.dll beside larp.exe, bin\mfg\winmm.dll, mfg\winmm.dll beside bin, bin\mfg\MFGUnlocker.dll).
        public static bool Installed(string larpExe)
        {
            if (larpExe == null) return false;
            string bin = Path.GetDirectoryName(larpExe), root = Path.GetDirectoryName(bin);
            foreach (string p in new string[] { Path.Combine(bin, "winmm.dll"), Path.Combine(bin, @"mfg\winmm.dll"), Path.Combine(bin, @"mfg\" + Dll),
                root == null ? null : Path.Combine(root, @"mfg\winmm.dll") })
                if (p != null && File.Exists(p)) return true;
            return false;
        }

        // The MFG Unlocker is loaded at the next start, as the launcher can tell: its row on and its DLL installed.
        // larp.exe goes by what NVIDIA's driver then says (NGX); the launcher's notes go by this and the card's name.
        public static bool On(Store s)
        {
            return s.Get("mfg_unlocker", "off") == "on" && Installed(Settings.LarpExe());
        }

        // MFGUnlocker-v1.7.3.zip -> v1.7.3
        public static string Version(string zip) { return zip.Substring(ZipStart.Length, zip.Length - ZipStart.Length - 4); }

        internal static bool Hex(string s)
        {
            foreach (char c in s) if (!Uri.IsHexDigit(c)) return false;
            return true;
        }

        internal static bool Plain(string s)
        {
            foreach (char c in s) if (!(char.IsLetterOrDigit(c) && c < 128) && c != '.' && c != '-' && c != '_') return false;
            return true;
        }

        static string Sha(byte[] data)
        {
            using (SHA256 h = SHA256.Create()) return BitConverter.ToString(h.ComputeHash(data)).Replace("-", "");
        }

        // Downloads, checks and installs; the version installed. Throws with the reason on any failure (nothing is
        // replaced then: the DLL is written beside the old one and swapped in only once it checked out).
        static string Install(string larpExe)
        {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
            using (WebClient web = new WebClient())
            {
                web.Headers[HttpRequestHeader.UserAgent] = "larp-launcher";
                string zip, zipSha, dllSha;
                if (!ParseSums(web.DownloadString(Latest + "SHA256SUMS.txt"), out zip, out zipSha, out dllSha))
                    throw new InvalidDataException("the latest release's SHA256SUMS.txt doesn't list the zip and " + Dll + ".");
                byte[] zipBytes = web.DownloadData(Latest + zip);
                if (Sha(zipBytes) != zipSha) throw new InvalidDataException(zip + " doesn't match its checksum.");
                byte[] dll = null;
                using (ZipArchive a = new ZipArchive(new MemoryStream(zipBytes), ZipArchiveMode.Read))
                    foreach (ZipArchiveEntry e in a.Entries)
                        if (e.Name.Equals(Dll, StringComparison.OrdinalIgnoreCase))
                            using (Stream s = e.Open())
                            using (MemoryStream m = new MemoryStream())
                            {
                                s.CopyTo(m);
                                dll = m.ToArray();
                            }
                if (dll == null) throw new InvalidDataException(zip + " has no " + Dll + ".");
                if (Sha(dll) != dllSha) throw new InvalidDataException(Dll + " doesn't match its checksum.");
                // A winmm.dll beside larp.exe is loaded before bin\mfg\'s (mods.rs), so a hand-installed one there is the one updated.
                string bin = Path.GetDirectoryName(larpExe);
                string dir = File.Exists(Path.Combine(bin, "winmm.dll")) ? bin : Path.Combine(bin, "mfg");
                Directory.CreateDirectory(dir);
                string dest = Path.Combine(dir, "winmm.dll"), part = dest + ".download";
                File.WriteAllBytes(part, dll);
                if (File.Exists(dest)) File.Replace(part, dest, null); else File.Move(part, dest);
                string version = Version(zip);
                File.WriteAllText(Path.Combine(dir, "MFGUnlocker-version.txt"), version + "\r\n");
                return version;
            }
        }

        // The button: asks once, installs off the UI thread, then says what happened. installed(version) turns the row on.
        public static void Get(Form owner, Control button, Action<string> installed)
        {
            const string title = "MFG Unlocker";
            string larp = Settings.LarpExe();
            if (larp == null) { MessageBox.Show(owner, "larp.exe isn't beside the launcher.", title, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (Process.GetProcessesByName("larp").Length > 0) { MessageBox.Show(owner, "larp is running: close it first.", title, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (MessageBox.Show(owner, "Download the latest MFG Unlocker from github.com/dashdogy/MFG-Unlocker and install it as bin\\mfg\\winmm.dll?\n\n"
                    + "It is someone else's mod (MIT licence), not part of larp.", title, MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes)
                return;
            button.Enabled = false;
            owner.UseWaitCursor = true;
            ThreadPool.QueueUserWorkItem(delegate
            {
                string version = null, error = null;
                try { version = Install(larp); }
                catch (Exception ex) { error = ex.Message; }
                MethodInvoker finish = delegate
                {
                    owner.UseWaitCursor = false;
                    button.Enabled = true;
                    if (error != null)
                    {
                        MessageBox.Show(owner, "Couldn't install MFG Unlocker: " + error, title, MessageBoxButtons.OK, MessageBoxIcon.Warning);
                        return;
                    }
                    installed(version);
                    MessageBox.Show(owner, "MFG Unlocker " + version + " is installed and turned on. Taken at the next start.",
                        title, MessageBoxButtons.OK, MessageBoxIcon.Information);
                };
                // The launcher may have been closed meanwhile: nothing to tell then (an uncaught throw here would crash it).
                try { if (!owner.IsDisposed) owner.BeginInvoke(finish); }
                catch (InvalidOperationException) { }
            });
        }
    }
}
