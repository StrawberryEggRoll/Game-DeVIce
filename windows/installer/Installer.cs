// SPDX-License-Identifier: GPL-3.0-only
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;

namespace GameDeviceSetup
{
    // The only install payload is the same ZIP published for manual installs.
    internal static class Package
    {
        internal const string Plugin = @"plugins\GameDevice.asi";
        internal const string Data = @"mods\GameDevice";
        internal static readonly string[] Systems = { "GB", "GBC", "GBA", "NES", "SNES", "Genesis" };

        internal static Stream Resource(string name)
        {
            var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(name);
            if (stream == null) throw new InvalidDataException("Missing setup resource " + name);
            return stream;
        }

        internal static string Hash(byte[] bytes)
        {
            using (var sha = SHA256.Create())
                return BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-", "");
        }

        internal static string FileHash(string path)
        {
            using (var input = File.OpenRead(path))
            using (var sha = SHA256.Create())
                return BitConverter.ToString(sha.ComputeHash(input)).Replace("-", "");
        }

        internal static Dictionary<string, byte[]> Read()
        {
            var files = new Dictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);
            using (var input = Resource("Package.zip"))
            using (var zip = new ZipArchive(input, ZipArchiveMode.Read))
            {
                foreach (var entry in zip.Entries)
                {
                    if (entry.Name.Length == 0) continue;
                    string rel = entry.FullName.Replace('/', '\\');
                    if (rel != Plugin && rel != Data + @"\LICENSE" && rel != Data + @"\NOTICE.txt"
                        && rel != Data + @"\WINDOWS.md" && rel != Data + @"\SHA256.txt"
                        && rel != Data + @"\tools\screen_mesh.py"
                        && !rel.StartsWith(Data + @"\licenses\", StringComparison.Ordinal))
                        throw new InvalidDataException("Unexpected file in package " + rel);
                    using (var stream = entry.Open())
                    using (var bytes = new MemoryStream())
                    {
                        stream.CopyTo(bytes);
                        files.Add(rel, bytes.ToArray());
                    }
                }
            }
            string record = Encoding.ASCII.GetString(files[Data + @"\SHA256.txt"]).Trim();
            if (!record.Equals(Hash(files[Plugin]) + "  plugins/GameDevice.asi", StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Plugin verification failed. Download setup again.");
            return files;
        }
    }

    internal sealed class Installer
    {
        internal const string ActiveLoader = @"plugins\vise-vfs.asi";
        internal const string ParkedLoader = @"plugins\.disabled\vise-vfs.asi";
        const string Config = "vise-vfs.ini";
        const string Scope = "[vfs]\r\nenabled=false\r\nenable_stream_overrides=true\r\nallow_rpf_overrides=false\r\nenable_xml_patches=false\r\nmods_dir=mods/GameDevice/NoLoose\r\nstream_dir=mods/stream/GameDevice\r\n";
        const string Legacy = @"mods\Digamma";
        const string Parked = @"mods\Digamma-Desktop";
        const string Stream = @"mods\stream";
        internal readonly string Root;
        internal readonly bool Vodka;
        internal bool Full, EnableLoader, ParkPlayer, AlreadyInstalled, Update;
        internal string MeshInfo, Backup;
        readonly string donor, selectedGame;
        readonly bool automatic;
        bool ExplicitSource { get { return donor != null || selectedGame != null; } }
        string gameSource;
        readonly Dictionary<string, byte[]> files;
        readonly Dictionary<string, string> expected = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        readonly List<string> folders = new List<string>();
        readonly Stack<Action> undo = new Stack<Action>();
        string existingMesh;

        internal static string DefaultRoot(bool vodka)
        {
            if (vodka)
            {
                string configured = GamePaths.VodkaRoot();
                if (configured != null) return configured;
            }
            return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                vodka ? "VODKA" : @"larp-more-better\bin");
        }

        internal static bool LooksLike(string root, bool vodka)
        {
            if (String.IsNullOrWhiteSpace(root) || !Directory.Exists(root)) return false;
            string[] names = vodka ? new[] { "vodka.exe", "vodka-vicki-0.9.2.exe", "vodka-vicki.exe" }
                                   : new[] { "larp.exe", "larp-znver5.exe" };
            return names.Any(name => File.Exists(Path.Combine(root, name)));
        }

        static void Require(bool ok, string message)
        {
            if (!ok) throw new IOException(message);
        }

        // Restrict destinations to ordinary files below a real launcher folder.
        // Never follow directory junctions, symlinks or alternate data streams.
        static void CheckPath(string full)
        {
            for (string p = full; p != null; p = Path.GetDirectoryName(p))
            {
                try
                {
                    var a = File.GetAttributes(p);
                    Require((a & FileAttributes.ReparsePoint) == 0, "Choose a folder without links or junctions.\n" + p);
                    if (p != full) Require((a & FileAttributes.Directory) != 0, "A file blocks the folder\n" + p);
                }
                catch (FileNotFoundException) { }
                catch (DirectoryNotFoundException) { }
            }
        }

        internal string At(string relative)
        {
            Require(!String.IsNullOrEmpty(relative) && !Path.IsPathRooted(relative) &&
                relative.Split('\\','/').All(p => p.Length > 0 && p.TrimEnd(' ','.') == p &&
                    p.IndexOfAny(Path.GetInvalidFileNameChars()) < 0), "Invalid installation path.");
            string full = Path.GetFullPath(Path.Combine(Root, relative));
            Require(full.StartsWith(Root + "\\", StringComparison.OrdinalIgnoreCase), "Unexpected destination.");
            CheckPath(full);
            return full;
        }

        static void CheckStopped(string root)
        {
            foreach (var p in Process.GetProcesses())
            using (p)
            {
                string name;
                try { name = p.ProcessName.ToLowerInvariant(); }
                catch (InvalidOperationException) { continue; }
                if (!(name == "vodka" || name.StartsWith("vodka-vicki", StringComparison.Ordinal) ||
                    name == "larp" || name == "larp-znver5" || name == "digamma" || name == "game_scarlett_master")) continue;
                try
                {
                    if (name != "digamma" && name != "game_scarlett_master" &&
                        !String.Equals(Path.GetDirectoryName(p.MainModule.FileName), root, StringComparison.OrdinalIgnoreCase)) continue;
                }
                catch (InvalidOperationException) { continue; }
                catch (System.ComponentModel.Win32Exception) { }
                throw new IOException("Close " + name + " before installing, then try again.");
            }
        }

        internal static byte[] ReadMesh(string input)
        {
            var f = new FileInfo(input);
            Require(f.Exists && (f.Length == 3312 || f.Length == 3328 || f.Length == 39344),
                "Select the original standard phone screen from 1.0.2.1 or a matching Game DeVIce mesh.");
            byte[] bytes = File.ReadAllBytes(input);
            if (Package.Hash(bytes) == ScreenMesh.ExpandedHash) return bytes;
            return ScreenMesh.Expand(bytes);
        }

        void FindMesh(string dir)
        {
            CheckPath(dir);
            if (!Directory.Exists(dir)) return;
            foreach (string match in Directory.GetFiles(dir, ScreenMesh.FileName))
            {
                CheckPath(match);
                Require(existingMesh == null, "Multiple phone display overrides found. Keep only one in the stream folder.");
                Require(Package.FileHash(match) == ScreenMesh.ExpandedHash,
                    "A different phone display override is installed. Move it outside the stream folder before using the full model.\n" + match);
                existingMesh = match;
            }
            foreach (string sub in Directory.GetDirectories(dir)) FindMesh(sub);
        }

        // VISE reads the root config first. Never redirect other mods or
        // silently turn on their disabled loader or change their settings.
        string StreamFolder()
        {
            string path = At(Config);
            if (!File.Exists(path)) path = At(@"plugins\" + Config);
            if (!File.Exists(path)) return Stream;
            string folder = Stream;
            bool section = false;
            foreach (var raw in File.ReadAllLines(path))
            {
                string s = raw.Split(';','#')[0].Trim();
                if (s.StartsWith("[")) section = s.Equals("[vfs]",StringComparison.OrdinalIgnoreCase);
                if (!section || !s.Contains("=")) continue;
                string key = s.Substring(0,s.IndexOf('=')).Trim().ToLowerInvariant();
                string value = s.Substring(s.IndexOf('=') + 1).Trim().Trim('"');
                if (key == "enable_stream_overrides" && !new[] { "true", "1", "yes", "on" }.Contains(value.ToLowerInvariant()))
                {
                    Require(!ExplicitSource, "Stream overrides are disabled in " + path + ". Enable them before adding the full model.");
                    MeshInfo = "Standard display. Stream overrides are disabled in vise-vfs.ini.";
                    return null;
                }
                if (key == "stream_dir") folder = value.Replace('/','\\').TrimEnd('\\');
            }
            if (!folder.Equals(Stream,StringComparison.OrdinalIgnoreCase) &&
                !folder.StartsWith(Stream + "\\",StringComparison.OrdinalIgnoreCase))
            {
                Require(!ExplicitSource, "Custom stream directory detected. Use the manual 3D instructions in WINDOWS.md.");
                MeshInfo = "Standard display. Your custom stream directory requires manual setup. See WINDOWS.md.";
                return null;
            }
            return folder;
        }

        bool CanStream(bool ready, string message)
        {
            if (ready) return true;
            Require(!ExplicitSource, message);
            MeshInfo = "Standard display. " + message;
            return false;
        }

        void PlanMesh()
        {
            bool active = File.Exists(At(ActiveLoader));
            if (!active && !automatic && !ExplicitSource) return;
            if (!CanStream(active || File.Exists(At(ParkedLoader)),
                "Install the VISE stream loader (vise-vfs.asi) for the full model.")) return;
            string folder = StreamFolder();
            if (folder == null) return;
            FindMesh(At(folder));
            if (existingMesh == null && !automatic && !ExplicitSource) return;
            if (!active)
            {
                if (!CanStream(!File.Exists(At(Config)) && !File.Exists(At(@"plugins\" + Config)),
                    "Your VISE stream loader has a custom configuration. Enable it manually before adding the model.")) return;
                string digest = Package.FileHash(At(ParkedLoader));
                if (!CanStream(digest == "6F152115B392F7CDB242E24F955233077D4F859680B743B72F9A158732BBFAB1" ||
                    digest == "8A81AF8C9EDAE25C7EC60ABED171D5F4F783DF39A0D7072C9A75504862F13923",
                    "Enable your version of vise-vfs.asi in VISE before adding the full model.")) return;
                if (!CanStream(existingMesh == null ||
                    existingMesh.StartsWith(At(Stream + @"\GameDevice") + "\\", StringComparison.OrdinalIgnoreCase),
                    "Enable VISE manually to use your existing display outside the GameDevice folder.")) return;
            }
            if (existingMesh == null)
            {
                byte[] mesh;
                if (donor != null) mesh = ReadMesh(donor);
                else
                {
                    gameSource = selectedGame ?? GamePaths.Lookup(Root, Vodka);
                    if (gameSource == null)
                    {
                        MeshInfo = "Standard display. Setup couldn’t find your game. Go back and choose Game folder for the full 3D model.";
                        return;
                    }
                    try { mesh = GameArchive.ReadMesh(gameSource); }
                    catch (Exception ex)
                    {
                        if (ExplicitSource || !(ex is IOException || ex is InvalidDataException ||
                            ex is UnauthorizedAccessException)) throw;
                        MeshInfo = "Standard display. Setup couldn’t verify the screen in levels.rpf. Go back and choose a 1.0.2.1 game folder or screen file.";
                        return;
                    }
                }
                if (folder.Equals(Stream, StringComparison.OrdinalIgnoreCase)) folder += @"\GameDevice";
                files.Add(folder + "\\" + ScreenMesh.FileName, mesh);
            }
            if (!active)
            {
                EnableLoader = true;
                files.Add(Config, Encoding.ASCII.GetBytes(Scope));
            }
            Full = true;
            MeshInfo = existingMesh != null ? "Reuse the verified full 3D display." :
                donor != null ? "Install the full 3D model from your screen file." :
                "Build the full 3D model from your verified game files. The game archive stays unchanged.";
        }

        internal Installer(string root, bool vodka, string model)
            : this(root, vodka, model, null, true) { }

        internal Installer(string root, bool vodka, string model, string gameDir, bool autoDetect)
        {
            Require(!String.IsNullOrWhiteSpace(root), "Choose the launcher folder first.");
            Root = Path.GetFullPath(root).TrimEnd('\\');
            Require(Root.Length > 3 && !Root.StartsWith(@"\\",StringComparison.Ordinal), "Choose a local launcher folder.");
            CheckPath(Root);
            Vodka = vodka;
            donor = model;
            selectedGame = gameDir;
            automatic = autoDetect;
            Require(LooksLike(Root, vodka), vodka ? "Choose the VODKA folder containing vodka.exe or vodka-vicki-0.9.2.exe."
                                               : "Choose the LMB bin folder containing larp.exe or larp-znver5.exe.");
            Require(File.Exists(At("vise_core.dll")) && Directory.Exists(At("plugins")),
                "Install VISE in this launcher first. Setup needs vise_core.dll and the plugins folder.");
            CheckStopped(Root);
            Require(!File.Exists(At(@"plugins\.disabled\GameDevice.asi")),
                "GameDevice.asi is disabled in this launcher. Re-enable it before updating.");
            ParkPlayer = File.Exists(At(Legacy + @"\Player.dll"));
            if (ParkPlayer) Require(!Directory.Exists(At(Parked)) && !File.Exists(At(Parked)),
                "Both Digamma folders exist. Resolve the duplicate manually before installing.");
            files = Package.Read();
            MeshInfo = "Standard display. You can add the full model later.";
            PlanMesh();
            foreach (string rel in files.Keys)
            {
                string path = At(rel);
                Require(!Directory.Exists(path), "A directory blocks the file " + path);
                expected[rel] = File.Exists(path) ? Package.FileHash(path) : null;
                if (rel == Package.Plugin)
                {
                    Update = expected[rel] != null;
                    AlreadyInstalled = expected[rel] == Package.Hash(files[rel]);
                }
            }
            foreach (string system in Package.Systems)
            {
                string leaf = At(Package.Data + @"\roms\" + system);
                Require(!File.Exists(leaf), "A file blocks the library folder " + leaf);
                folders.Add(leaf);
            }
        }

        void Make(string path)
        {
            if (Directory.Exists(path)) return;
            Make(Path.GetDirectoryName(path));
            CheckPath(path);
            Directory.CreateDirectory(path);
            undo.Push(delegate { if (!Directory.EnumerateFileSystemEntries(path).Any()) Directory.Delete(path); });
        }

        void Move(string source, string dest, bool directory)
        {
            string a = At(source), b = At(dest);
            if (directory) Directory.Move(a,b); else File.Move(a,b);
            undo.Push(delegate { if (directory) Directory.Move(b,a); else File.Move(b,a); });
        }

        void Put(string rel)
        {
            string path = At(rel);
            string old = expected[rel], hash = Package.Hash(files[rel]);
            Require((File.Exists(path) ? Package.FileHash(path) : null) == old,
                "A file changed after review. Start again.\n" + path);
            if (old == hash) return;
            string save = null;
            if (old != null)
            {
                if (Backup == null) Backup = At(Package.Data + @"\Setup Backups\" + DateTime.UtcNow.ToString("yyyyMMdd-HHmmss") + "-" + Guid.NewGuid().ToString("N").Substring(0,8));
                save = Path.Combine(Backup, rel);
                Make(Path.GetDirectoryName(save));
                CheckPath(save);
            }
            Make(Path.GetDirectoryName(path));
            string stage = Path.Combine(Path.GetDirectoryName(path), ".gd-" + Guid.NewGuid().ToString("N") + ".tmp");
            bool staged = false;
            try
            {
                using (var f = new FileStream(stage, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                {
                    staged = true;
                    f.Write(files[rel],0,files[rel].Length);
                }
                Require(Package.FileHash(stage) == hash, "Could not verify the staged file.");
                if (old == null) File.Move(stage,path); else File.Replace(stage,path,save);
                staged = false;
                undo.Push(delegate {
                    CheckPath(path);
                    Require(Package.FileHash(path) == hash, "Installed file changed.");
                    if (old == null) File.Delete(path); else File.Replace(save,path,null);
                });
                Require(Package.FileHash(path) == hash && (old == null || Package.FileHash(save) == old),
                    "File verification failed for " + path);
            }
            finally { if (staged) File.Delete(stage); }
        }

        internal void Install()
        {
            CheckStopped(Root);
            // Recheck the same plan after the user reads the review screen.
            var fresh = new Installer(Root, Vodka, donor, selectedGame, automatic);
            Require(fresh.EnableLoader == EnableLoader && fresh.ParkPlayer == ParkPlayer &&
                fresh.Full == Full && fresh.gameSource == gameSource && fresh.MeshInfo == MeshInfo &&
                fresh.existingMesh == existingMesh && fresh.files.Count == files.Count &&
                files.Keys.All(k => fresh.files.ContainsKey(k) && fresh.expected[k] == expected[k]
                && Package.Hash(fresh.files[k]) == Package.Hash(files[k])), "The install plan changed. Review it again.");
            try
            {
                foreach (string path in folders) Make(path);
                foreach (string rel in files.Keys.Where(k => k != Package.Plugin)) Put(rel);
                if (ParkPlayer) Move(Legacy,Parked,true);
                if (EnableLoader) Move(ParkedLoader,ActiveLoader,false);
                Put(Package.Plugin);
                undo.Clear();
            }
            catch (Exception failure)
            {
                var problems = new List<string>();
                while (undo.Count > 0)
                {
                    try { undo.Pop()(); }
                    catch (Exception rollback) { problems.Add(rollback.Message); }
                }
                if (problems.Count != 0)
                    throw new IOException(failure.Message + "\nRollback needs attention.\n" + String.Join("\n",problems));
                throw;
            }
        }
    }
}
