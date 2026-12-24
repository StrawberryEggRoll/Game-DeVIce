// SPDX-License-Identifier: GPL-3.0-only
using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Reflection;
using System.Text;
using System.Windows.Forms;

[assembly: AssemblyTitle("Game DeVIce Setup")]
[assembly: AssemblyProduct("Game DeVIce for Windows")]
[assembly: AssemblyDescription("Windows x64 installer for VODKA and LMB")]
[assembly: AssemblyCompany("Bentley734")]
[assembly: AssemblyVersion("0.5.1.12")]
[assembly: AssemblyFileVersion("0.5.1.12")]
[assembly: AssemblyInformationalVersion("0.5.1-r11.1")]

namespace GameDeviceSetup
{
    internal static class Program
    {
        [STAThread]
        static void Main()
        {
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            try { Application.Run(new SetupForm()); }
            catch (Exception ex) { MessageBox.Show(ex.Message, "Game DeVIce Setup", MessageBoxButtons.OK, MessageBoxIcon.Error); }
        }
    }

    internal sealed class Artwork : Control
    {
        readonly Image cover;
        internal Artwork()
        {
            DoubleBuffered = true;
            using (var stream = Package.Resource("Cover.jpg"))
            using (Image source = Image.FromStream(stream)) cover = new Bitmap(source);
            AccessibleName = "Game DeVIce artwork";
        }
        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
            e.Graphics.DrawImage(cover, ClientRectangle);
        }
        protected override void Dispose(bool disposing)
        {
            if (disposing) cover.Dispose();
            base.Dispose(disposing);
        }
    }

    internal sealed class Choice : Button
    {
        internal bool Selected, Primary;
        bool over;
        internal Choice()
        {
            FlatStyle = FlatStyle.Flat;
            Cursor = Cursors.Hand;
            DoubleBuffered = true;
            FlatAppearance.BorderSize = 0;
        }
        protected override void OnMouseEnter(EventArgs e) { over = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { over = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            var r = new Rectangle(1,1,Width-3,Height-3);
            int d = Math.Max(7,Height/3);
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.Clear(Parent.BackColor);
            using (var path = new GraphicsPath())
            {
                path.AddArc(r.Left,r.Top,d,d,180,90);
                path.AddArc(r.Right-d,r.Top,d,d,270,90);
                path.AddArc(r.Right-d,r.Bottom-d,d,d,0,90);
                path.AddArc(r.Left,r.Bottom-d,d,d,90,90);
                path.CloseFigure();
                Color fill = Selected ? Color.FromArgb(67,38,75) : Color.FromArgb(42,37,54);
                if (over && Enabled) fill = ControlPaint.Light(fill,0.15f);
                using (Brush brush = Primary ? (Brush)new LinearGradientBrush(r,
                    over ? Color.FromArgb(255,154,133) : Color.FromArgb(255,133,126),
                    over ? Color.FromArgb(255,117,191) : Color.FromArgb(255,94,179),0f)
                    : new SolidBrush(fill)) g.FillPath(brush,path);
                if (!Primary || Focused)
                using (var pen = new Pen(Focused && ShowFocusCues ? Color.White :
                    Selected ? SetupForm.Pink : Color.FromArgb(86,75,99), Selected ? 1.6f : 1f))
                    g.DrawPath(pen,path);
            }
            TextRenderer.DrawText(g,Text,Font,ClientRectangle,Primary ? Color.FromArgb(34,15,32) : Color.White,
                TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPrefix);
        }
    }

    internal sealed class SetupForm : Form
    {
        internal static readonly Color Pink = Color.FromArgb(255,129,184);
        static readonly Color Soft = Color.FromArgb(199,191,213);
        static readonly Color Dark = Color.FromArgb(22,19,30);
        readonly float scale;
        readonly Font small, copy, strong, big;
        readonly Panel pane;
        readonly Label progress, heading;
        bool vodka;
        bool automatic = true;
        string root, model, gameDir;
        Installer plan;
        TextBox destination;
        string[] homes = { Installer.DefaultRoot(true), Installer.DefaultRoot(false) };

        int S(int n) { return (int)Math.Round(n * scale); }
        Rectangle Box(int x,int y,int w,int h) { return new Rectangle(S(x),S(y),S(w),S(h)); }

        internal SetupForm()
        {
            AutoScaleMode = AutoScaleMode.None;
            FormBorderStyle = FormBorderStyle.FixedSingle;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            Text = "Game DeVIce Setup";
            BackColor = Dark;
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            var space = Screen.FromPoint(Cursor.Position).WorkingArea;
            using (var g = CreateGraphics())
                scale = Math.Min(g.DpiX / 96f, Math.Min((space.Width - 20)/1144f,(space.Height - 62)/528f));
            ClientSize = new Size(S(1144),S(528));
            small = new Font("Segoe UI",S(13),FontStyle.Regular,GraphicsUnit.Pixel);
            copy = new Font("Segoe UI",S(15),FontStyle.Regular,GraphicsUnit.Pixel);
            strong = new Font("Segoe UI",S(15),FontStyle.Bold,GraphicsUnit.Pixel);
            big = new Font("Segoe UI",S(29),FontStyle.Bold,GraphicsUnit.Pixel);
            Controls.Add(new Artwork { Bounds = Box(0,0,704,528) });
            progress = LabelAt(this,"",736,22,272,22,strong,Pink);
            LinkAt(this,"Licenses",1012,20,100,26,ShowLicenses);
            heading = LabelAt(this,"",734,52,402,44,big,Color.White);
            pane = new Panel { Bounds = Box(736,106,376,400), BackColor = Dark };
            Controls.Add(pane);
            vodka = Installer.LooksLike(homes[0],true) || !Installer.LooksLike(homes[1],false);
            root = homes[vodka ? 0 : 1];
            Choose();
        }

        Label LabelAt(Control host,string text,int x,int y,int w,int h,Font font,Color color)
        {
            var label = new Label { Text = text, Bounds = Box(x,y,w,h), Font = font, ForeColor = color,
                UseMnemonic = false, TextAlign = ContentAlignment.MiddleLeft, AutoEllipsis = true };
            host.Controls.Add(label);
            return label;
        }
        void Note(string text,int y,int height) { LabelAt(pane,text,0,y,376,height,copy,Soft); }
        void LinkAt(Control host,string text,int x,int y,int w,int h,Action click)
        {
            var link = new LinkLabel {
                Bounds = Box(x,y,w,h), Text = text, TextAlign = ContentAlignment.MiddleRight,
                ActiveLinkColor = Color.White, LinkColor = Pink, Font = copy, LinkBehavior = LinkBehavior.HoverUnderline
            };
            link.LinkClicked += delegate { click(); };
            host.Controls.Add(link);
        }
        Choice ButtonAt(string text,int x,int y,int width,int height,Action click,bool primary = false)
        {
            var button = new Choice { Text = text, Bounds = Box(x,y,width,height), Primary = primary, Font = strong };
            button.Click += delegate { click(); };
            pane.Controls.Add(button);
            if (primary) AcceptButton = button;
            return button;
        }
        void Page(string step,string title)
        {
            AcceptButton = null;
            CancelButton = null;
            while (pane.Controls.Count > 0) pane.Controls[0].Dispose();
            progress.Text = step;
            heading.Text = title;
        }
        void SelectLauncher(bool isVodka)
        {
            if (vodka == isVodka) return;
            homes[vodka ? 0 : 1] = destination.Text;
            vodka = isVodka;
            gameDir = model = null;
            root = homes[vodka ? 0 : 1];
            Choose();
        }
        void Choose()
        {
            Page("01   /   03      SETUP","Choose your launcher");
            Note("Close the game before installing. You’ll need VISE in the launcher you choose.",0,44);
            var a = ButtonAt("VODKA",0,55,183,46,delegate { SelectLauncher(true); });
            var b = ButtonAt("LMB",193,55,183,46,delegate { SelectLauncher(false); });
            a.Selected = vodka; b.Selected = !vodka;
            a.AccessibleDescription = vodka ? "Selected" : "Select VODKA";
            b.AccessibleDescription = vodka ? "Select LMB" : "Selected";
            LabelAt(pane,"Launcher folder",0,113,376,26,strong,Color.White);
            var box = new Panel { Bounds = Box(0,144,278,37), BackColor = Color.FromArgb(42,37,54) };
            pane.Controls.Add(box);
            destination = new TextBox { Text = root, Bounds = Box(9,8,260,24), Font = copy, BorderStyle = BorderStyle.None,
                ForeColor = Color.White, BackColor = box.BackColor, AccessibleName = "Launcher folder" };
            box.Controls.Add(destination);
            destination.SelectionStart = destination.Text.Length;
            destination.ScrollToCaret();
            ButtonAt("Browse",286,142,90,41,delegate {
                using (var f = new FolderBrowserDialog { Description = "Choose the folder containing the launcher executable and vise_core.dll.",
                    SelectedPath = destination.Text, ShowNewFolderButton = false })
                    if (f.ShowDialog(this) == DialogResult.OK) {
                        destination.Text = f.SelectedPath;
                        destination.SelectionStart = destination.Text.Length;
                        destination.ScrollToCaret();
                    }
            });
            bool manual = model != null || gameDir != null;
            LabelAt(pane,automatic ? "Full 3D model" : "Standard display",0,199,190,25,strong,Color.White);
            LinkAt(pane,manual ? "Reset to automatic" : automatic ? "Standard display" : "Use full 3D model",
                190,199,186,25,delegate {
                    root = destination.Text.Trim();
                    automatic = manual || !automatic;
                    gameDir = model = null;
                    Choose();
                });
            if (automatic)
            {
                Note(manual ? (model != null ? "Screen file selected\n" + Path.GetFileName(model) :
                    "Game folder selected\n" + gameDir) :
                    "Setup uses your launcher’s game folder. You only need the options below if detection fails.",227,47);
                ButtonAt("Game folder…",0,283,183,40,PickGame);
                ButtonAt("Screen file…",193,283,183,40,PickMesh);
            }
            else Note("Skip building the model. Any existing display stays in place.",227,47);
            ButtonAt("Review installation",0,351,376,48,Review,true);
        }
        void PickGame()
        {
            root = destination.Text.Trim().Trim('"');
            using (var dialog = new FolderBrowserDialog {
                Description = "Choose the game 1.0.2.1 folder containing levels.rpf and game_scarlett_master.exe.",
                SelectedPath = gameDir ?? GamePaths.Lookup(root,vodka) ?? "", ShowNewFolderButton = false })
            {
                if (dialog.ShowDialog(this) != DialogResult.OK) return;
                try
                {
                    GameArchive.ReadMesh(dialog.SelectedPath);
                    gameDir = dialog.SelectedPath;
                    model = null;
                    Choose();
                }
                catch (Exception ex) { Warn(ex); }
            }
        }
        void PickMesh()
        {
            root = destination.Text.Trim();
            using (var dialog = new OpenFileDialog {
                Title = "Select le_screen_b_smartphone_01a from game 1.0.2.1",
                Filter = "Phone screen (*.zdr, *.#dr, *.rsc)|*.zdr;*.#dr;*.rsc|All files (*.*)|*.*",
                CheckFileExists = true, RestoreDirectory = true })
            {
                if (dialog.ShowDialog(this) != DialogResult.OK) return;
                try { Installer.ReadMesh(dialog.FileName); model = dialog.FileName; gameDir = null; Choose(); }
                catch (Exception ex) { Warn(ex); }
            }
        }
        void Warn(Exception ex)
        {
            MessageBox.Show(this,ex.Message,"Game DeVIce Setup",MessageBoxButtons.OK,MessageBoxIcon.Warning);
        }
        void Review()
        {
            root = destination.Text.Trim().Trim('"');
            try { plan = new Installer(root,vodka,model,gameDir,automatic); }
            catch (Exception ex) { Warn(ex); return; }
            ShowPlan();
        }
        internal void ShowPlan()
        {
            string verb = plan.AlreadyInstalled ? "Repair" : plan.Update ? "Update" : "Install";
            Page("02   /   03      REVIEW",verb + " for " + (vodka ? "VODKA" : "LMB"));
            var path = LabelAt(pane,plan.Root,0,0,376,44,copy,Soft);
            path.AutoEllipsis = true;
            string summary = (plan.AlreadyInstalled ? "Verify the r11 plugin and repair missing files." :
                plan.Update ? "Back up the existing plugin and replace it with r11." : "Add GameDevice.asi and six ROM folders.") +
                "\r\n\r\n" + plan.MeshInfo +
                (plan.EnableLoader ? "\r\n\r\nEnable the installed VISE stream loader for Game DeVIce only." : "") +
                (plan.ParkPlayer ? "\r\n\r\nMove mods\\Digamma to mods\\Digamma-Desktop to avoid two active players." : "") +
                "\r\n\r\nKeep your cartridges, saves and preferences.";
            TextArea(pane,summary,0,56,376,275,copy);
            ButtonAt("Back",0,351,106,48,Choose);
            ButtonAt(plan.Full ? verb : verb + " standard display",116,351,260,48,RunInstall,true);
        }
        void RunInstall()
        {
            pane.Enabled = false;
            UseWaitCursor = true;
            try { plan.Install(); Done(); }
            catch (Exception ex) { Warn(ex); Choose(); }
            finally { UseWaitCursor = false; pane.Enabled = true; }
        }
        void Done()
        {
            Page("03   /   03      COMPLETE","Ready to play");
            string details = (plan.Full ? "Full 3D model ready." : "Standard display installed.") +
                "\r\n\r\nAdd your own cartridges to the ROM folders, launch " + (vodka ? "VODKA" : "LMB with Clean Session off") +
                " and open Game Boy Color on the phone.\r\n\r\nPress Triangle, Y or F2 in the library to choose a shell. Use Ctrl+Shift+G for the HUD." +
                (plan.Backup == null ? "" : "\r\n\r\nPrevious files saved in\r\n" + plan.Backup);
            TextArea(pane,details,0,3,376,266,copy);
            ButtonAt("Open ROM folders",0,282,193,43,delegate { Open(Package.Data + @"\roms"); });
            ButtonAt("Open mod folder",202,282,174,43,delegate { Open(Package.Data); });
            ButtonAt("Finish",0,351,376,48,Close,true);
        }
        void Open(string rel)
        {
            try { Process.Start(new ProcessStartInfo(plan.At(rel)) { UseShellExecute = true }); }
            catch (Exception ex) { Warn(ex); }
        }
        void TextArea(Control host,string text,int x,int y,int w,int h,Font font)
        {
            int height = TextRenderer.MeasureText(text,font,new Size(S(w)-8,Int32.MaxValue),
                TextFormatFlags.WordBreak | TextFormatFlags.NoPrefix).Height;
            var area = new TextBox { Multiline = true, ReadOnly = true, Text = text, Font = font, Bounds = Box(x,y,w,h),
                ScrollBars = height + font.Height > S(h) ? ScrollBars.Vertical : ScrollBars.None,
                BackColor = Dark, ForeColor = Color.White, BorderStyle = BorderStyle.None,
                TabStop = false, AccessibleName = "Installation information" };
            host.Controls.Add(area);
            area.Select(0,0);
        }
        void ShowLicenses()
        {
            try
            {
                var files = Package.Read();
                string info = Encoding.UTF8.GetString(files[Package.Data + @"\NOTICE.txt"]) + "\n\n" +
                    Encoding.UTF8.GetString(files[Package.Data + @"\LICENSE"]);
                using (var f = new Form { Text = "Credits and licenses", FormBorderStyle = FormBorderStyle.FixedDialog,
                    MinimizeBox = false, MaximizeBox = false, StartPosition = FormStartPosition.CenterParent,
                    ClientSize = new Size(S(680),S(484)), BackColor = Dark })
                {
                    TextArea(f,info.Replace("\r\n","\n").Replace("\n","\r\n"),20,20,640,444,small);
                    f.ShowDialog(this);
                }
            }
            catch (Exception ex) { Warn(ex); }
        }
        protected override void Dispose(bool disposing)
        {
            base.Dispose(disposing);
            if (disposing) { small.Dispose(); copy.Dispose(); strong.Dispose(); big.Dispose(); }
        }
    }
}
