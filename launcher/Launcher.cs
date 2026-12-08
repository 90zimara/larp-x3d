// The larp launcher: a window with Play and the settings, on pages picked in its sidebar. Play starts
// `larp.exe run "<game.exe>" --execute -- -skipToIIS` and writes larp's output to a log file. A setting the
// game's F10 menu also has is kept in the game's settings.ini, which both change (GameIni); the others are
// given as LARP_* variables (Settings.Options says which row goes where). The look and most of the code are DILIH's launcher's
// (DropItLikeItsHot, launcher\Launcher.cs; Ui.cs here); the settings are larp's own
// (crates\larp-game\src\settings.rs, crates\larp-core\src\config.rs and the variables the layer reads).
//
// larp.exe is looked for beside this program or in a bin folder beside it. With larp.exe in a folder
// named bin (the package's layout) the game runs in the folder above it, with cache\ and data\ there
// by default, as the package's own scripts do.
//
// Built by scripts\build-launcher.ps1 with the C# compiler of the .NET Framework that every
// Windows 10/11 has (C# 5: no newer syntax here).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

[assembly: AssemblyTitle("larp-dilih launcher")]
[assembly: AssemblyProduct("larp-dilih")]
[assembly: AssemblyDescription("Settings and start for larp")]
[assembly: AssemblyCopyright("GPL-3.0-or-later")]
[assembly: AssemblyVersion("1.2.4.2")]
[assembly: AssemblyFileVersion("1.2.4.2")]

namespace Larp
{
    static class Native
    {
        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint message, IntPtr wparam, IntPtr lparam);
    }

    // The main display's modes (EnumDisplaySettings), for the Resolution list.
    static class Display
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct DevMode
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
            public short SpecVersion, DriverVersion, Size, DriverExtra;
            public int Fields, PositionX, PositionY, Orientation, FixedOutput;
            public short Color, Duplex, YResolution, TTOption, Collate;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
            public short LogPixels;
            public int BitsPerPel, PelsWidth, PelsHeight, Flags, Frequency, IcmMethod, IcmIntent, MediaType, DitherType, Reserved1, Reserved2, PanningWidth, PanningHeight;
        }
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplaySettings(string device, int mode, ref DevMode m);

        // Every mode's size, "WxH", as Windows lists them (repeats included).
        public static List<string> Modes()
        {
            List<string> sizes = new List<string>();
            DevMode m = new DevMode();
            m.Size = (short)Marshal.SizeOf(typeof(DevMode));
            for (int n = 0; n < 1000 && EnumDisplaySettings(null, n, ref m); n++) sizes.Add(m.PelsWidth + "x" + m.PelsHeight);
            return sizes;
        }
    }

    // What the PC has, for the low-RAM / small-card warning and the Low-end preset.
    static class Machine
    {
        [StructLayout(LayoutKind.Sequential)]
        class MemoryStatus { public uint Length = 64, Load; public ulong Total, Avail, PageTotal, PageAvail, VirtualTotal, VirtualAvail, Extended; }
        [DllImport("kernel32.dll")] static extern bool GlobalMemoryStatusEx([In, Out] MemoryStatus m);

        // Installed RAM as Windows counts it, in GB (0: not told).
        public static double RamGB()
        {
            MemoryStatus m = new MemoryStatus();
            return GlobalMemoryStatusEx(m) ? m.Total / 1073741824.0 : 0;
        }

        // The card larp will run on: its name and GB of its own memory (null: none found). The driver registry key
        // lists disabled and no longer present cards too, so only the ones Windows reports present and working count
        // (a laptop with an Intel Arc and a docked RTX showed "RTX cards only" and was held on FSR, 1.2.4); an NVIDIA
        // RTX among them comes first, else the most memory. No present list (WMI failed): every key, as before.
        public static string Card(out double gb)
        {
            List<KeyValuePair<string, double>> keys = new List<KeyValuePair<string, double>>();
            try
            {
                using (Microsoft.Win32.RegistryKey cls = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
                    foreach (string sub in cls == null ? new string[0] : cls.GetSubKeyNames())
                    {
                        Microsoft.Win32.RegistryKey k;
                        try { k = cls.OpenSubKey(sub); } catch (System.Security.SecurityException) { continue; }
                        if (k == null) continue;
                        using (k)
                        {
                            object q = k.GetValue("HardwareInformation.qwMemorySize"), d = k.GetValue("HardwareInformation.MemorySize");
                            double bytes = q is long ? (long)q : d is int ? (uint)(int)d : d is byte[] && ((byte[])d).Length >= 4 ? BitConverter.ToUInt32((byte[])d, 0) : 0;
                            string desc = (k.GetValue("DriverDesc") ?? "").ToString();
                            if (desc.Length > 0) keys.Add(new KeyValuePair<string, double>(desc, bytes / 1073741824.0));
                        }
                    }
            }
            catch (Exception) { }
            return PickCard(keys, PresentCards(), out gb);
        }

        // The display adapters Windows reports present and working (WMI Win32_VideoController, error code 0); empty
        // when WMI cannot be asked.
        static List<string> PresentCards()
        {
            List<string> names = new List<string>();
            try
            {
                using (System.Management.ManagementObjectSearcher s = new System.Management.ManagementObjectSearcher("SELECT Name, ConfigManagerErrorCode FROM Win32_VideoController"))
                    foreach (System.Management.ManagementBaseObject o in s.Get())
                    {
                        object err = o["ConfigManagerErrorCode"];
                        if (err != null && Convert.ToInt32(err) != 0) continue;
                        string n = (o["Name"] ?? "").ToString().Trim();
                        if (n.Length > 0) names.Add(n);
                    }
            }
            catch (Exception) { }
            return names;
        }

        // Of the registry's cards (name, GB) the one larp runs on: only those in present (when present is not empty),
        // an NVIDIA RTX first, then the most memory.
        public static string PickCard(List<KeyValuePair<string, double>> keys, List<string> present, out double gb)
        {
            gb = 0;
            string name = null;
            bool rtx = false;
            foreach (KeyValuePair<string, double> k in keys)
            {
                if (present.Count > 0 && !present.Exists(p => string.Equals(p, k.Key.Trim(), StringComparison.OrdinalIgnoreCase))) continue;
                bool isRtx = k.Key.IndexOf("NVIDIA", StringComparison.OrdinalIgnoreCase) >= 0 && k.Key.IndexOf("RTX", StringComparison.OrdinalIgnoreCase) >= 0;
                if (name == null || isRtx && !rtx || isRtx == rtx && k.Value > gb) { name = k.Key; gb = k.Value; rtx = isRtx; }
            }
            return name;
        }

        // A plain warning when the PC has less than larp needs to run well ("" when it has enough). Measured on the
        // pans at Jason's house (feat/larp-lowend, 2026-12-05, 1440p DLSS Quality): larp's working set 15-17 GB (22 GB
        // committed), 9.2-9.5 GB of the card's own memory in use.
        public static string Warning()
        {
            double ram = RamGB(), vram;
            string card = Card(out vram);
            List<string> low = new List<string>();
            if (ram > 0 && ram < 20) low.Add(string.Format("{0:0} GB of RAM", ram));
            if (card != null && vram > 0 && vram < 10) low.Add(string.Format("a {0:0} GB card", vram));
            if (low.Count == 0) return "";
            return "This PC has " + string.Join(" and ", low.ToArray()) + ": less than larp needs to run smoothly. Low-end (on the Advanced page) sets lighter settings; close other programs (browsers too) while you play.";
        }
    }

    // Settings for this PC, set by themselves (DILIH's launcher, 3ad4fec76 and d8464af6e; its recommended-settings
    // rules, eca53c52e and 4caeda24b, for larp's lists): at the first start and whenever the card, the monitor, the
    // RAM or the processor changed. Only settings nobody chose are set: never set, or still the value set here
    // (kept in "auto_values"); what the player picked in the lists stays, also on new hardware. Never 4K.
    static class Recommended
    {
        // (list key, value) for this PC, and what it is: card, memory, threads, monitor.
        public static List<KeyValuePair<string, string>> For(out string pc)
        {
            double vram, ram = Machine.RamGB();
            string card = Machine.Card(out vram);
            int threads = Environment.ProcessorCount;
            pc = (card != null ? string.Format("{0} ({1:0} GB)", card, vram) : "no card found") + string.Format(", {0:0} GB RAM, {1} threads", Math.Ceiling(ram), threads);
            return For(card, vram, ram, threads, Screen.PrimaryScreen.Bounds.Height);
        }

        // The rules, for a card (null: none found) with `vram` GB, `ram` GB, `threads` and a monitor `height` lines tall.
        public static List<KeyValuePair<string, string>> For(string card, double vram, double ram, int threads, int height)
        {
            bool small = card != null && vram > 0 && vram < 10;
            List<KeyValuePair<string, string>> picks = new List<KeyValuePair<string, string>>();
            Action<string, string> pick = delegate(string k, string v) { picks.Add(new KeyValuePair<string, string>(k, v)); };
            // Under 10 GB of card memory: the Series S profile and 1080p, the lightest on memory (DILIH's rule);
            // a monitor under 1440 lines gets 1080p too. Otherwise larp's default, 1440p.
            if (small) pick("console", "series-s");
            pick("resolution", small || (height > 0 && height < 1440) ? "1920x1080" : "2560x1440");
            if (card != null)
            {
                pick("upscaler", card.IndexOf("RTX", StringComparison.OrdinalIgnoreCase) >= 0 ? "dlss" : "fsr");
                // Under 10 GB: Performance; 10 to 19 GB: Balanced; 20 GB and more: Quality.
                pick("upscaler_mode", small ? "performance" : vram >= 19.5 ? "quality" : "balanced");
            }
            if (small) pick("textures", "1 level down");
            // Frame generation only for a game that already renders a steady 30 (eca53c52e): off.
            pick("framegen", "off");
            // 60 needs the memory and the threads for it (DILIH: 30 GB of RAM and 12 threads); else a steady 30.
            pick("fps", ram >= 30 && threads >= 12 ? "60" : "30");
            return picks;
        }

        // What the settings depend on: when it changes (a new card, more RAM), they are set again.
        public static string Signature()
        {
            double vram;
            string card = Machine.Card(out vram);
            return string.Format("{0}|{1:0.#}|{2}|{3:0}|{4}", card, vram, Screen.PrimaryScreen.Bounds.Height, Math.Ceiling(Machine.RamGB()), Environment.ProcessorCount);
        }

        static Dictionary<string, string> AutoValues(Store store)
        {
            Dictionary<string, string> d = new Dictionary<string, string>();
            foreach (string part in store.Get("auto_values", "").Split(','))
            {
                int c = part.IndexOf(':');
                if (c > 0) d[part.Substring(0, c)] = part.Substring(c + 1);
            }
            return d;
        }

        // On a new PC (or the first start): sets the recommendations nobody chose; the status line's text, or null
        // when nothing changed.
        public static string ApplyIfNew(Store store)
        {
            string signature = Signature();
            if (store.Get("hw_signature", "") == signature) return null;
            store.Set("hw_signature", signature);
            string pc;
            List<KeyValuePair<string, string>> picks = For(out pc);
            Dictionary<string, string> auto = AutoValues(store);
            int set = 0, kept = 0;
            foreach (KeyValuePair<string, string> p in picks)
            {
                string was;
                bool free = !store.Has(p.Key) || (auto.TryGetValue(p.Key, out was) && was == store.Get(p.Key, ""));
                if (!free) { if (store.Get(p.Key, "") != p.Value) kept++; continue; }
                if (store.Get(p.Key, "") != p.Value) set++;
                store.Set(p.Key, p.Value);
                auto[p.Key] = p.Value;
            }
            List<string> parts = new List<string>();
            foreach (KeyValuePair<string, string> p in auto) parts.Add(p.Key + ":" + p.Value);
            parts.Sort(StringComparer.Ordinal);
            store.Set("auto_values", string.Join(",", parts.ToArray()));
            store.Save();
            if (set == 0) return null;
            return "Settings for this PC set (" + pc + ")" + (kept > 0 ? string.Format("; {0} of your own kept", kept) : "") + ".";
        }
    }


    // LARP_RT_POSITION_FETCH (crates/larp-gpu/src/posfetch.rs, shader_replace.rs), by larp's own rules.
    static class PosFetch
    {
        // The preview runtime in D3D12-sm610\ beside larp.exe, or where larp copies it from (LARP_SM610_SDK, else
        // %LOCALAPPDATA%\dilih\sm610-preview\...), and the 6.10 replacement shaders: the replacement folder's
        // name with -610 (LARP_SHADER_REPLACE, else shader-replace beside larp.exe or two folders up).
        // shortcut: variables given in Further switches are not looked at, only the launcher's own environment.
        public static bool Present(string larp)
        {
            if (larp == null) return false;
            string bin = Path.GetDirectoryName(larp);
            string sdk = Environment.GetEnvironmentVariable("LARP_SM610_SDK");
            string local = Environment.GetEnvironmentVariable("LOCALAPPDATA");
            if (string.IsNullOrEmpty(sdk) && !string.IsNullOrEmpty(local))
                sdk = Path.Combine(local, @"dilih\sm610-preview\agility\build\native\bin\x64");
            foreach (string dll in new string[] { "D3D12Core.dll", "d3d12SDKLayers.dll" })
                if (!File.Exists(Path.Combine(Path.Combine(bin, "D3D12-sm610"), dll))
                    && (string.IsNullOrEmpty(sdk) || !File.Exists(Path.Combine(sdk, dll))))
                    return false;
            string replace = Environment.GetEnvironmentVariable("LARP_SHADER_REPLACE");
            if (replace == "0" || replace == "off" || replace == "none") return false;
            if (string.IsNullOrEmpty(replace))
            {
                replace = Path.Combine(bin, "shader-replace");
                string up = Path.GetDirectoryName(bin);
                up = up == null ? null : Path.GetDirectoryName(up);
                if (!Directory.Exists(replace) && up != null) replace = Path.Combine(up, "shader-replace");
            }
            return Directory.Exists(replace.TrimEnd(Path.DirectorySeparatorChar, '/') + "-610");
        }

        // Windows Developer Mode, which the preview runtime needs (SetSDKVersion is refused without it).
        public static bool DeveloperMode()
        {
            try
            {
                using (Microsoft.Win32.RegistryKey k = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock"))
                {
                    object v = k == null ? null : k.GetValue("AllowDevelopmentWithoutDevLicense");
                    return v is int && (int)v == 1;
                }
            }
            catch (Exception) { return false; }
        }
    }

    // The game's settings.ini in its data folder: the file larp reads at every start and its F10 menu changes
    // (crates\larp-hle\src\settings\file.rs: `key = value` lines, `;` or `#` comments, [section] headers).
    // The launcher's rows with an Ini key are read from it and written to it, so a change made in the game
    // shows here and one made here can be changed again in the game.
    static class GameIni
    {
        // A line's key and value, or null if it is not a `key = value` line.
        static string[] Entry(string line)
        {
            string t = line.Trim();
            int eq = t.IndexOf('=');
            if (eq <= 0 || t[0] == ';' || t[0] == '#' || t[0] == '[') return null;
            string v = t.Substring(eq + 1);
            int c = v.IndexOfAny(new char[] { ';', '#' });
            return new string[] { t.Substring(0, eq).Trim(), (c < 0 ? v : v.Substring(0, c)).Trim() };
        }

        public static Dictionary<string, string> Read(string file)
        {
            Dictionary<string, string> d = new Dictionary<string, string>();
            try
            {
                foreach (string line in File.ReadAllLines(file))
                {
                    string[] e = Entry(line);
                    if (e != null) d[e[0]] = e[1];
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return d;
        }

        // Each of `set` in place of its key's last line (a key the file lacks: under [picture]); every other
        // line stays. Nothing is written when nothing changes.
        public static void Write(string file, Dictionary<string, string> set)
        {
            try
            {
                List<string> lines = File.Exists(file) ? new List<string>(File.ReadAllLines(file)) : new List<string>();
                bool changed = false;
                foreach (KeyValuePair<string, string> p in set)
                {
                    string key = p.Key;
                    int at = lines.FindLastIndex(l => { string[] e = Entry(l); return e != null && e[0] == key; });
                    if (at >= 0 && Entry(lines[at])[1] == p.Value) continue;
                    if (at >= 0) lines[at] = key + " = " + p.Value;
                    else
                    {
                        int head = lines.FindIndex(l => l.Trim() == "[picture]");
                        if (head < 0) { lines.Add("[picture]"); head = lines.Count - 1; }
                        lines.Insert(head + 1, key + " = " + p.Value);
                    }
                    changed = true;
                }
                if (!changed) return;
                Directory.CreateDirectory(Path.GetDirectoryName(file));
                File.WriteAllLines(file, lines.ToArray(), new UTF8Encoding(false));
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    // The controllers `larp pads` lists (SDL3's view, else XInput's and larp's own PlayStation reader), for
    // the Controls page's line and its entry in the sidebar. Its lines: `sdl <what>` or `sdl missing <why>`,
    // then `pad <type> <source> <name>` (crates\larp-hle\src\modules\gameinput\sdl.rs, list).
    static class Pads
    {
        public class Pad { public string Type, Source, Name; }

        // larp.exe's answer, or null when it did not give one within 5 s.
        public static string Ask(string larp)
        {
            try
            {
                ProcessStartInfo i = new ProcessStartInfo(larp, "pads");
                i.WorkingDirectory = Path.GetDirectoryName(larp);
                i.UseShellExecute = false; i.CreateNoWindow = true; i.RedirectStandardOutput = true;
                using (Process p = Process.Start(i))
                {
                    System.Threading.Tasks.Task<string> said = p.StandardOutput.ReadToEndAsync();
                    if (!p.WaitForExit(5000)) { try { p.Kill(); } catch (InvalidOperationException) { } return null; }
                    return said.Wait(1000) ? said.Result : null;
                }
            }
            catch (Exception) { return null; }
        }

        public static List<Pad> Parse(string said)
        {
            List<Pad> pads = new List<Pad>();
            foreach (string line in (said ?? "").Split('\n'))
            {
                string[] w = line.Trim().Split(new char[] { ' ' }, 4);
                if (w.Length == 4 && w[0] == "pad") pads.Add(new Pad { Type = w[1], Source = w[2], Name = w[3] });
            }
            return pads;
        }

        static string Kind(string type)
        {
            switch (type)
            {
                case "ps5": return "PlayStation 5";
                case "ps4": return "PlayStation 4";
                case "ps3": return "PlayStation 3";
                case "xbox360": case "xboxone": return "Xbox";
                case "switch": return "Nintendo Switch";
                default: return "controller";
            }
        }

        // The sidebar's word for the pad in front (the page's line lists them all): the PlayStation pad's own
        // name, else its kind; with no pad, the keyboard. Short: the entry has room for a word.
        public static string Summary(List<Pad> pads)
        {
            if (pads.Count == 0) return "Keyboard";
            Pad first = pads.Find(p => p.Type == "ps5") ?? pads.Find(p => p.Type == "ps4") ?? pads[0];
            string word = first.Type == "ps5" ? (first.Name.Contains("Edge") ? "DualSense Edge" : "DualSense") : first.Type == "ps4" ? "DualShock 4" : Kind(first.Type);
            return word;
        }

        // The Controls page's line: what is connected, and SDL3.dll when it is missing.
        public static string Status(List<Pad> pads, bool sdl)
        {
            List<string> each = new List<string>();
            foreach (Pad p in pads) each.Add(p.Name + " (" + Kind(p.Type) + (p.Source.EndsWith("bluetooth") ? ", Bluetooth" : "") + ")");
            string line = pads.Count == 0 ? "No controller connected: keyboard and mouse." : "Connected: " + string.Join(", ", each.ToArray()) + ".";
            if (DualSenseOnly(pads) != null) line += " Adaptive triggers and haptics are DualSense only.";
            return sdl ? line : line + " PlayStation controllers need SDL3.dll beside larp.exe.";
        }

        // Why the DualSense's rows (adaptive triggers, their strength, haptics) are greyed out: a DualShock 4
        // and no DualSense connected; null otherwise.
        public static string DualSenseOnly(List<Pad> pads)
        {
            return pads.Exists(p => p.Type == "ps4") && !pads.Exists(p => p.Type == "ps5") ? "DualSense only: a DualShock 4 has no adaptive triggers or haptics." : null;
        }
    }

    static class Settings
    {
        // Upscaler quality's names for an output size: the share, and the render size larp makes of it
        // (crates\larp-gpu\src\dlss.rs render_size: each side to the nearest 16 pixels, not above the output).
        public static string[] QualityNames(string resolution)
        {
            resolution = Resolved(resolution);
            string[] names = { "DLAA", "Ultra quality", "Quality", "Balanced", "Performance", "Ultra performance" };
            double[] scales = { 1, 0.77, 2.0 / 3, 0.58, 0.5, 1.0 / 3 };
            for (int n = 0; n < names.Length; n++)
            {
                List<string> sides = new List<string>();
                foreach (string side in resolution.Split('x'))
                    sides.Add((Math.Max(1, Math.Min((int)Math.Floor(int.Parse(side) * scales[n] / 16 + 0.5), int.Parse(side) / 16)) * 16).ToString());
                names[n] += string.Format(" {0:0}% · {1}", scales[n] * 100, string.Join("x", sides.ToArray()));
            }
            return names;
        }

        // "16:10", "21:9", "32:9" or "48:9" for a size not 16:9, null for 16:9.
        public static string Shape(string size)
        {
            string[] side = size.Split('x');
            double wide = double.Parse(side[0]) / double.Parse(side[1]);
            return Math.Abs(wide - 1.6) < 0.05 ? "16:10" : wide <= 16.0 / 9 + 0.01 ? null : wide > 4 ? "48:9" : wide > 3 ? "32:9" : "21:9";
        }

        // `text` ("WxH") as larp takes it (crates\larp-hle\src\settings\resolution.rs fit): narrower than 16:10
        // made 16:9 of its width, each side down to a multiple of 8, 1280x720 up to 8K's pixels and 16384 wide;
        // null if it is not such a size.
        public static string FitSize(string text)
        {
            string[] side = (text ?? "").ToLowerInvariant().Replace('*', 'x').Split('x');
            int w, h;
            if (side.Length != 2 || !int.TryParse(side[0].Trim(), out w) || !int.TryParse(side[1].Trim(), out h) || w <= 0 || h <= 0) return null;
            if ((long)w * 10 < (long)h * 16) h = w * 9 / 16;
            w -= w % 8; h -= h % 8;
            return w < 1280 || h < 720 || w > 16384 || (long)w * h > 7680L * 4320 ? null : w + "x" + h;
        }

        // The main display's size as larp's auto takes it (2560x1440 where it is not one).
        public static string Own()
        {
            return FitSize(Screen.PrimaryScreen.Bounds.Width + "x" + Screen.PrimaryScreen.Bounds.Height) ?? "2560x1440";
        }

        // A Resolution row's value as a size: auto is the main display's.
        public static string Resolved(string value)
        {
            return value == "auto" ? Own() : FitSize(value) ?? "2560x1440";
        }

        // `sizes` as larp takes them, each once, largest first.
        public static List<string> Listed(IEnumerable<string> sizes)
        {
            List<string> out_ = new List<string>();
            foreach (string v in sizes) { string f = FitSize(v); if (f != null && !out_.Contains(f)) out_.Add(f); }
            Func<string, long> pixels = v => long.Parse(v.Split('x')[0]) * long.Parse(v.Split('x')[1]);
            out_.Sort((a, b) => pixels(a) != pixels(b) ? pixels(b).CompareTo(pixels(a)) : int.Parse(b.Split('x')[0]).CompareTo(int.Parse(a.Split('x')[0])));
            return out_;
        }

        // A size typed in, for the Resolution row's Custom (null: cancelled).
        static string AskSize(string current)
        {
            using (Form f = new ScaledForm())
            {
                f.Text = "Custom resolution";
                f.FormBorderStyle = FormBorderStyle.FixedDialog;
                f.MaximizeBox = false; f.MinimizeBox = false; f.ShowInTaskbar = false;
                f.StartPosition = FormStartPosition.CenterParent;
                f.BackColor = Theme.Back;
                f.AutoScaleMode = AutoScaleMode.None;
                f.ClientSize = new Size(360, 132);
                Label said = Theme.Label("Width x height, for example 3440x1440. Odd sides are rounded down to a multiple of 8.", Theme.Small, Theme.Dim);
                said.SetBounds(16, 12, 328, 34);
                said.AutoSize = false;
                FieldBox field = new FieldBox(false);
                field.SetBounds(16, 50, 328, 28);
                field.Box.Text = current;
                Button ok = Theme.Button("OK", true), cancel = Theme.Button("Cancel", false);
                ok.SetBounds(172, 90, 84, 32);
                cancel.SetBounds(260, 90, 84, 32);
                string got = null;
                ok.Click += delegate
                {
                    got = FitSize(field.Box.Text);
                    if (got != null) { f.DialogResult = DialogResult.OK; f.Close(); }
                    else said.Text = "Not a size larp takes: 1280x720 up to 7680x4320 (8K's pixels).";
                };
                cancel.Click += delegate { f.Close(); };
                f.AcceptButton = ok; f.CancelButton = cancel;
                f.Controls.AddRange(new Control[] { said, field, ok, cancel });
                return f.ShowDialog() == DialogResult.OK ? got : null;
            }
        }

        // Every row. A new one is one entry here: its group says where it is shown, Ini or Env where larp
        // reads it (launcher\tests check both against larp's source). Two values make segments, more a list,
        // unless Kind says otherwise; Notes are a line about each value in the open list, Tags a word beside it.
        public static Opt[] Options()
        {
            List<string> screens = new List<string>(), screenNames = new List<string>();
            Screen[] all = Screen.AllScreens;
            for (int n = 0; n < all.Length; n++)
            {
                Rectangle b = all[n].Bounds;
                screens.Add(all[n].DeviceName);
                screenNames.Add(string.Format("{0}: {1}x{2} at {3},{4}{5}", n + 1, b.Width, b.Height, b.X, b.Y, all[n].Primary ? " (main)" : ""));
            }
            // Auto (the main display's size), larp's sizes (16:9, 16:10, 21:9, 32:9, 5K and 8K), the main display's
            // own modes and every monitor's size, largest first, then Custom (a size typed in).
            string own = Own();
            List<string> known = new List<string>(new string[] { "7680x4320", "7680x2160", "5120x2880", "5120x2160", "3840x2400", "3840x2160", "5120x1440", "3840x1600", "3440x1440",
                "2560x1600", "3840x1080", "2560x1440", "2560x1080", "1920x1200", "1920x1080", "1664x936", "1280x720" });
            known.AddRange(Display.Modes());
            foreach (Screen screen in all) known.Add(screen.Bounds.Width + "x" + screen.Bounds.Height);
            List<string> sizes = Listed(known);
            sizes.Insert(0, "auto");
            sizes.Add("custom");
            List<string> sizeNames = sizes.ConvertAll(v => v == "auto" ? "Auto (this display, " + own + ")" : v == "custom" ? "Custom size..." : v);
            const string f10 = " Also in the game's F10 menu: a change made there shows here.";
            List<Opt> list = new List<Opt>();

            // ---- the rows, each on its page (Group). This order is the order of settings.ini's lines: keep it ----
            Opt resolution = new Opt(Group.Display, "resolution", "Resolution", "2560x1440", sizes.ToArray(), sizeNames.ToArray(),
                "The game's output size: its window and everything sized from it. Auto is the main display's size. Any size from 1280x720 to 8K works (Custom: type one); odd sides are rounded down to a multiple of 8, and a 4:3 or 5:4 size is shown as 16:9 with bars. The game takes it at its start: a change (here or in F10) is used at the next Play. A 21:9 or 32:9 size is for an ultrawide monitor with Borderless fullscreen; the HUD stays a centered 16:9 (the HUD rows below move the radar). Above 4K the game renders at most 4K's pixels and the upscaler fills the rest." + f10)
                { Ini = "resolution", Takes = v => v != null && FitSize(v) == v, Custom = AskSize,
                  Tags = sizes.ConvertAll(v => v == "auto" || v == "custom" ? null : v != own ? Shape(v) : Shape(v) == null ? "this display" : Shape(v) + ", this display").ToArray() };
            resolution.NamesFor = s => { string[] n = (string[])sizeNames.ToArray(); if (Array.IndexOf(sizes.ToArray(), resolution.Of(s)) < 0) n[n.Length - 1] = "Custom: " + resolution.Of(s); return n; };
            list.Add(resolution);
            list.Add(new Opt(Group.Display, "window", "Display mode", "borderless",
                new string[] { "borderless", "window" },
                new string[] { "Borderless fullscreen", "Windowed" },
                "Borderless fullscreen: about 3 seconds after the game's window appears the launcher gives it Alt+Enter, which makes it a borderless window over its display. Alt+Enter in the game switches back and forth at any time. larp has no exclusive fullscreen."));
            // Only with a second display: once the game's window appears, it is moved there.
            if (all.Length > 1)
                list.Add(new Opt(Group.Display, "display", "Display", Screen.PrimaryScreen.DeviceName, screens.ToArray(), screenNames.ToArray(),
                    "The monitor or TV the game is shown on. Once the game's window appears, it is moved there. Choose a resolution of that display's size for a sharp picture (1920x1080 for a 1080p TV)."));
            list.Add(new Opt(Group.Display, "hdr", "HDR", "off",
                new string[] { "off", "on" },
                new string[] { "Off (SDR)", "HDR10" },
                "HDR10 output: with Windows' HDR on for the display, the game renders HDR and larp shows it in HDR10 at the display's own brightness; with Windows' HDR off it stays SDR. The HUD's white: HDR_PAPER_WHITE (80 to 500 nits, 150) in Further switches; the peak: HDR_MAX_NITS.") { Env = "LARP_HDR", Sets = new string[] { null, "1" } });
            list.Add(new Opt(Group.Upscaling, "upscaler", "Upscaler", "dlss",
                new string[] { "dlss", "fsr", "dittosr", "off" },
                new string[] { "NVIDIA DLSS", "AMD FSR", "DittoSR", "Off" },
                "What upscales the picture: NVIDIA DLSS (RTX cards), AMD FSR (FSR 4 on the AMD cards that have it, else 3.1), or the game's own, which renders at two thirds of the output size. On GTX, AMD and Intel cards DLSS gives FSR. Ray Reconstruction is the row below." + f10)
                { Ini = "upscaler", Notes = new string[] { "RTX cards.", "Any card. FSR 4 on the AMD cards that have it, else 3.1.", "Not shipped with larp: its dittosr folder beside larp.exe.", "The game's own upscaling, from two thirds of the size." } });
            // Owner 2026-12-06: Ray Reconstruction a row of its own under DLSS, with its model. settings.ini keeps
            // one key for both (upscaler = dlss-rr): Pull and Push turn it into these two rows and back.
            list.Add(new Opt(Group.Upscaling, "rr", "Ray Reconstruction", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "With NVIDIA DLSS only: DLSS Ray Reconstruction denoises the ray tracing as it upscales, for cleaner reflections, shadows and bounce light, at about 2 ms more card time a frame (RTX 5080). Its render size is the Upscaler quality row's. With another upscaler, or on an AMD or Intel card, it does nothing." + f10)
                { Notes = new string[] { "Plain DLSS.", "Cleaner ray tracing, a little slower. RTX cards." } });
            list.Add(new Opt(Group.Upscaling, "rr_model", "RR model", "default",
                new string[] { "default", "d", "e", "f" },
                new string[] { "Default", "D", "E", "F" },
                "Which of NVIDIA's Ray Reconstruction models runs, when Ray Reconstruction is on. Default lets the driver choose. D, E and F are NVIDIA's other models, not yet compared in larp: try one if fire, smoke or water looks smeared.")
                { Env = "LARP_DLSS_RR_PRESET", Sets = new string[] { null, "d", "e", "f" },
                  Notes = new string[] { "The driver's choice.", "NVIDIA's model D.", "NVIDIA's model E.", "NVIDIA's model F." } });
            list.Add(new Opt(Group.Upscaling, "upscaler_mode", "Upscaler quality", "performance",
                new string[] { "dlaa", "ultra quality", "quality", "balanced", "performance", "ultra performance" }, QualityNames("2560x1440"),
                "The render size while DLSS or FSR upscales, each side as a part of the output's (shown for the Resolution chosen). A smaller scene is less work for the card; where the processor is the limit it changes nothing." + f10)
                { Ini = "upscaler_mode", NamesFor = s => QualityNames(resolution.Of(s)),
                  Notes = new string[] { "The full size, anti-aliasing only: sharpest, heaviest.", "Between DLAA and Quality.", "Sharper, more work for the card.", "Between Quality and Performance.", "Less work for the card.", "The softest picture, the least work." } });
            list.Add(new Opt(Group.FrameGen, "framegen", "Frame generation", "off",
                new string[] { "off", "2x", "3x", "4x" },
                new string[] { "Off", "2x", "3x", "4x" },
                "Pictures generated between the game's frames: smoother, not more responsive. Needs DLSS or FSR upscaling. DLSS frame generation is larp's own through the driver (no Streamline needed): 2x on RTX 40 and 50 cards, 3x and 4x on RTX 50; a larger request than the card can do gives what it can. FSR makes 2x on any card. The generator and its backend are below." + f10)
                { Ini = "frame_generation", Kind = Kind.Segments, Tags = new string[] { null, null, "RTX 50", "RTX 50" } });
            list.Add(new Opt(Group.FrameGen, "fps", "Frame rate cap", "60",
                new string[] { "30", "40", "60" },
                new string[] { "30 fps", "40 fps", "60 fps" },
                "The frames a second the game aims for: its frame interval and the least step of its game clock." + f10)
                { Ini = "frame_rate", Kind = Kind.Segments });
            list.Add(new Opt(Group.Picture, "raytracing", "Ray tracing", "auto",
                new string[] { "auto", "ultra", "high", "medium", "low", "custom" },
                new string[] { "Auto", "Ultra", "High", "Medium", "Low", "Custom (set in F10)" },
                "The game's ray-traced shadows: the sun's, the lamps' and those of moving things and distant lights, and the detail of the structures the rays are traced through. Soft shadows are a separate setting (in the F10 menu), Low by default." + f10)
                {
                    Inis = new string[] { "rt_directional_shadows", "rt_local_shadows", "bvh_quality", "rt_dynamic_shadows", "rt_lod_light_shadows" },
                    Presets = new string[][] {
                        new string[] { "default", "default", "default", "default", "default" },
                        new string[] { "ultra", "ultra", "ultra", "on", "on" },
                        new string[] { "high", "high", "high", "on", "on" },
                        new string[] { "medium", "medium", "medium", "default", "default" },
                        // The sun stays Medium (its Low gave blocky tiles); lamp shadows Low drew clean with the 1.2.3 shadow fixes (N12-sb-lo).
                        new string[] { "medium", "low", "low", "default", "off" },
                        null },
                    Notes = new string[] { "The game's own for the console chosen, with structures and soft shadows at Low and sun shadows Medium at least.", "Slowest: the most detailed sun and lamp shadows.", "More detailed shadows than Medium, more work for the card.", "What larp is tested with.",
                        "Fastest: less detailed lamp shadows and structures, no distant-light shadows; the sun's stay Medium (its Low gives blocky tiles).", "A mix chosen in the F10 menu: Play leaves it as it is." }
                });
            list.Add(new Opt(Group.Game, "console", "Console", "series-x",
                new string[] { "series-x", "series-s" },
                new string[] { "Xbox Series X", "Xbox Series S (lighter)" },
                "The console the game is told it runs on. Series S sets the game's lighter settings and a smaller budget for streamed textures."));

            list.Add(new Opt(Group.Game, "first_person", "First person", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "The view from the character's eyes, on foot and driving (game build 1.0.2.1). F7 in the game switches it at any time." + f10) { Ini = "first_person" });

            // ---- Picture, with the sharpening rows on Upscaling ----
            list.Add(new Opt(Group.Picture, "vignette", "Vignette", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "The game's darkening toward the screen's edges. Nothing else in the picture changes.") { Env = "LARP_NO_VIGNETTE", Sets = new string[] { "1", null } });
            // The game's own effects: Off leaves one out (LARP_NO_...=1).
            string[] effects = {
                "gradient", "Screen gradient", "LARP_NO_SCREEN_GRADIENT", "The game's dark screen edges: the colour gradients down and across the screen that darken the top, bottom and sides, most at night.",
                "overlay", "Screen overlay", "LARP_NO_SCREEN_OVERLAY", "The full-screen texture the game blends over the picture.",
                "flare", "Lens flare", "LARP_NO_LENS_FLARE", "The game's lens flares: the ghosts and halos of bright light and the star streaks of bright points.",
                "dof", "Depth of field", "LARP_NO_DOF", "The blur of what is nearer or farther than the focus. Off: everything in focus." };
            for (int n = 0; n < effects.Length; n += 4)
            {
                // #203: Off gave some players blocks in the sky around the sun; held On (larp ignores the switch too).
                bool held = effects[n] == "gradient";
                list.Add(new Opt(Group.Picture, effects[n], effects[n + 1], "on",
                    held ? new string[] { "on" } : new string[] { "off", "on" },
                    held ? new string[] { "On (held: #203)" } : new string[] { "Off", "On" }, effects[n + 3])
                    { Env = effects[n + 2], Sets = held ? new string[] { null } : new string[] { "1", null },
                      Disabled = held ? "Held On for now: Off broke the sky around the sun for some players (#203)." : null });
            }
            list.Add(new Opt(Group.Upscaling, "sharpening", "Sharpening", "off",
                new string[] { "off", "0.1", "0.2", "0.3", "0.4", "0.5", "0.6", "0.7", "0.8", "0.9", "1" },
                new string[] { "Off", "0.1", "0.2", "0.3 (light)", "0.4", "0.5 (medium)", "0.6", "0.7", "0.8 (strong)", "0.9", "1.0" },
                "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's or AMD CAS's under DLSS (DLSS sharpener, below), none with the game's own upscaler." + f10) { Ini = "upscaler_sharpening", Kind = Kind.Slider });
            list.Add(new Opt(Group.Upscaling, "lumasharpen", "Luma sharpen", "0",
                new string[] { "0", "0.2", "0.4", "0.65", "0.8", "1.0" },
                new string[] { "Off", "0.2", "0.4 (light)", "0.65 (medium)", "0.8", "1.0 (strong)" },
                "Sharpening of the finished picture's brightness after the game's colour grading, before the HUD. Works with any upscaler.") { Env = "LARP_LUMASHARPEN", Kind = Kind.Slider });
            list.Add(new Opt(Group.Picture, "vibrance", "Vibrance", "0",
                new string[] { "-0.3", "-0.15", "0", "0.15", "0.3", "0.5" },
                new string[] { "-0.3 (less colour)", "-0.15", "Off", "0.15 (light)", "0.3 (medium)", "0.5 (strong)" },
                "More colour in dull colours than in vivid ones, after the game's colour grading, before the HUD. Greys stay grey. Left of Off: less colour.") { Env = "LARP_VIBRANCE", Kind = Kind.Slider });
            list.Add(new Opt(Group.Picture, "exposure", "Exposure", "0.0",
                new string[] { "-2.0", "-1.5", "-1.0", "-0.75", "-0.5", "-0.25", "0.0", "+0.25", "+0.5", "+0.75", "+1.0", "+1.5", "+2.0" },
                new string[] { "-2.0 EV", "-1.5 EV", "-1.0 EV", "-0.75 EV", "-0.5 EV", "-0.25 EV", "Off", "+0.25 EV", "+0.5 EV", "+0.75 EV", "+1.0 EV", "+1.5 EV", "+2.0 EV" },
                "The finished picture's brightness, in EV: left darker, right brighter." + f10) { Ini = "exposure", Kind = Kind.Slider });
            list.Add(new Opt(Group.Picture, "textures", "Texture detail", "full",
                new string[] { "full", "1 level down", "2 levels down" },
                new string[] { "Full", "1 level down", "2 levels down" },
                "Streamed textures one or two levels coarser than the game asks for: for a card whose memory fills. Each level down takes about three quarters off the nearest textures' memory." + f10)
                { Ini = "texture_detail", Kind = Kind.Segments });

            // ---- the HUD and the performance panel (Display), Game, Controls, Frame generation, Upscaling and Advanced ----
            list.Add(new Opt(Group.Display, "hud_placement", "HUD placement", "centered",
                new string[] { "centered", "screen edges" },
                new string[] { "Centered", "Radar at the screen's edge" },
                "With a 21:9 or 32:9 resolution: the radar stays with the rest of the HUD in the centered 16:9, or goes to the screen's left edge. Nothing changes at a 16:9 resolution." + f10) { Ini = "hud_placement" });
            list.Add(new Opt(Group.Display, "hud_scale", "HUD scale", "100%",
                new string[] { "50%", "75%", "100%", "125%", "150%" },
                new string[] { "50%", "75%", "100%", "125%", "150%" },
                "With a 21:9 or 32:9 resolution: the radar's size, anchored at the bottom left. Nothing changes at a 16:9 resolution." + f10) { Ini = "hud_scale", Kind = Kind.Segments });
            list.Add(new Opt(Group.Display, "perf_position", "Performance panel", "top left",
                new string[] { "top left", "top centre", "top right", "bottom left", "bottom centre", "bottom right" },
                new string[] { "Top left", "Top centre", "Top right", "Bottom left", "Bottom centre", "Bottom right" },
                "Where the performance panel (F1 or F9 in the game) sits on the picture. Its layout and background are in the F10 menu's Performance overlay page." + f10) { Ini = "perf_position" });
            list.Add(new Opt(Group.Display, "perf_size", "Panel size", "100%",
                new string[] { "75%", "100%", "125%", "150%", "175%", "200%" },
                new string[] { "75%", "100%", "125%", "150%", "175%", "200%" },
                "The performance panel's size; its text is drawn at that size, sharp at every one." + f10) { Ini = "perf_size", Kind = Kind.Segments });
            list.Add(new Opt(Group.Game, "intro", "Intro", "skip",
                new string[] { "skip", "play" },
                new string[] { "Skip, straight to the menu", "Play" },
                "Skip: the game starts with -skipToIIS, past the intro. Play: without it, so the game's own intro plays first."));
            list.Add(new Opt(Group.Game, "movies", "Movies", "play",
                new string[] { "play", "1", "all" },
                new string[] { "Play", "Skip logos and intros", "Skip all" },
                "The game's Bink movies: those that play once (logos, intros) can be skipped, or all of them, the looping menu backgrounds too.")
                { Env = "LARP_SKIP_BINK", Sets = new string[] { null, "1", "all" }, Notes = new string[] { "As the game plays them.", "The movies that play once.", "The menu backgrounds too: they stay dark." } });
            list.Add(new Opt(Group.Controls, "prompts", "Button prompts", "auto",
                new string[] { "auto", "xbox", "playstation", "keys" },
                new string[] { "Automatic", "Xbox", "PlayStation", "Keyboard key caps" },
                "The button pictures in the game's prompts, set at the start.")
                { Env = "LARP_PROMPTS", Sets = new string[] { null, "xbox", "playstation", "keys" },
                  Notes = new string[] { "PlayStation with a DualSense or DS4, else Xbox.", null, null, "The keys and mouse buttons controls.ini binds." } });
            list.Add(new Opt(Group.Controls, "pad_rumble", "Rumble", "on",
                new string[] { "on", "off" },
                new string[] { "On", "Off" },
                "The controller's vibration motors, a DualSense's and DualShock 4's too. They stop while the game is not the window in front." + f10) { Ini = "pad_rumble" });
            list.Add(new Opt(Group.Controls, "ds_triggers", "Adaptive triggers", "default",
                new string[] { "default", "on", "off" },
                new string[] { "Automatic", "On", "Off" },
                "A DualSense's triggers push back as on the PlayStation: weapons, the R2 notch when driving, trigger rumble. Released when the game loses focus or ends." + f10)
                { Ini = "ds_triggers", Notes = new string[] { "On when a DualSense is connected at the start.", null, null } });
            list.Add(new Opt(Group.Controls, "ds_trigger_strength", "Trigger strength", "100%",
                new string[] { "100%", "75%", "50%", "25%" },
                new string[] { "Full", "75%", "50%", "25%" },
                "How hard a DualSense's adaptive triggers push back: the game's own strength, or less. Every effect stays, only weaker." + f10) { Ini = "ds_trigger_strength", Kind = Kind.Segments });
            list.Add(new Opt(Group.Controls, "ds_haptics", "Haptics", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "A DualSense connected by USB plays the PlayStation version's haptic effects on its actuators (through the controller's audio device; Bluetooth has none). New in 1.2.4, so off by default." + f10) { Ini = "ds_haptics" });
            list.Add(new Opt(Group.Controls, "ds_lightbar", "Light bar", "default",
                new string[] { "default", "red", "amber", "white", "off" },
                new string[] { "Game colours", "Red", "Amber", "White", "Off" },
                "The light bar of a DualSense or DualShock 4: the game's colours (the PlayStation version's magenta, police red and blue), a fixed colour, or off (left as the pad has it)." + f10)
                { Ini = "ds_lightbar", Notes = new string[] { "Magenta, and the colours the game sets.", null, null, null, null } });
            list.Add(new Opt(Group.Keyboard, "native_input", "Keys reach", "pad",
                new string[] { "pad", "native" },
                new string[] { "A stand-in pad", "The game (experimental)" },
                "How keys and mouse buttons reach the game. A stand-in pad: they press a controller's buttons as controls.ini binds them (the tested way); that pad is laid out for the game's Classic control scheme, so set the game's control scheme to Classic (Settings > Controls > Control scheme): larp cannot read or set it. The game: the game's own controls read the keys, as on a PC (Night6767's native-truekeys; larp makes its bindings from controls.ini, and what it cannot bind natively stays on the stand-in pad). Experimental: not yet tried in this build; switch back if a key stops working.")
                { Env = "LARP_NATIVE_INPUT", Sets = new string[] { null, "1" } });
            list.Add(new Opt(Group.Keyboard, "mouse_mode", "Mouse look", "direct",
                new string[] { "direct", "stick" },
                new string[] { "1:1 camera", "Right stick" },
                "The mouse turns the camera 1:1 like a PC game (raw input: no Windows acceleration, no dead zone, no smoothing; menus, the map and the weapon wheel keep the stick, as does holding Alt), or it moves the right stick everywhere as before 1.2. controls.ini's mouse_mode wins.")
                { Env = "LARP_MOUSE_MODE", Sets = new string[] { null, "stick" } });
            list.Add(new Opt(Group.Keyboard, "mouse_sens", "Look sensitivity", "default",
                new string[] { "0.1", "0.25", "0.5", "0.75", "default", "1.25", "1.5", "2", "3" },
                new string[] { "0.1", "0.25", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0" },
                "How far the camera turns for a mouse movement: 1.0 is 0.086 degrees a mouse count; 0.1 or 0.25 for a mouse of very high DPI. The F10 menu's Controller page changes it in the game, at once. At 1.0 controls.ini's sensitivity is used." + f10)
                { Ini = "mouse_sensitivity", Kind = Kind.Slider });
            list.Add(new Opt(Group.Keyboard, "aim_sens", "Aiming sensitivity", "default",
                new string[] { "0.1", "0.25", "0.5", "0.75", "default", "1.25", "1.5", "2", "3" },
                new string[] { "0.1", "0.25", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0" },
                "The look sensitivity times this while aiming on foot (the right mouse button held); a scope's zoom slows it further, as the game does. At 1.0 controls.ini's aim_sensitivity is used." + f10)
                { Ini = "aim_sensitivity", Kind = Kind.Slider });
            list.Add(new Opt(Group.Keyboard, "vehicle_sens", "Vehicle sensitivity", "default",
                new string[] { "0.1", "0.25", "0.5", "0.75", "default", "1.25", "1.5", "2", "3" },
                new string[] { "0.1", "0.25", "0.5", "0.75", "1.0", "1.25", "1.5", "2.0", "3.0" },
                "The look sensitivity times this in a car, on a motorbike, a boat or a bicycle. Aircraft have their own in the F10 menu. At 1.0 controls.ini's vehicle_sensitivity is used." + f10)
                { Ini = "vehicle_sensitivity", Kind = Kind.Slider });
            list.Add(new Opt(Group.Keyboard, "mouse_invert", "Invert mouse Y", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "On: moving the mouse up looks down. This row wins over controls.ini's invert_y.")
                { Env = "LARP_MOUSE_INVERT_Y", Sets = new string[] { null, "1" } });
            list.Add(new Opt(Group.Keyboard, "melee_on_mouse1", "Left click on foot", "separate",
                new string[] { "with_shoot", "separate" },
                new string[] { "Shoot and melee", "Shoot only (melee on V)" },
                "Shoot only (the default): the left mouse button shoots and melee is V (F if controls.ini gives melee no other key). Shoot and melee: one left click does both, as the built-in keymap is written. Shoot and melee here wins over controls.ini's melee_on_mouse1; at Shoot only controls.ini's is used.")
                { Env = "LARP_MELEE_ON_MOUSE1", Sets = new string[] { "with_shoot", null } });
            list.Add(new Opt(Group.Keyboard, "vehicle_auto_center", "Vehicle camera", "auto",
                new string[] { "auto", "off", "on" },
                new string[] { "Centre after 1.5 s", "Stay where turned", "The game's" },
                "In a vehicle with the 1:1 mouse: the camera stays where the mouse turned it and centres behind the vehicle once the mouse is still 1.5 s, stays there, or centres as the game does with a pad. controls.ini's vehicle_auto_center wins.")
                { Env = "LARP_VEHICLE_AUTO_CENTER", Sets = new string[] { null, "off", "on" } });
            list.Add(new Opt(Group.Advanced, "vram_limit", "Video memory limit", "off",
                new string[] { "off", "90%", "80%", "70%", "60%", "50%" },
                new string[] { "Off", "90% of the card", "80% of the card", "70% of the card", "60% of the card", "50% of the card" },
                "Keeps larp under a share of the card's own memory (its kept textures and pools), leaving room for OBS, a browser or a second program. Off: the budget Windows gives. The game's settings.ini keeps it, so the F10 menu shows and changes the same.") { Ini = "vram_limit" });
            list.Add(new Opt(Group.FrameGen, "framegen_by", "Frame generator", "default",
                new string[] { "default", "dlss", "fsr", "mvfg", "ditto", "skodar" },
                new string[] { "Automatic", "NVIDIA DLSS", "AMD FSR", "MVFG", "Ditto", "Skodar" },
                "What generates the pictures of Frame generation. Either works with either upscaler; DLSS or Skodar on a card without DLSS frame generation (RTX 20/30, GTX, AMD, Intel) gives FSR's." + f10)
                { Ini = "frame_generator", Notes = new string[] { "RTX 40/50: Skodar (DLSS frame generation through the Streamline files the package ships); other cards: FSR.", "RTX 40 and 50 cards; 3x and 4x on RTX 50.", "Any card; 2x only.", "larp's own, from the game's motion vectors: any card, up to 4x.", null, "DLSS frame generation through NVIDIA Streamline, which shows and paces the frames. RTX 40 and 50 cards; Streamline's files in the streamline folder. Taken at the next start." } });
            list.Add(new Opt(Group.FrameGen, "fg_backend", "Frame gen. backend", "native",
                new string[] { "native", "streamline" },
                new string[] { "Native", "NVIDIA Streamline" },
                "How DLSS frame generation runs. Native: larp's own through the driver, shown and paced by larp. NVIDIA Streamline: through the Streamline SDK (the Streamline folder under Folders, or a streamline folder beside larp.exe).") { Env = "LARP_FG_BACKEND", Sets = new string[] { null, "streamline" } });
            list.Add(new Opt(Group.FrameGen, "mfg_unlocker", "MFG Unlocker", "off",
                new string[] { "off", "on" },
                new string[] { "Off", "On" },
                "Loads the MFG Unlocker mod (the MFG Unlocker button below gets it, or put its winmm.dll in bin\\mfg\\ or beside larp.exe; not part of larp): it unlocks DLSS frame generation on cards NVIDIA doesn't enable it for. Off leaves a winmm.dll beside larp.exe unloaded.") { Env = "LARP_MFG_UNLOCKER", Sets = new string[] { "0", "1" } });
            list.Add(new Opt(Group.Upscaling, "sharpen_mode", "DLSS sharpener", "nis",
                new string[] { "nis", "cas" },
                new string[] { "NVIDIA Image Scaling", "AMD FidelityFX CAS" },
                "Which sharpener runs on DLSS's picture at the Sharpening row's strength. FSR always uses its own.") { Env = "LARP_SHARPEN_MODE" });
            list.Add(new Opt(Group.Advanced, "priority", "Process priority", "normal",
                new string[] { "normal", "above", "high" },
                new string[] { "Normal", "Above normal", "High" },
                "The priority Windows gives larp's process. Higher can steady frame times when other programs are busy.") { Kind = Kind.Segments });
            list.Add(new Opt(Group.Advanced, "precompile", "Prepare shaders", "auto",
                new string[] { "auto", "on", "off" },
                new string[] { "Before Play, when needed", "Before every Play (full check)", "Skip" },
                "Before the game starts, with the game closed and on every core, larp translates the game's shaders and makes its pipelines, with a progress bar here; then the game starts. When needed: after a first install, a larp, game or driver update, other settings, or new pipelines the last session used; otherwise Play starts at once. A run cut short goes on where it stopped. Skip: the game makes what is missing itself, with stutter. The F10 menu's Display page has it too.") { Ini = "prepare_shaders" });
            list.Add(new Opt(Group.Advanced, "log", "Log", "info",
                new string[] { "info", "warn" },
                new string[] { "Full (for bug reports)", "Warnings only" },
                "What a run writes to its log file. The last 8 logs are kept.") { Env = "LARP_LOG", Sets = new string[] { null, "warn" } });
            // Only where larp would find the preview runtime and the 6.10 shaders (never in the tester package).
            if (PosFetch.Present(LarpExe()))
                list.Add(new Opt(Group.Advanced, "posfetch", "RT position fetch", "off",
                    new string[] { "off", "on" },
                    new string[] { "Off", "On" },
                    "Ray tracing reads hit positions from the card's structures: +~3 fps on RTX 50 (preview feature; dev only). Needs the Agility 1.722.0-preview runtime, the 6.10 replacement shaders and Windows Developer Mode.")
                    { Env = "LARP_RT_POSITION_FETCH", Sets = new string[] { null, "1" }, Disabled = PosFetch.DeveloperMode() ? null : "needs Windows Developer Mode" });
            return list.ToArray();
        }

        public static Opt[] In(Opt[] opts, Group group) { return Array.FindAll(opts, o => o.Group == group); }

        // The value of the row `key` (null: this PC has no such row).
        public static string Value(Store s, Opt[] opts, string key)
        {
            Opt o = Array.Find(opts, x => x.Key == key);
            return o == null ? null : o.Of(s);
        }

        // The Low-end preset: DLSS (RTX cards) or FSR at Performance, textures a level down, 30 fps, no frame
        // generation. Returns what it set, for the status line.
        public static string LowEnd(Store s)
        {
            double vram;
            string card = Machine.Card(out vram) ?? "";
            string upscaler = card.IndexOf("RTX", StringComparison.OrdinalIgnoreCase) >= 0 ? "dlss" : "fsr";
            s.Set("upscaler", upscaler);
            s.Set("upscaler_mode", "performance");
            s.Set("textures", "1 level down");
            s.Set("fps", "30");
            s.Set("framegen", "off");
            s.Save();
            return "Low-end settings: " + (upscaler == "dlss" ? "DLSS" : "FSR") + " Performance, textures 1 level down, 30 fps, no frame generation.";
        }

        // larp.exe beside this program, or in a bin folder beside it (null: none).
        public static string LarpExe()
        {
            string here = Path.GetDirectoryName(Application.ExecutablePath);
            foreach (string p in new string[] { Path.Combine(here, "larp.exe"), Path.Combine(here, Path.Combine("bin", "larp.exe")) })
                if (File.Exists(p)) return p;
            return null;
        }

        // Where a run works and keeps cache\ and data\ by default: the folder above larp.exe's bin folder, else
        // larp.exe's own folder.
        public static string Root(string larp)
        {
            string dir = Path.GetDirectoryName(larp);
            return string.Equals(Path.GetFileName(dir), "bin", StringComparison.OrdinalIgnoreCase) ? Path.GetDirectoryName(dir) : dir;
        }

        // What a game folder lacks beside the game's .exe `exe` (after hawttawtyprincess's launcher 1.0.6/1.0.7 setup
        // checks): "" when it looks whole. shaders.rpf is the file every copy of the game has beside its .exe.
        public static string MissingGameFiles(string exe)
        {
            string dir = Path.GetDirectoryName(exe);
            return dir != null && File.Exists(Path.Combine(dir, "shaders.rpf")) ? "" : "shaders.rpf";
        }

        // A folder chosen in the launcher, if it is still there, else `otherwise`.
        public static string Folder(Store s, string key, string otherwise)
        {
            string dir = s.Get(key, "");
            return dir.Length > 0 && Directory.Exists(dir) ? dir : otherwise;
        }

        // The game's settings.ini: in its title's folder (its title id) of the data folder.
        // shortcut: the title id is written here, not read from the game's MicrosoftGame.config; read it when larp-dilih runs a second game.
        public static string IniFile(Store s, string larp)
        {
            return Path.Combine(Path.Combine(Folder(s, "data_dir", Path.Combine(Root(larp), "data")), "7952987A"), "settings.ini");
        }

        // settings.ini's values into the rows that have a key there (what the F10 menu saved). A value the
        // row's list does not have ("default", a number typed by hand) leaves the row as it is.
        // shortcut: such a value is replaced by the row's at the next Play; list it in the row to keep it.
        public static void Pull(Store s, Opt[] opts, string ini)
        {
            Dictionary<string, string> file = GameIni.Read(ini);
            // Once, after a launcher that gave these rows as variables (which fixed them in the F10 menu, so
            // the file never had them): what was chosen there stays, spelled as settings.ini spells it.
            bool first = s.Get("synced", "") != "1";
            if (first)
            {
                string[] old = { "upscaler_mode", "0.6666667", "quality", "upscaler_mode", "0.58", "balanced", "upscaler_mode", "0.5", "performance",
                    "upscaler_mode", "0.3333333", "ultra performance", "textures", "0", "full", "textures", "1", "1 level down", "textures", "2", "2 levels down",
                    "framegen", "dlss-2x", "2x", "framegen", "dlss-3x", "3x", "framegen", "dlss-4x", "4x", "framegen", "fsr-2x", "2x" };
                if (s.Get("framegen", "").IndexOf('-') > 0) s.Set("framegen_by", s.Get("framegen", "").Split('-')[0]);
                for (int n = 0; n < old.Length; n += 3)
                    if (s.Get(old[n], "") == old[n + 1]) s.Set(old[n], old[n + 2]);
                s.Set("synced", "1");
            }
            // Ray Reconstruction (a row of its own since 1.2.3): a store's or the file's dlss-rr is DLSS with it on.
            if (s.Get("upscaler", "") == "dlss-rr") { s.Set("upscaler", "dlss"); s.Set("rr", "on"); }
            string upscaler;
            if (file.TryGetValue("upscaler", out upscaler) && (upscaler == "dlss-rr" || upscaler == "dlss"))
            {
                s.Set("rr", upscaler == "dlss-rr" ? "on" : "off");
                file["upscaler"] = "dlss";
            }
            foreach (Opt o in opts)
            {
                string v;
                if (o.Ini == null || !file.TryGetValue(o.Ini, out v) || !o.Has(v)) continue;
                if (first && o.Has(s.Get(o.Key, ""))) continue;
                s.Set(o.Key, v);
            }
            // A row over several keys: the value whose texts the file holds (a key it lacks is default), else custom.
            foreach (Opt o in opts)
            {
                if (o.Inis == null) continue;
                int at = Array.FindIndex(o.Presets, p => p != null && Array.TrueForAll(o.Inis, k => (file.ContainsKey(k) ? file[k] : "default") == p[Array.IndexOf(o.Inis, k)]));
                s.Set(o.Key, at < 0 ? "custom" : o.Values[at]);
            }
        }

        // The rows that have a key in settings.ini, written there.
        public static void Push(Store s, Opt[] opts, string ini)
        {
            Dictionary<string, string> set = new Dictionary<string, string>();
            foreach (Opt o in opts) if (o.Ini != null) set[o.Ini] = o.Of(s);
            if (set.ContainsKey("upscaler") && set["upscaler"] == "dlss" && Value(s, opts, "rr") == "on") set["upscaler"] = "dlss-rr";
            // A row over several keys: each key's text for the row's value. "default" is not written for a key
            // the file does not hold; custom writes nothing.
            Dictionary<string, string> file = GameIni.Read(ini);
            foreach (Opt o in opts)
            {
                string[] texts = o.Inis == null ? null : o.Presets[Array.IndexOf(o.Values, o.Of(s))];
                for (int k = 0; texts != null && k < texts.Length; k++)
                    if (texts[k] != "default" || file.ContainsKey(o.Inis[k])) set[o.Inis[k]] = texts[k];
            }
            GameIni.Write(ini, set);
        }

        // The folder to show for a log path: the path's own folder if it is a file, else the path, made if missing.
        public static string LogFolder(string path)
        {
            if (File.Exists(path)) return Path.GetDirectoryName(path);
            Directory.CreateDirectory(path);
            return path;
        }

        // larp.exe's arguments for a run.
        public static string Arguments(Store s, Opt[] opts)
        {
            return "run \"" + s.Get("game_exe", "") + "\" --console " + Value(s, opts, "console") + " --execute" + (Value(s, opts, "intro") == "play" ? "" : " -- -skipToIIS");
        }

        // The variables of a run: the folders, the rows that have a variable, then Further switches (which win).
        public static Dictionary<string, string> Environment_(Store s, Opt[] opts, string larp)
        {
            Dictionary<string, string> env = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            string root = Root(larp), bin = Path.GetDirectoryName(larp);
            env["LARP_CACHE_DIR"] = Folder(s, "cache_dir", Path.Combine(root, "cache"));
            env["LARP_DATA_DIR"] = Folder(s, "data_dir", Path.Combine(root, "data"));
            // The F10 menu's About page: this version, and its "open the log folder".
            env["LARP_VERSION"] = Assembly.GetExecutingAssembly().GetName().Version.ToString(3);
            env["LARP_LOG_DIR"] = Store.LogDir;
            // NVIDIA's and AMD's runtime files, never shipped in the repository: in dlss\ and fsr\ beside larp.exe.
            if (Directory.Exists(Path.Combine(bin, "dlss"))) env["LARP_DLSS_PATH"] = Path.Combine(bin, "dlss");
            if (Directory.Exists(Path.Combine(bin, "fsr"))) env["LARP_FSR_PATH"] = Path.Combine(bin, "fsr");
            string streamline = Folder(s, "streamline_dir", "");
            if (streamline.Length > 0) env["LARP_STREAMLINE_DIR"] = streamline;
            string bindings = s.Get("bindings", "");
            if (bindings.Length > 0 && File.Exists(bindings)) env["LARP_MNK_BINDINGS"] = bindings;
            foreach (Opt o in opts)
            {
                if (o.Env == null || o.Disabled != null) continue;
                string v = o.Of(s);
                if (o.Sets != null) v = o.Sets[Array.IndexOf(o.Values, v)];
                if (v != null) env[o.Env] = v;
            }
            // Owned add-ons: the store ids the game is told the player owns (larp's xstore.rs).
            string unused, owned = OwnedIds(s.Get("owned_addons", ""), out unused);
            if (owned.Length > 0) env["LARP_OWNED"] = owned;
            foreach (string item in ExtraItems(s.Get("extra", "")))
            {
                int eq = item.IndexOf('=');
                string name = item.Substring(0, eq).Trim().ToUpperInvariant();
                if (!name.StartsWith("LARP_")) name = "LARP_" + name;
                env[name] = item.Substring(eq + 1).Trim();
            }
            return env;
        }

        // The Owned add-ons row's text as larp takes it: store ids (12 letters and digits) upper-cased, each once,
        // commas between; `dropped` the words that are not store ids ("" for none).
        public static string OwnedIds(string text, out string dropped)
        {
            List<string> ids = new List<string>(), bad = new List<string>();
            foreach (string word in (text ?? "").Split(new char[] { ',', ';', ' ', '\t', '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries))
            {
                string id = word.ToUpperInvariant();
                bool ok = id.Length == 12;
                foreach (char c in id) ok &= (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9');
                if (!ok) bad.Add(word);
                else if (!ids.Contains(id)) ids.Add(id);
            }
            dropped = string.Join(", ", bad.ToArray());
            return string.Join(",", ids.ToArray());
        }

        // Further switches: one NAME=value a line, or several on one line separated by spaces
        // ("LARP_A=0 LARP_B=0" was read as one value in 1.2) when every word of it is NAME=value;
        // a line with a value holding spaces (a folder) stays one switch.
        public static List<string> ExtraItems(string text)
        {
            List<string> items = new List<string>();
            foreach (string raw in text.Split('\n'))
            {
                string line = raw.Trim();
                if (line.Length == 0 || line.StartsWith("#") || line.IndexOf('=') <= 0) continue;
                string[] words = line.Split(new char[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                bool each = words.Length > 1;
                foreach (string w in words) if (w.IndexOf('=') <= 0) { each = false; break; }
                if (each) items.AddRange(words); else items.Add(line);
            }
            return items;
        }

        // What Play would do, as text (larp-launcher.exe --print-env): nothing is started or written.
        public static string Describe(Store s, Opt[] opts, string larp)
        {
            Pull(s, opts, IniFile(s, larp));
            StringBuilder b = new StringBuilder();
            b.AppendLine("> \"" + larp + "\" " + Arguments(s, opts));
            List<string> lines = new List<string>();
            foreach (KeyValuePair<string, string> p in Environment_(s, opts, larp)) lines.Add(p.Key + "=" + p.Value);
            lines.Sort(StringComparer.Ordinal);
            foreach (string l in lines) b.AppendLine(l);
            b.AppendLine("# " + IniFile(s, larp));
            foreach (Opt o in opts) if (o.Ini != null) b.AppendLine(o.Ini + " = " + o.Of(s));
            foreach (Opt o in opts)
                if (o.Inis != null) b.AppendLine(string.Join(", ", o.Inis) + " = " + (o.Presets[Array.IndexOf(o.Values, o.Of(s))] == null ? "(left alone)" : string.Join(", ", o.Presets[Array.IndexOf(o.Values, o.Of(s))])));
            b.AppendLine("# the launcher's own");
            foreach (Opt o in opts) if (o.Ini == null && o.Env == null) b.AppendLine(o.Key + " = " + o.Of(s));
            return b.ToString();
        }
    }

    // Safe settings (owner 2026-12-07: "never ever allow the game to run on settings that dont make sense"): rows
    // that contradict each other, or need a card this PC does not have, put right before they are written. larp.exe
    // holds the same rules (crates\larp-hle\src\settings\coherent.rs, larp-gpu's fallbacks); here the rows show it.
    static class Coherent
    {
        // A card named `card` (null: none found, left as chosen) runs DLSS and Ray Reconstruction: an RTX card, as
        // Recommended and Low-end tell it.
        public static bool Dlss(string card)
        {
            return card == null || card.IndexOf("RTX", StringComparison.OrdinalIgnoreCase) >= 0;
        }

        // ... and DLSS frame generation (DLSS, Skodar): an RTX 40/50 card, GeForce RTX 4050-5090 (laptops too) or a
        // workstation "Ada" or "Blackwell" one; not Quadro RTX 4000-8000 (Turing) nor RTX A4000 (Ampere). larp.exe
        // asks NVIDIA's NGX, else goes by the card's PCI id (larp-gpu vendor.rs); the launcher has the name only.
        public static bool DlssFg(string card)
        {
            return card == null || Dlss(card) && System.Text.RegularExpressions.Regex.IsMatch(card, @"RTX\s*[45]0[5-9]0|\bAda\b|Blackwell");
        }

        // The open lists' notes for this card: what it cannot run says so, Automatic says what it gives.
        public static void Notes(Opt[] opts, string card)
        {
            Opt up = Array.Find(opts, o => o.Key == "upscaler"), rr = Array.Find(opts, o => o.Key == "rr"), by = Array.Find(opts, o => o.Key == "framegen_by");
            if (!Dlss(card))
            {
                up.Notes[Array.IndexOf(up.Values, "dlss")] = "RTX cards only: this card gets AMD FSR.";
                rr.Notes[Array.IndexOf(rr.Values, "on")] = "RTX cards only.";
            }
            if (DlssFg(card)) return;
            const string only = "RTX 40/50, or this card with the MFG Unlocker on (the game asks NVIDIA's driver); else FSR frame generation.";
            by.Notes[Array.IndexOf(by.Values, "default")] = Dlss(card) ? "FSR frame generation with DLSS upscaling." : "FSR frame generation.";
            by.Notes[Array.IndexOf(by.Values, "dlss")] = only;
            by.Notes[Array.IndexOf(by.Values, "skodar")] = only;
        }

        // The rows put right in `s`; what changed, one sentence each ("" when nothing did).
        public static string Fix(Store s, string card)
        {
            List<string> said = new List<string>();
            Action<string, string, string> set = delegate(string key, string to, string why)
            {
                if (s.Get(key, "") == to) return;
                s.Set(key, to);
                said.Add(why);
            };
            if (!Dlss(card) && s.Get("upscaler", "dlss") == "dlss") set("upscaler", "fsr", "DLSS needs an NVIDIA RTX card: AMD FSR upscales.");
            string by = s.Get("framegen_by", "");
            // With the MFG Unlocker on, an RTX 20/30 card may run DLSS frame generation: larp.exe asks NVIDIA's driver
            // (NGX) and falls back to FSR's itself when it says no, so the choice is left as it is.
            if (!DlssFg(card) && s.Get("mfg_unlocker", "off") != "on" && (by == "dlss" || by == "skodar"))
                set("framegen_by", "default", "DLSS frame generation needs an RTX 40/50 card: the frame generator is Automatic (FSR frame generation" + (s.Get("upscaler", "dlss") == "dlss" ? " with DLSS upscaling)." : ")."));
            if (s.Get("rr", "") == "on" && s.Get("upscaler", "dlss") != "dlss") set("rr", "off", "Ray Reconstruction works only with NVIDIA DLSS: off.");
            string framegen = s.Get("framegen", "off");
            if (s.Get("upscaler", "dlss") == "off" && framegen != "off") set("framegen", "off", "Frame generation needs DLSS or FSR upscaling: off.");
            return string.Join(" ", said.ToArray());
        }
    }

    class MainForm : ScaledForm
    {
        readonly Store store = Store.Load();
        readonly Opt[] opts = Settings.Options();
        readonly TextBox gameBox, cacheBox, dataBox, streamlineBox, bindingsBox, extraBox;
        readonly Label status;
        readonly Button play;
        readonly HelpPane help = new HelpPane();
        readonly List<OptionsPanel> panels = new List<OptionsPanel>();
        readonly List<Panel> pages = new List<Panel>();
        readonly List<NavButton> nav = new List<NavButton>();
        readonly System.Windows.Forms.Timer watch = new System.Windows.Forms.Timer();

        Process game;
        StreamWriter log;
        string logPath = "";
        IntPtr window = IntPtr.Zero;
        DateTime windowSeen;
        int placed;        // 0: not yet, 1: moved, 2: Alt+Enter given (or not wanted)
        bool quitting;     // closed while the game runs: end with it

        readonly List<Card> cards = new List<Card>();       // each page's card of rows
        readonly List<Label> titleValues = new List<Label>(); // each page's value beside its title, muted
        readonly List<Label> abouts = new List<Label>();      // each page's line under its title
        string padSummary = "";   // the Controls entry's value: `larp pads`' answer, short ("" until it came)
        bool padsAsked;           // `larp pads` runs
        bool fitted;   // the form has been scaled to the display: what moves now moves in its pixels

        // The layout, in pixels of a 96-DPI screen: a sidebar of pages, and the page shown beside it: its title,
        // a card of its rows, a card with the help for the setting in hand, and the status line at the bottom.
        const int W = 864, H = 636, Side = 224, Pad = 24, CardTop = 92, Inset = 20, HelpH = 96, StatusTop = H - 36;
        const int ContentW = W - Side, RowsW = ContentW - 2 * Pad, InnerW = RowsW - 2 * Inset;

        public MainForm()
        {
            Text = "larp-dilih 1.2.4.2";
            FormBorderStyle = FormBorderStyle.FixedSingle;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Theme.Back;
            AutoScaleMode = AutoScaleMode.None;
            Pull();
            string set = Recommended.ApplyIfNew(store);
            double gb;
            Coherent.Notes(opts, Machine.Card(out gb));

            // ---- the sidebar: the mark and name, the pages, Play ----
            // Its text column is at 24: 12 to an entry, 12 into it (where the pages' icons are).
            Area sidebar = new Area(Theme.Back, true);
            sidebar.SetBounds(0, 0, Side, H);
            sidebar.Rules = new int[] { 72, H - 112 };   // under the name; over Play
            LogoBox logo = new LogoBox();
            logo.SetBounds(24, 24, 24, 24);
            Label name = Theme.Label("larp-dilih", Theme.Brand, Theme.Text);
            name.Location = new Point(56, 24 + (24 - Theme.Unscaled(name.PreferredHeight)) / 2);
            Label version = Theme.Label("1.2.4.2", Theme.Figures, Theme.Faint);
            version.Location = new Point(56 + Theme.Unscaled(name.PreferredWidth) + 4, 24 + (24 - Theme.Unscaled(version.PreferredHeight)) / 2 + 1);
            Label section = Theme.Label("Settings", Theme.Figures, Theme.Faint);
            section.Location = new Point(24, 88);
            sidebar.Controls.AddRange(new Control[] { logo, name, version, section });

            Area content = new Area(Theme.Base, false);
            content.SetBounds(Side, 0, ContentW, H);

            // ---- the pages ----
            Card card = Page("Game", "Runs your own copy of the game. No game files are included");
            gameBox = PathRow(card, "Game", Inset, Inset, InnerW, PickGame);
            Fit(card, Rows(card, Group.Game, Inset + OptionsPanel.RowPitch).Bottom);
            card = Page("Display", "The game's window, its size, the monitor, the HUD on wide screens and the performance panel");
            Fit(card, Rows(card, Group.Display, Inset).Bottom);
            card = Page("Upscaling", "The upscaler and Ray Reconstruction, the render size it starts from, and the sharpening after it");
            Fit(card, Rows(card, Group.Upscaling, Inset).Bottom);
            card = Page("Frame generation", "The frame rate, and the frames generated between the game's own");
            int mfgX = Inset + OptionsPanel.LabelWidth, mfgY = Rows(card, Group.FrameGen, Inset).Bottom + 8;
            Button mfg = null;
            mfg = Do(ref mfgX, mfgY, 260, "MFG Unlocker", delegate
                {
                    MfgUnlocker.Get(this, mfg, delegate(string got) { store.Set("mfg_unlocker", "on"); store.Save(); Push(); Fill(); });
                },
                "Downloads the latest MFG Unlocker (github.com/dashdogy/MFG-Unlocker, someone else's mod, MIT licence), checks it against the release's checksums, installs it as bin\\mfg\\winmm.dll and turns the MFG Unlocker row on. Press it again to update.");
            card.Controls.Add(mfg);
            Fit(card, mfgY + 32);
            card = Page("Picture", "Ray-traced shadows, the game's own screen effects, its colour and brightness, and texture detail");
            Fit(card, Rows(card, Group.Picture, Inset).Bottom);
            card = Page("Controls", "Mouse and keyboard, and the button pictures in the game's prompts");
            ControlsCard(card);

            card = Page("Folders", "Where larp keeps its caches, the game's saves and your key bindings");
            cacheBox = PathRow(card, "Cache folder", Inset, Inset, InnerW, delegate { PickFolder("cache_dir", "A folder for larp's caches (translated shaders and pipelines: several GB). Cancel to go back to the default."); });
            dataBox = PathRow(card, "Data folder", Inset, Inset + 36, InnerW, delegate { PickFolder("data_dir", "The folder of the game's saves and settings (the F10 menu's too). Cancel to go back to the default."); });
            streamlineBox = PathRow(card, "Streamline folder", Inset, Inset + 72, InnerW, PickStreamline);
            bindingsBox = PathRow(card, "Mouse and keys", Inset, Inset + 108, InnerW, PickBindings);
            int carryX = Inset + OptionsPanel.LabelWidth;
            card.Controls.Add(Do(ref carryX, Inset + 152, 260, "Bring over from an older version…", delegate { CarryOver.Pick(this, store, Carried); },
                "After an update: your settings and saves (data\\), shaders (cache\\: moved on the same drive, so the first start is fast) and your controls.ini from the older larp-dilih folder. Nothing in the old folder is deleted; what is replaced here is kept as a .before-carry-over copy."));
            Fit(card, Inset + 152 + 32);

            card = Page("Advanced", "Settings few players change, further switches, add-ons you own and the steps Play takes by itself");
            OptionsPanel advanced = Rows(card, Group.Advanced, Inset);
            int y = advanced.Bottom + OptionsPanel.RowPitch - OptionsPanel.RowHeight;
            Label extraLabel = Theme.RowLabel("Further switches", Inset, y, OptionsPanel.RowHeight);
            FieldBox extraField = new FieldBox(true);
            extraBox = extraField.Box;
            extraBox.ScrollBars = ScrollBars.Vertical;
            extraBox.Font = Theme.Mono;
            extraField.SetBounds(Inset + OptionsPanel.LabelWidth, y, InnerW - OptionsPanel.LabelWidth, 56);
            extraBox.Text = store.Get("extra", "").Replace("\n", "\r\n");
            extraBox.TextChanged += delegate { store.Set("extra", extraBox.Text.Replace("\r", "")); };
            extraBox.Leave += delegate { store.Save(); };
            extraBox.Enter += delegate { help.Set("Further switches", "One NAME=value a line, for example REFLEX=boost (LARP_ is put in front). They override the lists. A setting given here is fixed for the run: the F10 menu cannot change it."); };
            card.Controls.AddRange(new Control[] { extraLabel, extraField });
            y += 56 + OptionsPanel.RowPitch - OptionsPanel.RowHeight;
            // Owned add-ons: the store ids larp tells the game the player owns (Settings.OwnedIds; LARP_OWNED).
            Label ownedLabel = Theme.RowLabel("Owned add-ons", Inset, y, OptionsPanel.RowHeight);
            FieldBox ownedField = new FieldBox(false);
            TextBox ownedBox = ownedField.Box;
            ownedBox.Font = Theme.Mono;
            ownedField.SetBounds(Inset + OptionsPanel.LabelWidth, y, InnerW - OptionsPanel.LabelWidth, OptionsPanel.RowHeight);
            ownedBox.Text = store.Get("owned_addons", "");
            const string ownedHelp = "Store IDs of add-ons you own on your Xbox account, separated by commas (e.g. 9PN4LLBR8RCH = Ultimate Edition Upgrade). larp.log lists every add-on the game asks about (search 'store:').";
            ownedBox.TextChanged += delegate { string dropped; store.Set("owned_addons", Settings.OwnedIds(ownedBox.Text, out dropped)); };
            ownedBox.Enter += delegate { help.Set("Owned add-ons", ownedHelp); };
            ownedBox.Leave += delegate
            {
                string dropped;
                ownedBox.Text = Settings.OwnedIds(ownedBox.Text, out dropped);
                store.Save();
                help.Set("Owned add-ons", dropped.Length == 0 ? ownedHelp : "Not store IDs (12 letters and digits), dropped: " + dropped + ". " + ownedHelp);
            };
            card.Controls.AddRange(new Control[] { ownedLabel, ownedField });
            y += OptionsPanel.RowHeight + 16;
            int x = Inset + OptionsPanel.LabelWidth;
            card.Controls.Add(Do(ref x, y, 152, "Prepare shaders", delegate { Precompile(false, null); },
                "Translates the game's shaders and makes the pipelines now, with a progress bar, checking every one. Play does this by itself when something changed."));
            card.Controls.Add(Do(ref x, y, 108, "Shader heap", ShaderHeap,
                "NVIDIA cards: larp puts the driver's larger shader heap into its driver profile, which needs administrator rights once. The first Play does this; here it can be done again."));
            card.Controls.Add(Do(ref x, y, 84, "Low-end", LowEnd,
                "For a PC with 16 GB of RAM, a card with 8 GB or a 6-core processor: sets DLSS (RTX cards) or FSR at Performance, textures one level down, 30 fps and no frame generation. Each can be changed again in the lists."));
            Fit(card, y + 32);

            for (int n = 0; n < pages.Count; n++)
            {
                NavButton b = nav[n];
                b.SetBounds(12, 112 + n * 40, Side - 24, 36);
                int at = n;
                b.Picked += delegate { ShowPage(at); };
                sidebar.Controls.Add(b);
            }

            // Play and, under it, the logs a player looks at after a run that went wrong.
            play = Theme.Button("Play", true);
            ((FlatButton)play).PlayMark = true;
            play.SetBounds(12, H - 16 - 32 - 8 - 40, Side - 24, 40);
            play.Click += delegate { Play(); };
            Button logs = Theme.Button("Open logs folder", ButtonKind.Ghost);
            logs.SetBounds(12, H - 16 - 32, Side - 24, 32);
            logs.Click += delegate
            {
                try { Process.Start("explorer.exe", "\"" + Settings.LogFolder(Store.LogDir) + "\""); }
                catch (Exception e) { status.Text = "The logs folder could not be opened: " + e.Message; }
            };
            logs.Enter += delegate { help.Set("Open logs folder", "Opens the folder of larp's logs in Explorer: one file a run, the last 8 kept. Send the newest with a bug report."); };
            logs.MouseEnter += delegate { help.Set("Open logs folder", "Opens the folder of larp's logs in Explorer: one file a run, the last 8 kept. Send the newest with a bug report."); };
            sidebar.Controls.AddRange(new Control[] { play, logs });

            help.Place(Pad, CardTop, RowsW, HelpH);
            status = new Label();
            status.Font = Theme.Small; status.ForeColor = Theme.Dim; status.BackColor = Color.Transparent; status.UseMnemonic = false;
            status.TextAlign = ContentAlignment.MiddleLeft; status.AutoEllipsis = true;
            status.SetBounds(Pad, StatusTop, RowsW, 20);
            ToolTip whole = new ToolTip();
            status.TextChanged += delegate { whole.SetToolTip(status, status.Text); };
            // The help card over the pages (it moves under the shown page's card).
            content.Controls.Add(help);
            content.Controls.Add(status);
            foreach (Panel p in pages) content.Controls.Add(p);
            Controls.AddRange(new Control[] { sidebar, content });
            ClientSize = new Size(W, H);
            Values();
            int shown = Array.FindIndex(nav.ToArray(), b => b.Text == store.Get("page", ""));
            ShowPage(shown < 0 ? 0 : shown);
            AcceptButton = play;
            ActiveControl = play;
            watch.Interval = 250;
            watch.Tick += delegate { Watch(); };
            FormClosing += delegate(object sender, FormClosingEventArgs e)
            {
                store.Save();
                // larp writes to this launcher's pipe: the launcher stays (hidden) until the game ends.
                if (game != null) { e.Cancel = true; quitting = true; Hide(); }
            };
            ShowGame();
            ShowPaths();
            Shown += delegate
            {
                if (Settings.LarpExe() != null) CarryOver.FirstStart(this, store, Carried);
                if (Settings.LarpExe() == null) status.Text = "larp.exe is not beside this launcher (nor in a bin folder beside it).";
                else if (!File.Exists(store.Get("game_exe", ""))) PickGame();
                string warning = Machine.Warning();
                if (status.Text.Length == 0) status.Text = set != null && warning.Length > 0 ? set + " " + warning : set ?? warning;
                FindPads();
            };
        }

        protected override void OnLoad(EventArgs e)
        {
            base.OnLoad(e);   // scales the form
            fitted = true;
        }

        // A page: its title with its value muted beside it, a line about it, the card its rows go on, and its
        // entry in the sidebar.
        Card Page(string title, string about)
        {
            Panel p = new Panel();
            p.BackColor = Theme.Base;
            p.SetBounds(0, 0, ContentW, StatusTop - 8);
            p.Visible = false;
            Label head = Theme.Label(title, Theme.Title, Theme.Text);
            head.Location = new Point(Pad - 2, 20);
            Label value = Theme.Label("", Theme.Title, Theme.Faint);
            value.Location = new Point(Pad - 2 + Theme.Unscaled(head.PreferredWidth) + 4, 20);
            Label line = Theme.Label(about, Theme.Small, Theme.Dim);
            line.Location = new Point(Pad, 60);
            line.MaximumSize = new Size(RowsW, 0);   // a long line (the Controls page's controllers) wraps
            Card card = new Card();
            card.SetBounds(Pad, CardTop, RowsW, 2 * Inset);
            p.Controls.AddRange(new Control[] { head, value, line, card });
            abouts.Add(line);
            pages.Add(p);
            cards.Add(card);
            titleValues.Add(value);
            nav.Add(new NavButton(title));
            return card;
        }

        // A card as high as what it holds, down to `bottom`, and its inset under that.
        static void Fit(Card card, int bottom) { card.Height = bottom + Inset; }

        // The Controls page's card: its rows, then the section "Keyboard and mouse" (its rows, the key bindings
        // and controls.ini). In a part that scrolls when it is taller than the room over the help card.
        void ControlsCard(Card card)
        {
            const int Room = StatusTop - 8 - CardTop - 12 - HelpH;
            Panel body = new Panel();
            body.BackColor = Theme.Surface;
            body.AutoScroll = true;
            body.HandleCreated += delegate { Theme.DarkScroll(body); };
            card.Controls.Add(body);
            int y = Rows(body, Group.Controls, 0).Bottom + 20;
            Label heading = Theme.Label("Keyboard and mouse", Theme.Strong, Theme.Text);
            heading.Location = new Point(Inset, y);
            body.Controls.Add(heading);
            y = Rows(body, Group.Keyboard, y + 30).Bottom + OptionsPanel.RowPitch - OptionsPanel.RowHeight;
            body.Controls.Add(Theme.RowLabel("Key bindings", Inset, y, 32));
            int x = Inset + OptionsPanel.LabelWidth;
            body.Controls.Add(Do(ref x, y, 120, "Show bindings", ShowBindings,
                "The keys and mouse buttons of every situation (on foot, aiming, driving, flying, menus...): larp's built-in keymap with your controls.ini over it, as larp reads them. Read-only: change them in controls.ini. They are for the game's Classic control scheme: set the game's control scheme to Classic (Settings > Controls > Control scheme)."));
            body.Controls.Add(Do(ref x, y, 140, "Open controls.ini", OpenControls,
                "Opens the controls.ini larp reads in your text editor (made from the built-in keymap first if there is none). One line an action: action = keys | how, under its [situation]. Read at the game's start."));
            body.Controls.Add(Do(ref x, y, 118, "Reset controls", ResetControls,
                "Puts controls.ini back to the built-in keymap, after asking; the file it replaces is kept as controls.ini.bak beside it."));
            int natural = y + 32;
            card.Height = Math.Min(natural + 2 * Inset, Room);
            // As wide as the card inside its border, so the rows and the scroll bar fit (no sideways scrolling).
            body.SetBounds(1, Inset, RowsW - 2, card.Height - 2 * Inset);
        }

        string ControlsIni()
        {
            string larp = Settings.LarpExe();
            if (larp == null) { status.Text = "larp.exe is not beside this launcher (nor in a bin folder beside it)."; return null; }
            return KeyBindings.IniPath(larp);
        }

        void ShowBindings()
        {
            string path = ControlsIni();
            if (path == null) return;
            string user = File.Exists(path) ? File.ReadAllText(path) : "";
            string text = KeyBindings.Text(KeyBindings.Merged(KeyBindings.Default(), user, KeyBindings.SeparateMelee(Settings.Value(store, opts, "melee_on_mouse1"), user)));
            using (Form f = new Form())
            {
                f.Text = "Key bindings - " + (File.Exists(path) ? path : "the built-in keymap (no controls.ini)");
                f.StartPosition = FormStartPosition.CenterParent;
                f.BackColor = Theme.Base;
                f.ClientSize = new Size(Theme.S(640), Theme.S(520));
                f.MinimizeBox = false;
                f.ShowIcon = false;
                TextBox box = new TextBox();
                box.Multiline = true; box.ReadOnly = true; box.ScrollBars = ScrollBars.Vertical; box.WordWrap = false;
                box.Font = Theme.Mono; box.BackColor = Theme.Surface; box.ForeColor = Theme.Text; box.BorderStyle = BorderStyle.None;
                box.Dock = DockStyle.Fill;
                box.Text = text;
                box.HandleCreated += delegate { Theme.DarkScroll(box); };
                f.Controls.Add(box);
                f.Shown += delegate { box.SelectionStart = 0; box.SelectionLength = 0; };
                f.ShowDialog(this);
            }
        }

        void OpenControls()
        {
            string path = ControlsIni();
            if (path == null) return;
            try
            {
                if (!File.Exists(path)) KeyBindings.Reset(path);
                Process.Start(path);
                status.Text = "controls.ini: " + path + ". larp reads it at the game's start.";
            }
            catch (Exception e) { status.Text = "controls.ini could not be opened: " + e.Message; }
        }

        void ResetControls()
        {
            string path = ControlsIni();
            if (path == null) return;
            if (MessageBox.Show(this, "Put controls.ini back to larp's built-in keymap?\n\n" + path + "\n\nYour file is kept as controls.ini.bak.", "Reset controls", MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2) != DialogResult.Yes)
                return;
            try { KeyBindings.Reset(path); status.Text = "controls.ini is the built-in keymap again (your file: controls.ini.bak)."; }
            catch (Exception e) { status.Text = "controls.ini could not be reset: " + e.Message; }
        }

        // The rows of `group` on a page's card (or a part of it), from `y`.
        OptionsPanel Rows(Control card, Group group, int y)
        {
            // The render sizes on Upscaling follow the resolution on Display: every page is filled again.
            OptionsPanel rows = new OptionsPanel(store, help, InnerW, Settings.In(opts, group), delegate { Push(); Fill(); });
            rows.Location = new Point(Inset, y);
            card.Controls.Add(rows);
            panels.Add(rows);
            return rows;
        }

        void ShowPage(int at)
        {
            for (int n = 0; n < pages.Count; n++) { pages[n].Visible = n == at; nav[n].Current = n == at; }
            // The help card under the page's card (before the form is scaled, in the 96-DPI layout's pixels).
            help.Top = cards[at].Bottom + (fitted ? Theme.S(12) : 12);
            help.Set("Settings", HelpPane.Hint);
            store.Set("page", nav[at].Text);
            if (nav[at].Text == "Controls" && IsHandleCreated) FindPads();   // at the start: once shown
        }

        // Asks larp.exe which controllers are connected (hidden, off the window's thread), and shows it on the
        // Controls page and its sidebar entry. Again each time the page is shown: a pad plugged in since shows.
        void FindPads()
        {
            string larp = Settings.LarpExe();
            if (larp == null || padsAsked || game != null) return;
            padsAsked = true;
            int at = nav.FindIndex(b => b.Text == "Controls");
            if (abouts[at].Text.Length == 0 || padSummary.Length == 0) abouts[at].Text = "Looking for controllers...";
            bool sdl = File.Exists(Path.Combine(Path.GetDirectoryName(larp), "SDL3.dll"));
            Thread t = new Thread(delegate()
            {
                string said = Pads.Ask(larp);
                try
                {
                    BeginInvoke((Action)delegate
                    {
                        padsAsked = false;
                        List<Pads.Pad> pads = Pads.Parse(said);
                        abouts[at].Text = said == null ? "Mouse and keyboard, and the button pictures in the game's prompts" : Pads.Status(pads, sdl);
                        // A DualShock 4 alone: the DualSense's rows greyed out (rumble, prompts and the light bar stay).
                        string only = Pads.DualSenseOnly(pads);
                        foreach (Opt o in opts)
                            if (o.Key == "ds_triggers" || o.Key == "ds_trigger_strength" || o.Key == "ds_haptics") o.Disabled = only;
                        foreach (OptionsPanel p in panels) p.Grey();
                        abouts[at].ForeColor = sdl || said == null ? Theme.Dim : Theme.Accent;
                        padSummary = said == null ? "" : Pads.Summary(pads);
                        Values();
                    });
                }
                catch (InvalidOperationException) { padsAsked = false; }   // the window is gone
            });
            t.IsBackground = true;
            t.Start();
        }

        // What a page is set to, short: beside its entry in the sidebar and its title ("" for none).
        string ValueOf(string page)
        {
            switch (page)
            {
                case "Game":
                    return Settings.Value(store, opts, "console") == "series-s" ? "Series S" : "Series X";
                case "Display":
                {
                    string chosen = Settings.Value(store, opts, "resolution"), size = Settings.Resolved(chosen);
                    string shown = Settings.Shape(size) ?? size.Split('x')[1] + "p";
                    return chosen == "auto" ? "Auto " + shown : shown;
                }
                case "Upscaling":
                {
                    string u = Settings.Value(store, opts, "upscaler");
                    return u == "dlss" ? (Settings.Value(store, opts, "rr") == "on" ? "DLSS RR" : "DLSS") : u == "fsr" ? "FSR" : u == "dittosr" ? "DittoSR" : "Off";
                }
                case "Frame generation":
                {
                    string f = Settings.Value(store, opts, "framegen");
                    return f == "off" ? "Off" : f;
                }
                case "Controls":
                    return padSummary;
                default:
                    return "";
            }
        }

        void Values()
        {
            for (int n = 0; n < nav.Count; n++)
            {
                string v = ValueOf(nav[n].Text);
                nav[n].Meta = v;
                titleValues[n].Text = v;
            }
        }

        // A button at x (moved on past it): its text in the help while the mouse or the keyboard is on it.
        Button Do(ref int x, int y, int width, string text, Action act, string about)
        {
            Button b = Theme.Button(text, false);
            b.SetBounds(x, y, width, 32);
            x += width + 8;
            EventHandler say = delegate { help.Set(text, about); };
            b.MouseEnter += say;
            b.Enter += say;
            b.Click += delegate { act(); };
            return b;
        }

        // The game's settings.ini, read into the rows / written from them (nothing without larp.exe).
        void Pull() { string larp = Settings.LarpExe(); if (larp != null) Settings.Pull(store, opts, Settings.IniFile(store, larp)); }
        void Push()
        {
            double vram;
            string fixes = Coherent.Fix(store, Machine.Card(out vram));
            if (fixes.Length > 0) { store.Save(); status.Text = fixes; Fill(); }
            string larp = Settings.LarpExe();
            if (larp != null) Settings.Push(store, opts, Settings.IniFile(store, larp));
        }
        void Fill() { foreach (OptionsPanel p in panels) p.Fill(); Values(); }

        // While larp runs (the game or a precompile) nothing is changed here: the game's F10 menu owns settings.ini.
        // The pages can still be looked through.
        void Busy(bool on) { play.Enabled = !on; foreach (Panel p in pages) p.Enabled = !on; }

        public static TextBox PathRow(Control host, string label, int x, int y, int w, Action pick)
        {
            Label l = Theme.RowLabel(label, x, y, OptionsPanel.RowHeight);
            FieldBox field = new FieldBox(false);
            field.Box.ReadOnly = true;
            field.SetBounds(x + OptionsPanel.LabelWidth, y, w - OptionsPanel.LabelWidth - 92, OptionsPanel.RowHeight);
            Button b = Theme.Button("Change...", false);
            b.SetBounds(x + w - 84, y, 84, OptionsPanel.RowHeight);
            b.Click += delegate { pick(); };
            host.Controls.AddRange(new Control[] { l, field, b });
            return field.Box;
        }

        void ShowPaths()
        {
            string larp = Settings.LarpExe();
            string root = larp != null ? Settings.Root(larp) : Path.GetDirectoryName(Application.ExecutablePath);
            cacheBox.Text = Settings.Folder(store, "cache_dir", "(default: " + Path.Combine(root, "cache") + ")");
            dataBox.Text = Settings.Folder(store, "data_dir", "(default: " + Path.Combine(root, "data") + ")");
            streamlineBox.Text = Settings.Folder(store, "streamline_dir", "(default: streamline beside larp.exe)");
            string bindings = store.Get("bindings", "");
            // A path that is gone (carried over from another build) is cleared, not kept hidden (#231).
            if (bindings.Length > 0 && !File.Exists(bindings)) { store.Set("bindings", ""); store.Save(); bindings = ""; }
            bindingsBox.Text = bindings.Length > 0 ? bindings : "(not set: controls.ini)";
        }

        // Cancel: back to the default. The data folder holds settings.ini: its values come in.
        void PickFolder(string key, string about)
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = about;
                d.ShowNewFolderButton = true;
                store.Set(key, d.ShowDialog(this) == DialogResult.OK ? Path.GetFullPath(d.SelectedPath) : "");
                store.Save();
                ShowPaths();
                if (key == "data_dir") { Pull(); Fill(); }
            }
        }

        // The folder of sl.interposer.dll: the folder given, or below it (an SDK's bin\x64).
        static string InterposerFolder(string folder, int depth)
        {
            try
            {
                if (File.Exists(Path.Combine(folder, "sl.interposer.dll"))) return folder;
                if (depth == 0) return null;
                foreach (string sub in Directory.GetDirectories(folder))
                {
                    string name = Path.GetFileName(sub).ToLowerInvariant();
                    if (name == "development" || name == "arm64" || name == "x86") continue;   // unsigned or other builds
                    string found = InterposerFolder(sub, depth - 1);
                    if (found != null) return found;
                }
            }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            return null;
        }

        // Cancel: larp's own place (a streamline folder beside larp.exe).
        void PickStreamline()
        {
            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = "The folder of NVIDIA's Streamline SDK (its bin\\x64 holds sl.interposer.dll), for DLSS frame generation through Streamline. Cancel for larp's default: a streamline folder beside larp.exe.";
                d.ShowNewFolderButton = false;
                string found = "";
                if (d.ShowDialog(this) == DialogResult.OK)
                {
                    found = InterposerFolder(d.SelectedPath, 3);
                    if (found == null)
                    {
                        MessageBox.Show(this, "No sl.interposer.dll in that folder or below it.", "larp-dilih", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                        return;
                    }
                }
                store.Set("streamline_dir", found);
                store.Save();
                ShowPaths();
            }
        }

        // larp's bindings.ini (keys and mouse as a pad; mouse sensitivity and inverted Y are lines of it). Cancel: none.
        void PickBindings()
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = "larp's mouse and keyboard bindings (bindings.ini). Cancel: controls.ini.";
                d.Filter = "Bindings (*.ini)|*.ini|All files (*.*)|*.*";
                store.Set("bindings", d.ShowDialog(this) == DialogResult.OK ? d.FileName : "");
                store.Save();
                ShowPaths();
            }
        }

        // After a carry-over: the carried settings.ini into the rows, the folders, and what came over.
        void Carried(string said) { Pull(); store.Save(); Fill(); ShowPaths(); status.Text = said; }

        void ShowGame()
        {
            string exe = store.Get("game_exe", "");
            gameBox.Text = exe.Length > 0 ? exe : "(not set)";
        }

        // The game's executable itself (larp is given the file: game.exe or game_scarlett_master.exe).
        void PickGame()
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = "Your own copy of the game: its .exe";
                d.Filter = "Programs (*.exe)|*.exe";
                string now = store.Get("game_exe", "");
                if (now.Length > 0 && Directory.Exists(Path.GetDirectoryName(now))) d.InitialDirectory = Path.GetDirectoryName(now);
                if (d.ShowDialog(this) != DialogResult.OK) return;
                // A wrong file or a half-copied game otherwise shows only as a failed start.
                string missing = Settings.MissingGameFiles(d.FileName);
                if (missing.Length > 0 && MessageBox.Show(this, "This doesn't look like the game's folder, or the game is not fully copied: " + missing + " is missing beside " + Path.GetFileName(d.FileName) + ".\n\nPick the game's own .exe (game.exe or game_scarlett_master.exe) in the folder that also holds shaders.rpf. Use this file anyway?", "Game folder", MessageBoxButtons.YesNo, MessageBoxIcon.Warning) != DialogResult.Yes) return;
                store.Set("game_exe", d.FileName);
                store.Save();
                ShowGame();
            }
        }

        public void LowEnd() { status.Text = Settings.LowEnd(store); Push(); Fill(); }

        // `larp nvprofile` (exit 0 set, 1 failed, 2 needs administrator rights, 3 nothing to do here; -1 not run,
        // also when Windows' question about the rights was cancelled), off this thread so the window stays
        // alive (it can take a minute); then `then` with the code, on this thread.
        void Nvprofile(string larp, bool elevated, Action<int> then)
        {
            Busy(true);
            status.Text = "Setting NVIDIA shader heap\u2026";
            ThreadPool.QueueUserWorkItem(delegate
            {
                int code = -1;
                try
                {
                    ProcessStartInfo i = new ProcessStartInfo(larp, "nvprofile");
                    i.UseShellExecute = elevated; i.CreateNoWindow = true; i.WindowStyle = ProcessWindowStyle.Hidden;
                    if (elevated) i.Verb = "runas";
                    using (Process p = Process.Start(i)) { p.WaitForExit(60000); if (p.HasExited) code = p.ExitCode; }
                }
                catch (System.ComponentModel.Win32Exception) { }   // 1223: the rights were refused
                try { BeginInvoke((MethodInvoker)delegate { Busy(false); status.Text = ""; then(code); }); }
                catch (InvalidOperationException) { }   // the window closed meanwhile
            });
        }

        // nvprofile, and where it needs administrator rights (2) the question `ask`, then nvprofile with them.
        // `then` gets the last code and whether the player was asked.
        void NvprofileAsking(string larp, string ask, Action<int, bool> then)
        {
            Nvprofile(larp, false, delegate(int code)
            {
                if (code != 2) { then(code, false); return; }
                if (MessageBox.Show(this, ask, "Shader heap", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes) { then(code, true); return; }
                Nvprofile(larp, true, delegate(int with) { then(with, true); });
            });
        }

        // The Shader heap button.
        public void ShaderHeap()
        {
            string larp = Settings.LarpExe();
            if (larp == null) { status.Text = "larp.exe is not beside this launcher."; return; }
            NvprofileAsking(larp, "Writing larp's NVIDIA driver profile (the larger shader heap) needs administrator rights once. Windows will ask for them. Go on?", delegate(int code, bool asked)
            {
                status.Text = code == 0 ? "Shader heap: larp's driver profile is set (from the next start of the game)."
                    : code == 3 ? "Shader heap: nothing to do here (not an NVIDIA driver)."
                    : "Shader heap: not set (code " + code + ").";
            });
        }

        // Whether the first Play's shader heap step is over for good: the profile is set (0), there is nothing to
        // do on this card (3), or the player was asked for the rights, whatever the answer: No, Windows'
        // own question cancelled (-1) or a failure after Yes are not asked again at every Play (the Shader heap
        // button on the Advanced page stays). A failure before any question (1, -1) is tried again, silently.
        public static bool HeapSettled(int code, bool asked) { return asked || code == 0 || code == 3; }

        // Once per PC, at the first Play: larp's NVIDIA profile (the larger shader heap) is set without asking
        // where it can be; where it needs administrator rights the player is asked once (a 3090 without it lost
        // its device, 2026-12-06). Then `then`.
        void HeapOnce(Action then)
        {
            string larp = Settings.LarpExe();
            if (larp == null || store.Get("heap_checked", "") == "1") { then(); return; }
            NvprofileAsking(larp, "larp works best on NVIDIA cards with its driver profile (a larger shader heap). Setting it needs administrator rights once; Windows will ask. Set it now?", delegate(int code, bool asked)
            {
                if (HeapSettled(code, asked)) { store.Set("heap_checked", "1"); store.Save(); }
                then();
            });
        }

        // larp.exe with `arguments` and a run's variables: only those, none taken over from the session this
        // was started in.
        static ProcessStartInfo Start(string larp, string arguments, Dictionary<string, string> env)
        {
            ProcessStartInfo i = new ProcessStartInfo(larp, arguments);
            i.UseShellExecute = false;
            i.WorkingDirectory = Settings.Root(larp);
            List<string> inherited = new List<string>();
            foreach (System.Collections.DictionaryEntry e in i.EnvironmentVariables)
                if (e.Key.ToString().StartsWith("LARP_", StringComparison.OrdinalIgnoreCase)) inherited.Add(e.Key.ToString());
            foreach (string k in inherited) i.EnvironmentVariables.Remove(k);
            foreach (KeyValuePair<string, string> p in env) i.EnvironmentVariables[p.Key] = p.Value;
            return i;
        }

        // ---- precompiling ----

        Process precompiling;

        // `larp precompile` with the game's switches, its progress in a window of the launcher's (Prepare.cs); then
        // `then` (null: nothing). With `ifNeeded` it returns at once when nothing changed since the last one.
        public void Precompile(bool ifNeeded, Action then)
        {
            if (game != null || precompiling != null) return;
            string larp = Settings.LarpExe();
            if (larp == null) { status.Text = "larp.exe is not beside this launcher (nor in a bin folder beside it)."; return; }
            string exe = store.Get("game_exe", "");
            Dictionary<string, string> env = Settings.Environment_(store, opts, larp);
            StringBuilder args = new StringBuilder("precompile --progress");
            if (ifNeeded) args.Append(" --if-needed");
            // The game's own shaders: read here and translated, nothing of them leaves this PC.
            if (File.Exists(exe))
                foreach (string name in new string[] { "shaders.rpf", Path.GetFileName(exe), "XboxBvhBuilder.dll", "amd_fidelityfx_upscaler_xbox.dll" })
                {
                    string f = Path.Combine(Path.GetDirectoryName(exe), name);
                    if (File.Exists(f)) args.Append(" \"").Append(f).Append("\"");
                }
            try
            {
                Directory.CreateDirectory(env["LARP_CACHE_DIR"]);
                precompiling = Prepare.Start(this, Start(larp, args.ToString(), env), Path.Combine(Store.LogDir, "precompile.log"), then != null, delegate(int code, bool cancelled)
                {
                    precompiling = null;
                    Busy(false);
                    status.Text = cancelled ? "Preparing shaders was cancelled: the game makes what is missing itself (the next Play goes on)."
                        : code == 0 ? "Shaders are ready." : "Preparing shaders ended with code " + code + " (the game makes what is missing itself; precompile.log in the logs folder says why).";
                    if (then != null) then();
                });
                Busy(true);
                status.Text = "Checking the shaders\u2026";
            }
            catch (Exception e)
            {
                status.Text = "larp precompile could not be started: " + e.Message;
                if (then != null) then();
            }
        }

        // ---- starting ----

        void Play()
        {
            if (game != null || precompiling != null || !play.Enabled) return;
            HeapOnce(delegate
            {
                // Coherent.Fix (in Push) first: the precompile must run with the switches the game will get.
                Push();
                bool? ifNeeded = Prepare.Before(Settings.Value(store, opts, "precompile"), File.Exists(store.Get("game_exe", "")));
                if (ifNeeded.HasValue) Precompile(ifNeeded.Value, Launch);
                else Launch();
            });
        }

        void Launch()
        {
            if (game != null) return;
            string larp = Settings.LarpExe();
            if (larp == null) { status.Text = "larp.exe is not beside this launcher (nor in a bin folder beside it)."; return; }
            if (!File.Exists(store.Get("game_exe", ""))) { PickGame(); if (!File.Exists(store.Get("game_exe", ""))) return; }
            Dictionary<string, string> env = Settings.Environment_(store, opts, larp);
            try
            {
                Directory.CreateDirectory(env["LARP_CACHE_DIR"]);
                Directory.CreateDirectory(env["LARP_DATA_DIR"]);
                Directory.CreateDirectory(Store.LogDir);
                Push();
                // The last 8 logs are kept.
                string[] old = Directory.GetFiles(Store.LogDir, "larp-*.log");
                Array.Sort(old, StringComparer.Ordinal);
                for (int n = 0; n < old.Length - 7; n++) { try { File.Delete(old[n]); } catch (IOException) { } }
                logPath = Path.Combine(Store.LogDir, "larp-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".log");
                log = new StreamWriter(logPath, false, new UTF8Encoding(false));
                log.AutoFlush = true;
                string arguments = Settings.Arguments(store, opts);
                List<string> parts = new List<string>();
                foreach (KeyValuePair<string, string> p in env) parts.Add(p.Key + "=" + p.Value);
                parts.Sort(StringComparer.Ordinal);
                log.WriteLine("# launcher " + Application.ProductVersion + "; display=" + Settings.Value(store, opts, "display") + " " + Settings.Value(store, opts, "window") + "; " + string.Join(" ", parts.ToArray()));
                log.WriteLine("> larp.exe " + arguments);
                Process p2 = new Process();
                ProcessStartInfo i = Start(larp, arguments, env);
                i.CreateNoWindow = true;
                i.RedirectStandardOutput = true; i.RedirectStandardError = true;
                i.StandardOutputEncoding = Encoding.UTF8; i.StandardErrorEncoding = Encoding.UTF8;
                p2.StartInfo = i;
                StreamWriter w = log;
                DataReceivedEventHandler on = delegate(object sender, DataReceivedEventArgs e)
                {
                    if (e.Data == null) return;
                    lock (w) { try { w.WriteLine(e.Data); } catch (ObjectDisposedException) { } }
                };
                p2.OutputDataReceived += on;
                p2.ErrorDataReceived += on;
                p2.Start();
                p2.BeginOutputReadLine(); p2.BeginErrorReadLine();
                game = p2;
                try
                {
                    string pr = Settings.Value(store, opts, "priority");
                    game.PriorityClass = pr == "high" ? ProcessPriorityClass.High : pr == "above" ? ProcessPriorityClass.AboveNormal : ProcessPriorityClass.Normal;
                }
                catch (Exception) { }
                window = IntPtr.Zero;
                placed = 0;
                Busy(true);
                status.Text = "larp-dilih is starting (the first start compiles shaders, about 15-20 minutes). Log: " + logPath;
                watch.Start();
            }
            catch (Exception e)
            {
                Ended("larp could not be started: " + e.Message);
            }
        }

        void Ended(string text)
        {
            watch.Stop();
            if (game != null) { try { game.Dispose(); } catch (Exception) { } game = null; }
            if (log != null) { lock (log) { log.Dispose(); } log = null; }
            window = IntPtr.Zero;
            if (quitting) { Application.Exit(); return; }
            // What the F10 menu changed in this run shows in the rows.
            Pull();
            store.Save();
            Fill();
            Busy(false);
            status.Text = text;
            WindowState = FormWindowState.Normal;
            Activate();
        }

        // The last "Error: ..." line larp wrote, with a space in front; "" if none.
        string LastError()
        {
            try
            {
                game.WaitForExit();   // its output read to the end
                string found = "";
                using (FileStream f = new FileStream(logPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (StreamReader r = new StreamReader(f))
                {
                    string line;
                    while ((line = r.ReadLine()) != null)
                        if (line.StartsWith("Error: ", StringComparison.Ordinal)) found = line.Substring(7);
                }
                return found.Length > 0 ? " " + found : "";
            }
            catch (Exception) { return ""; }
        }

        // ---- while the game runs (every 250 ms) ----

        void Watch()
        {
            if (game == null) return;
            if (game.HasExited)
            {
                int code = 0;
                try { code = game.ExitCode; } catch (InvalidOperationException) { }
                Ended("larp ended (code " + code + ")." + (code != 0 ? LastError() : "") + " Log: " + Path.GetFileName(logPath));
                return;
            }
            if (window == IntPtr.Zero)
            {
                game.Refresh();
                if (game.MainWindowHandle == IntPtr.Zero) return;
                window = game.MainWindowHandle;
                windowSeen = DateTime.Now;
                WindowState = FormWindowState.Minimized;
                return;
            }
            // As the owner's TV script did: 2 s after the window appears it is restored and moved onto the chosen
            // display, at that display's size; a second later Alt+Enter, which larp answers with a borderless window
            // over the display the window is on (larp_gpu::host alt_enter).
            double since = (DateTime.Now - windowSeen).TotalSeconds;
            if (placed == 0 && since >= 2)
            {
                placed = 1;
                Screen target = null;
                foreach (Screen s in Screen.AllScreens) if (s.DeviceName == Settings.Value(store, opts, "display")) target = s;
                if (target != null && Screen.FromHandle(window).DeviceName != target.DeviceName)
                {
                    Native.ShowWindow(window, 9);   // SW_RESTORE
                    Rectangle b = target.Bounds;
                    Native.SetWindowPos(window, IntPtr.Zero, b.X, b.Y, b.Width, b.Height, 0x0040);   // SWP_SHOWWINDOW
                }
            }
            else if (placed == 1 && since >= 3)
            {
                placed = 2;
                // WM_SYSKEYDOWN, VK_RETURN, with the Alt bit (29) and Enter's scan code; bit 25 (reserved, no
                // keyboard sets it) asks larp for borderless only, never a toggle back (larp_gpu host/window_mode.rs).
                // Sent once: placed stays 2.
                if (Settings.Value(store, opts, "window") == "borderless")
                    Native.PostMessage(window, 0x0104, (IntPtr)0x0D, (IntPtr)(1 | (0x1C << 16) | (1 << 25) | (1 << 29)));
            }
        }
    }

    static class Program
    {
        [STAThread]
        static void Main(string[] args)
        {
            // What Play would start, for a look and for the tests: `larp-launcher.exe --print-env > file`
            // (a window program: its text shows only where the output is redirected).
            if (args.Length > 0 && args[0] == "--print-env")
            {
                string larp = Settings.LarpExe();
                if (larp == null)
                {
                    Console.WriteLine("# larp.exe is not beside this launcher: as if it were in bin\\ beside it");
                    larp = Path.Combine(Path.Combine(Path.GetDirectoryName(Application.ExecutablePath), "bin"), "larp.exe");
                }
                Console.Write(Settings.Describe(Store.Load(), Settings.Options(), larp));
                return;
            }
            Native.SetProcessDPIAware();
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            bool first;
            using (Mutex one = new Mutex(true, "LarpLauncher-3f9a", out first))
            {
                if (!first)
                {
                    MessageBox.Show("The larp-dilih launcher is running already.", "larp-dilih", MessageBoxButtons.OK, MessageBoxIcon.Information);
                    return;
                }
                Application.Run(new MainForm());
            }
        }
    }
}
