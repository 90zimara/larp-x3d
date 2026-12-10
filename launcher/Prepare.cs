// Shaders prepared before play: `larp precompile --progress` with the game closed, on every core, its progress in
// a window of the launcher's (phase, count, bar, time left), then the game. larp decides what is stale (its stamp
// beside the pipeline list: its build and translation key, the game's shader files, the driver, the list); an
// up-to-date cache answers within a second and no window shows. Cancel stops it and plays: the game makes what is
// missing itself, and the next Play goes on where this one stopped.
using System;
using System.Diagnostics;
using System.Globalization;
using System.Drawing;
using System.IO;
using System.Text;
using System.Windows.Forms;

namespace Larp
{
    static class Prepare
    {
        // What Play does first for the Prepare shaders row's value: null nothing (off, or no game picked yet),
        // true a precompile that returns at once when nothing changed (auto), false a full one (on).
        public static bool? Before(string mode, bool gameSet)
        {
            if (!gameSet || mode == "off") return null;
            return mode != "on";
        }

        // A `progress <done>/<total> <phase> <seconds left>` line of larp precompile's; false for any other line.
        // The seconds are the whole precompile's (larp-gpu precompile/eta.rs), `?` (here -1) while not known yet.
        public static bool Progress(string line, out long done, out long total, out string phase, out long left)
        {
            done = total = left = 0; phase = null;
            string[] w = (line ?? "").Trim().Split(' ');
            if (w.Length != 4 || w[0] != "progress") return false;
            string[] n = w[1].Split('/');
            if (n.Length != 2 || !long.TryParse(n[0], out done) || !long.TryParse(n[1], out total)) return false;
            if (w[3] == "?") left = -1;
            else if (!long.TryParse(w[3], out left) || left < 0) return false;
            phase = w[2];
            return true;
        }

        public static string Phase(string phase)
        {
            return phase == "shaders" ? "Translating the game's shaders"
                : phase == "pipelines" ? "Making pipelines"
                : "Checking what changed";
        }

        // The count and the time left (Countdown.Say), for the line under the bar.
        public static string Count(long done, long total, string left)
        {
            if (total <= 0) return "";
            return done.ToString("N0", CultureInfo.InvariantCulture) + " of " + total.ToString("N0", CultureInfo.InvariantCulture) + "  \u00b7  " + left;
        }

        // Starts `info` (larp precompile with --progress) without a console: its lines into `log`, its progress
        // into a window over `owner`, shown once it takes longer than a moment. Cancel (or closing the window)
        // ends it. `ended` gets its exit code and whether it was cancelled, on the window's thread.
        public static Process Start(Form owner, ProcessStartInfo info, string log, bool thenPlay, Action<int, bool> ended)
        {
            info.CreateNoWindow = true;
            info.RedirectStandardOutput = true; info.RedirectStandardError = true;
            info.StandardOutputEncoding = Encoding.UTF8; info.StandardErrorEncoding = Encoding.UTF8;
            Process p = new Process();
            p.StartInfo = info;
            p.EnableRaisingEvents = true;
            PrepareForm form = new PrepareForm(thenPlay);
            StreamWriter w = null;
            try { Directory.CreateDirectory(Path.GetDirectoryName(log)); w = new StreamWriter(log, false, new UTF8Encoding(false)); w.AutoFlush = true; }
            catch (Exception) { }
            DataReceivedEventHandler on = delegate(object sender, DataReceivedEventArgs e)
            {
                if (e.Data == null) return;
                if (w != null) lock (w) { try { w.WriteLine(e.Data); } catch (ObjectDisposedException) { } }
                long done, total, left; string phase;
                if (Progress(e.Data, out done, out total, out phase, out left))
                    try { owner.BeginInvoke((MethodInvoker)delegate { form.Show(owner, phase, done, total, left); }); }
                    catch (InvalidOperationException) { }
            };
            p.OutputDataReceived += on;
            p.ErrorDataReceived += on;
            p.Exited += delegate
            {
                try
                {
                    owner.BeginInvoke((MethodInvoker)delegate
                    {
                        p.WaitForExit();   // its output read to the end
                        int code = p.ExitCode;
                        p.Dispose();
                        if (w != null) lock (w) w.Dispose();
                        bool gone = form.OwnerGone;
                        form.Done();
                        if (!gone) ended(code, form.Cancelled);
                    });
                }
                catch (InvalidOperationException) { }   // the launcher closed meanwhile
            };
            form.Cancel += delegate { try { if (!p.HasExited) p.Kill(); } catch (Exception) { } };
            try
            {
                p.Start();
            }
            catch (Exception)
            {
                if (w != null) w.Dispose();
                form.Done();
                throw;
            }
            p.BeginOutputReadLine(); p.BeginErrorReadLine();
            // Normal priority while the game is closed: every core is the precompile's.
            try { p.PriorityClass = ProcessPriorityClass.Normal; } catch (Exception) { }
            form.ShowLater(owner, 4000);
            return p;
        }
    }

    // The time left as the window says it. larp's estimate (the whole precompile's, by kind of item, learned on this
    // PC: larp-gpu precompile/eta.rs) is followed by a moving average of its end time (Tau seconds), so a new
    // estimate moves the shown one over some seconds and the shown time counts down between estimates; it is said
    // rounded (under a minute, minutes, 5 minutes past 15, 10 minutes past an hour), and a rounded time goes up only
    // when it is two steps more, so it does not flick between two values. Never below "under a minute" while work
    // remains; before larp's first estimate, "working out the time left".
    class Countdown
    {
        public const double Tau = 15;
        double end = double.NaN, last;
        long shown = -1;   // the seconds of the time said, rounded

        // At `now` (seconds), larp's estimate `left` (seconds; below 0 not known): what to say.
        public string Say(double now, long left)
        {
            if (left >= 0)
            {
                if (double.IsNaN(end)) end = now + left;
                else
                {
                    double was = end - now, k = 1 - Math.Exp(-Math.Max(0, now - last) / Tau);
                    end = now + was + k * (left - was);
                }
            }
            last = now;
            if (double.IsNaN(end)) return "working out the time left";
            long r = Round(end - now);
            if (shown < 0 || r < shown || r >= shown + 2 * Step(shown)) shown = r;
            return Words(shown);
        }

        // The rounding step at `seconds`.
        static long Step(long seconds) { return seconds < 15 * 60 ? 60 : seconds < 3600 ? 300 : 600; }

        // `seconds` rounded to its step (0 under a minute).
        public static long Round(double seconds)
        {
            if (seconds < 60) return 0;
            long st = Step((long)seconds);
            return Math.Max(60, (long)Math.Round(seconds / st) * st);
        }

        // A rounded time in words.
        public static string Words(long rounded)
        {
            if (rounded < 60) return "under a minute left";
            if (rounded < 3600) return "about " + rounded / 60 + " min left";
            long h = rounded / 3600, m = rounded % 3600 / 60;
            return "about " + h + " h" + (m > 0 ? " " + m + " min" : "") + " left";
        }
    }

    // The progress window: what larp is doing, how far, the time left, and Cancel.
    class PrepareForm : ScaledForm
    {
        readonly Label phase, count;
        readonly Bar bar;
        readonly Timer later = new Timer();
        readonly Countdown countdown = new Countdown();
        readonly Stopwatch clock = Stopwatch.StartNew();
        bool done;
        public bool Cancelled, OwnerGone;
        public event Action Cancel;

        public PrepareForm(bool thenPlay)
        {
            Text = "Preparing shaders";
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false; MinimizeBox = false; ShowInTaskbar = false;
            StartPosition = FormStartPosition.CenterParent;
            BackColor = Theme.Base;
            AutoScaleMode = AutoScaleMode.None;
            const int m = 24, w = 460;
            Label head = Theme.Label("Preparing shaders", Theme.Title, Theme.Text);
            head.Location = new Point(m - 2, 14);
            Label sub = Theme.Label(thenPlay ? "With the game closed, on every core. The game starts when this is done." : "With the game closed, on every core.", Theme.Small, Theme.Dim);
            sub.Location = new Point(m, 52);
            Controls.Add(head);
            Controls.Add(sub);
            phase = Theme.Label(Prepare.Phase(null), Theme.Strong, Theme.Text);
            phase.Location = new Point(m, 84);
            bar = new Bar();
            bar.SetBounds(m, 114, w, 10);
            count = Theme.Label("", Theme.Small, Theme.Dim);
            count.Location = new Point(m, 132);
            Label note = Theme.Label(thenPlay ? "Cancel starts the game now: it makes what is missing itself, with some stutter.\nThe next Play goes on where this stopped."
                : "Cancel stops here; the next Play goes on where this stopped.", Theme.Small, Theme.Faint);
            note.Location = new Point(m, 160);
            Button cancel = Theme.Button(thenPlay ? "Cancel and play" : "Cancel", false);
            cancel.SetBounds(m + w - 140, 206, 140, 32);
            cancel.Click += delegate { Close(); };
            Controls.AddRange(new Control[] { phase, bar, count, note, cancel });
            ClientSize = new Size(w + 2 * m, 206 + 32 + 20);
            CancelButton = cancel;
            FormClosing += delegate(object sender, FormClosingEventArgs e)
            {
                if (done) return;
                // The launcher closes: larp is stopped and nothing else is done.
                if (e.CloseReason == CloseReason.FormOwnerClosing || e.CloseReason == CloseReason.ApplicationExitCall)
                {
                    OwnerGone = Cancelled = true;
                    if (Cancel != null) Cancel();
                    return;
                }
                // Closed by the player: larp is stopped, and the launcher goes on when it has ended.
                e.Cancel = true;
                if (Cancelled) return;
                Cancelled = true;
                phase.Text = "Stopping\u2026";
                if (Cancel != null) Cancel();
            };
        }

        // Shown after `ms` if larp has not ended by then: an up-to-date check (about 3 s, most of it making the D3D12
        // device the translation key depends on) never shows it.
        public void ShowLater(Form owner, int ms)
        {
            later.Interval = ms;
            later.Tick += delegate { later.Stop(); if (!done && !Visible) Show(owner); };
            later.Start();
        }

        public void Show(Form owner, string what, long n, long total, long left)
        {
            if (done || Cancelled) return;
            phase.Text = Prepare.Phase(what);
            bar.Share = total > 0 ? (double)n / total : -1;
            count.Text = Prepare.Count(n, total, countdown.Say(clock.Elapsed.TotalSeconds, left));
            if (!Visible && what != "list") Show(owner);
        }

        public void Done()
        {
            done = true;
            later.Stop();
            Close();
            Dispose();
        }

        // A bar in the accent colour; a share below 0 is a stripe that moves (no count yet).
        class Bar : Control
        {
            double share = -1;
            int tick;
            readonly Timer anim = new Timer();

            public Bar()
            {
                SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
                anim.Interval = 40;
                anim.Tick += delegate { tick++; if (share < 0) Invalidate(); };
                anim.Start();
            }

            public double Share { set { share = value; Invalidate(); } }

            protected override void OnPaint(PaintEventArgs e)
            {
                e.Graphics.Clear(Theme.Behind(Parent));
                Rectangle r = new Rectangle(0, 0, Width - 1, Height - 1);
                Theme.FillRound(e.Graphics, r, Height / 2, Theme.Panel, Theme.Border);
                int fill = share < 0 ? Width / 4 : (int)(Width * Math.Min(1, share));
                int x = share < 0 ? tick * Theme.S(6) % (Width + fill) - fill : 0;
                if (fill > 0) Theme.FillRound(e.Graphics, new Rectangle(Math.Max(0, x), 0, Math.Min(fill, Width - 1 - Math.Max(0, x)), Height - 1), Height / 2, Theme.Accent, Theme.Accent);
            }

            protected override void Dispose(bool disposing)
            {
                if (disposing) anim.Dispose();
                base.Dispose(disposing);
            }
        }
    }
}
