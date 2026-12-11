// The settings tier (owner, 1.3 playtest: "when users first load in allow them to select low end medium end or high
// end settings"): at the first start a choice of Low end, Medium or High end, the one for this card preselected; the
// Picture page's Settings tier button opens it again at any time. A tier sets only its own rows (texture detail, the
// upscaler and its quality, the Ray tracing row's preset and frame generation), with the rows' own values. Ray tracing is
// Auto in every tier: the game's own for the console chosen (larp-game settings.rs CONSOLE_DEFAULTS); no tier writes soft
// shadows.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Globalization;
using System.Windows.Forms;

namespace Larp
{
    static class Tiers
    {
        // launcher.ini: "low", "medium" or "high" once one was applied; "kept" when the player kept their own settings
        // (Keep my settings, the window closed, or settings from before 1.3's picker). Set: the first start's question
        // is not asked again.
        public const string Key = "tier_chosen";
        public const string Kept = "kept";
        public static readonly string[] All = { "low", "medium", "high" };

        // The rows a tier sets, in this order.
        public static readonly string[] Rows = { "textures", "upscaler", "upscaler_mode", "raytracing", "framegen" };

        public static string Name(string tier)
        {
            return tier == "low" ? "Low end" : tier == "medium" ? "Medium" : tier == "high" ? "High end" : "Your own";
        }

        // The tier for a card (null: none found) with `vram` GB, as Machine.Card reads it (the registry's
        // HardwareInformation.qwMemorySize: an 8 GB card reads 7.99, a 16 GB one 15.9): a laptop GPU or 8 GB and
        // less, Low end; 10 to 12 GB (under 15.5), Medium; 16 GB and more, High end. No card or no size found: Medium.
        public static string Recommend(string card, double vram)
        {
            if (card != null && card.IndexOf("Laptop", StringComparison.OrdinalIgnoreCase) >= 0) return "low";
            if (card == null || vram <= 0) return "medium";
            if (vram < 9.5) return "low";
            return vram < 15.5 ? "medium" : "high";
        }

        // The same from launcher.ini's hw_signature ("NVIDIA GeForce RTX 4090|24|1440|32|16": the card, its GB, the
        // monitor's lines, the RAM and the threads; Recommended.Signature writes the GB in the PC's own culture).
        public static string FromSignature(string signature)
        {
            string[] parts = (signature ?? "").Split('|');
            string card = parts[0].Trim().Length > 0 ? parts[0].Trim() : null;
            double vram = 0;
            if (parts.Length > 1) double.TryParse(parts[1].Replace(',', '.'), NumberStyles.Float, CultureInfo.InvariantCulture, out vram);
            return Recommend(card, vram);
        }

        // (row key, value) a tier sets on this card: DLSS on an RTX card (Coherent.Dlss), else FSR.
        public static List<KeyValuePair<string, string>> Values(string tier, string card)
        {
            string upscaler = Coherent.Dlss(card) ? "dlss" : "fsr";
            string[] v;
            if (tier == "low") v = new string[] { "1 level down", upscaler, "performance", "auto", "off" };
            else if (tier == "medium") v = new string[] { "full", upscaler, "balanced", "auto", "2x" };
            else if (tier == "high") v = new string[] { "full", upscaler, "quality", "auto", "2x" };
            else throw new ArgumentException("no tier " + tier);
            List<KeyValuePair<string, string>> list = new List<KeyValuePair<string, string>>();
            for (int n = 0; n < Rows.Length; n++) list.Add(new KeyValuePair<string, string>(Rows[n], v[n]));
            return list;
        }

        // A tier's line in the picker.
        public static string About(string tier, string card)
        {
            string up = Coherent.Dlss(card) ? "DLSS" : "FSR";
            if (tier == "low") return "For 8 GB cards and laptops: " + up + " Performance, textures 1 level down, ray tracing Auto, no frame generation.";
            if (tier == "medium") return "For 10 to 12 GB cards: " + up + " Balanced, full textures, ray tracing Auto, frame generation 2x.";
            return "For 16 GB cards and up: " + up + " Quality, full textures, ray tracing Auto, frame generation 2x.";
        }

        // Sets a tier's rows (nothing else) and remembers it; the status line's text. The caller saves and pushes.
        public static string Apply(Store s, string tier, string card)
        {
            foreach (KeyValuePair<string, string> p in Values(tier, card)) s.Set(p.Key, p.Value);
            s.Set(Key, tier);
            return "Settings tier: " + Name(tier) + ". " + About(tier, card).Substring(About(tier, card).IndexOf(':') + 2).TrimEnd('.')
                + ". Each can still be changed in the lists.";
        }

        // The tier the rows are set to now (null: none, the player's own mix).
        public static string Current(Store s, Opt[] opts, string card)
        {
            foreach (string tier in All)
                if (Values(tier, card).TrueForAll(p => Settings.Value(s, opts, p.Key) == p.Value)) return tier;
            return null;
        }

        // Whether the first start's picker is shown: no tier chosen yet and nothing from before. A player who already
        // used larp (a launch recorded: synced or hw_signature, a game picked, a tier row stored) or whose game
        // settings.ini is there (`gameSettings`) keeps their settings: marked kept, without asking (the least in
        // their way; the Picture page's button offers the tiers to them too). Read before Pull and
        // Recommended.ApplyIfNew, which set synced and hw_signature themselves.
        public static bool FirstRun(Store s, bool gameSettings)
        {
            if (s.Get(Key, "").Length > 0) return false;
            bool before = gameSettings || s.Get("synced", "") == "1" || s.Has("hw_signature") || s.Has("game_exe")
                || Array.Exists(Rows, k => s.Has(k));
            if (!before) return true;
            s.Set(Key, Kept);
            return false;
        }
    }

    // The small-card question (1.4, off by default: LARP_SMALL_CARD_PROMPT=1 in Further switches or the launcher's
    // environment). Players on 6 to 8 GB cards with 1.3 went past the card's memory within minutes (a 3070 8 GB at
    // 3-5 fps with textures 1 level down and frame generation 2x; a 4060 Ti 8 GB at 117% of its budget; a 5060 8 GB
    // whose frame generation stopped at the memory alert; a 4050 6 GB at 116% after the map); what helped them was
    // texture detail 2 levels down and frame generation off. On such a card the launcher suggests those two, once:
    // only Apply changes them, Keep my settings (or the window closed) changes nothing; either answer is remembered.
    static class SmallCard
    {
        // launcher.ini: "applied" or "kept" once answered; the question is not asked again.
        public const string Key = "small_card_prompt";
        public const string Applied = "applied", Kept = "kept";
        public const string Switch = "LARP_SMALL_CARD_PROMPT";
        public const string Textures = "2 levels down", FrameGen = "off";

        // 8 GB and less, as Tiers.Recommend's Low end reads it (the registry's size: an 8 GB card reads 7.99, a
        // 10 GB one 9.99): under 9.5 GB. No card or no size found: not small (nothing is suggested blind).
        public static bool Small(string card, double vram) { return card != null && vram > 0 && vram < 9.5; }

        // Whether the switch is on: LARP_SMALL_CARD_PROMPT (or SMALL_CARD_PROMPT) in Further switches `extra`, the
        // last one given winning, else the launcher's own environment's `env`; a switch word as larp reads it
        // (unset, 0, off, false, no or empty: off).
        public static bool On(string extra, string env)
        {
            string v = env;
            foreach (string item in Settings.ExtraItems(extra ?? ""))
            {
                int eq = item.IndexOf('=');
                string name = item.Substring(0, eq).Trim().ToUpperInvariant();
                if (name == Switch || name == "SMALL_CARD_PROMPT") v = item.Substring(eq + 1);
            }
            if (v == null) return false;
            v = v.Trim().ToLowerInvariant();
            return !(v == "" || v == "0" || v == "off" || v == "false" || v == "no");
        }

        public static bool On(Store s) { return On(s.Get("extra", ""), Environment.GetEnvironmentVariable(Switch)); }

        // Whether the question is asked: the switch on, not answered yet, a card of 8 GB or less, and texture detail
        // or frame generation (the rows' values, "full" / "1 level down" / "2 levels down" and "off" / "2x" / ...)
        // still above the suggestion.
        public static bool Ask(string card, double vram, string textures, string framegen, bool answered, bool on)
        {
            if (!on || answered || !Small(card, vram)) return false;
            return textures != Textures || framegen != FrameGen;
        }

        static string TexturesName(string v) { return v == "full" ? "Full" : v; }
        static string FrameGenName(string v) { return v == "off" ? "Off" : v; }

        // The question's text: why, in two sentences, then each suggestion with the value now.
        public static string Text(double vram, string textures, string framegen)
        {
            return string.Format("This card has {0:0} GB of video memory. On cards with 8 GB or less it can fill up within minutes of play, "
                + "and the frame rate then drops to a few frames a second; texture detail 2 levels down and frame generation off "
                + "use much less of it.", vram)
                + "\n\nTexture detail: " + TexturesName(textures) + (textures == Textures ? " (already)" : " \u2192 2 levels down")
                + "\nFrame generation: " + FrameGenName(framegen) + (framegen == FrameGen ? " (already)" : " \u2192 Off")
                + "\n\nBoth can be changed again in the lists. This is asked once.";
        }

        // Apply: the two rows and the answer; the status line's text. The caller saves and pushes.
        public static string Apply(Store s)
        {
            s.Set("textures", Textures);
            s.Set("framegen", FrameGen);
            s.Set(Key, Applied);
            return "Settings for a card with 8 GB or less: texture detail 2 levels down, frame generation off. Each can still be changed in the lists.";
        }

        // Keep my settings (or the window closed): only the answer.
        public static void Keep(Store s) { s.Set(Key, Kept); }
    }

    // The small-card question: its text, Apply the suggestions and Keep my settings (Esc).
    class SmallCardForm : ScaledForm
    {
        public bool Apply;   // Apply the suggestions clicked; otherwise nothing changes

        public SmallCardForm(string text)
        {
            Text = "Video memory";
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false; MinimizeBox = false; ShowInTaskbar = false;
            StartPosition = FormStartPosition.CenterParent;
            BackColor = Theme.Back;
            AutoScaleMode = AutoScaleMode.None;
            ClientSize = new Size(520, 282);
            Label head = Theme.Label("Lighter settings for this card?", Theme.Brand, Theme.Text);
            head.Location = new Point(20, 18);
            Label body = Theme.Label(text, Theme.Body, Theme.Dim);
            body.AutoSize = false; body.SetBounds(20, 52, 480, 170);
            Button keep = Theme.Button("Keep my settings", false);
            keep.SetBounds(150, 232, 150, 32);
            keep.Click += delegate { Apply = false; Close(); };
            Button apply = Theme.Button("Apply the suggestions", true);
            apply.SetBounds(310, 231, 190, 34);
            apply.Click += delegate { Apply = true; Close(); };
            Controls.AddRange(new Control[] { head, body, keep, apply });
            AcceptButton = apply; CancelButton = keep;
            ActiveControl = apply;
        }
    }

    // The picker: a tile for each tier (the one for this card tagged), Use and Keep my settings. Up and Down move
    // between the tiles, Enter uses the one picked, Esc keeps.
    class TierForm : ScaledForm
    {
        readonly List<TierTile> tiles = new List<TierTile>();
        readonly Button use;
        public string Picked;   // the tier to apply, or null: the player's settings kept

        public TierForm(string card, double vram, string recommended, string selected, string current, bool first)
        {
            Text = first ? "larp-dilih: your settings" : "Settings tier";
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false; MinimizeBox = false; ShowInTaskbar = false;
            StartPosition = FormStartPosition.CenterParent;
            BackColor = Theme.Back;
            AutoScaleMode = AutoScaleMode.None;
            ClientSize = new Size(560, 388);
            Label head = Theme.Label(first ? "Pick the settings for this PC" : "Settings tier", Theme.Brand, Theme.Text);
            head.Location = new Point(20, 18);
            string pc = card == null ? "no card found" : vram > 0 ? string.Format("{0} ({1:0} GB)", card, vram) : card;
            Label line = Theme.Label("This PC: " + pc + ". A tier sets texture detail, the upscaler, ray tracing and frame generation. "
                + "Each can still be changed in the lists, and the tier again on the Picture page.", Theme.Small, Theme.Dim);
            line.AutoSize = false; line.SetBounds(20, 46, 520, 36);
            Controls.AddRange(new Control[] { head, line });
            for (int n = 0; n < Tiers.All.Length; n++)
            {
                string tier = Tiers.All[n];
                TierTile t = new TierTile();
                t.Tier = tier;
                t.Title = Tiers.Name(tier);
                t.About = Tiers.About(tier, card);
                t.Badge = tier == current && tier == recommended ? "now; recommended for this PC" : tier == current ? "now" : tier == recommended ? "recommended for this PC" : null;
                t.SetBounds(20, 92 + n * 80, 520, 72);
                t.Click += delegate { Pick(t.Tier); };
                t.DoubleClick += delegate { Pick(t.Tier); Use(); };
                tiles.Add(t);
                Controls.Add(t);
            }
            Button keep = Theme.Button(first ? "Keep my settings" : "Cancel", false);
            keep.SetBounds(first ? 222 : 296, 338, first ? 150 : 76, 32);
            keep.Click += delegate { Picked = null; Close(); };
            use = Theme.Button("Use", true);
            use.SetBounds(380, 337, 160, 34);
            use.Click += delegate { Use(); };
            Controls.AddRange(new Control[] { keep, use });
            AcceptButton = use; CancelButton = keep;
            Pick(selected);
            ActiveControl = use;
        }

        void Pick(string tier)
        {
            foreach (TierTile t in tiles) { t.Selected = t.Tier == tier; t.Invalidate(); }
            use.Text = "Use " + Tiers.Name(tier);
        }

        string Selected() { TierTile t = tiles.Find(x => x.Selected); return t == null ? null : t.Tier; }

        void Use() { Picked = Selected(); Close(); }

        protected override bool ProcessCmdKey(ref Message msg, Keys keys)
        {
            if (keys == Keys.Up || keys == Keys.Down)
            {
                int at = Array.IndexOf(Tiers.All, Selected()) + (keys == Keys.Up ? -1 : 1);
                Pick(Tiers.All[Math.Max(0, Math.Min(Tiers.All.Length - 1, at))]);
                return true;
            }
            return base.ProcessCmdKey(ref msg, keys);
        }
    }

    // A tier's tile: a round mark, its name and tag, its line under it; the picked one on the picked step with the
    // accent's ring.
    class TierTile : Control
    {
        public string Tier, Title, About, Badge;
        public bool Selected;
        bool hover;

        public TierTile()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.ResizeRedraw, true);
            SetStyle(ControlStyles.Selectable, false);
            TabStop = false;
            Cursor = Cursors.Hand;
        }

        protected override void OnMouseEnter(EventArgs e) { hover = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hover = false; Invalidate(); base.OnMouseLeave(e); }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(Theme.Behind(Parent));
            Rectangle r = new Rectangle(0, 0, Width - 1, Height - 1);
            int radius = Theme.S(10);
            if (Selected)
            {
                Theme.FillPicked(g, r, radius);
                Theme.FillRound(g, r, radius, Color.Empty, Theme.Accent);
            }
            else Theme.FillRound(g, r, radius, hover ? Theme.Raised : Theme.Surface, hover ? Theme.BorderHot : Theme.Border);
            int d = Theme.S(16), x = Theme.S(16), top = Theme.S(14);
            Rectangle mark = new Rectangle(x, top + Theme.S(1), d, d);
            Theme.FillRound(g, mark, d / 2, Color.Empty, Selected ? Theme.Accent : Theme.BorderHot);
            if (Selected)
            {
                int i = Theme.S(4);
                Theme.FillRound(g, new Rectangle(mark.X + i, mark.Y + i, d - 2 * i, d - 2 * i), (d - 2 * i) / 2, Theme.Accent, Color.Empty);
            }
            const TextFormatFlags one = TextFormatFlags.SingleLine | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding;
            int left = Theme.S(44);
            TextRenderer.DrawText(g, Title, Theme.Strong, new Point(left, top), Theme.Text, one);
            if (Badge != null)
            {
                int after = left + TextRenderer.MeasureText(g, Title, Theme.Strong, Size.Empty, one).Width + Theme.S(10);
                TextRenderer.DrawText(g, Badge, Theme.Figures, new Point(after, top + Theme.S(3)), Selected ? Theme.Accent : Theme.Dim, one);
            }
            TextRenderer.DrawText(g, About, Theme.Small, new Rectangle(left, Theme.S(38), Width - left - Theme.S(16), Height - Theme.S(42)), Theme.Dim,
                TextFormatFlags.WordBreak | TextFormatFlags.NoPrefix | TextFormatFlags.NoPadding | TextFormatFlags.EndEllipsis);
        }
    }
}
