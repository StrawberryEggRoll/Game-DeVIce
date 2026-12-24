// SPDX-License-Identifier: GPL-3.0-only
using System;
using System.IO;
using System.Runtime.Serialization;
using System.Runtime.Serialization.Json;
using System.Text;

namespace GameDeviceSetup
{
    // Hints only. Don't search disks, start a launcher or edit its settings.
    internal static class GamePaths
    {
        const string Config = "launcher-config.json";
        const int MaxConfig = 1024 * 1024;
        static readonly Encoding Utf8 = new UTF8Encoding(false, true);

        [DataContract]
        sealed class Settings
        {
            [DataMember(Name = "paths", IsRequired = true)]
            public Paths Paths { get; set; }
        }

        [DataContract]
        sealed class Paths
        {
            [DataMember(Name = "gameDir")]
            public string Game { get; set; }
            [DataMember(Name = "larpExe")]
            public string Core { get; set; }
        }

        // A missing, locked or malformed config just leaves the folder picker
        // empty. Never display launcher config contents in an error message.
        static string Hint(Func<string> read)
        {
            try { return read(); }
            catch (Exception ex)
            {
                if (ex is IOException || ex is InvalidDataException || ex is UnauthorizedAccessException ||
                    ex is ArgumentException || ex is System.Xml.XmlException ||
                    ex is System.Security.SecurityException || ex is NotSupportedException ||
                    ex is SerializationException || ex is FormatException) return null;
                throw;
            }
        }

        // Reject UNC, device and drive-relative paths before any filesystem I/O.
        // Check components from the drive down so a junction cannot redirect us.
        static string LocalFolder(string name)
        {
            if (String.IsNullOrEmpty(name) || name.Length < 3 || name[1] != ':' ||
                !(name[2] == '\\' || name[2] == '/') ||
                !(name[0] >= 'A' && name[0] <= 'Z' || name[0] >= 'a' && name[0] <= 'z')) return null;
            var drive = new DriveInfo(name.Substring(0, 1));
            var type = drive.DriveType;
            if (type != DriveType.Fixed && type != DriveType.Removable) return null;
            string path = drive.Name;
            foreach (string part in name.Substring(3).Split('\\', '/'))
            {
                if (part.Length == 0) continue;
                if (part.TrimEnd('.', ' ') != part || part.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
                    return null;
                path = Path.Combine(path, part);
                if (!Exists(path, true)) return null;
            }
            return path;
        }

        static bool Exists(string path, bool directory = false)
        {
            FileAttributes flags;
            try { flags = File.GetAttributes(path); }
            catch (FileNotFoundException) { return false; }
            catch (DirectoryNotFoundException) { return false; }
            if ((flags & FileAttributes.ReparsePoint) != 0) throw new InvalidDataException();
            return ((flags & FileAttributes.Directory) != 0) == directory;
        }

        internal static string Check(string gameDir)
        {
            return Hint(() => {
                string game = LocalFolder(gameDir);
                return game != null && Exists(Path.Combine(game, "game_scarlett_master.exe")) &&
                    Exists(Path.Combine(game, "levels.rpf")) ? game : null;
            });
        }

        static string Read(string file)
        {
            if (!Exists(file)) return null;
            using (var reader = new BinaryReader(File.OpenRead(file)))
            {
                long size = reader.BaseStream.Length;
                if (size < 1 || size > MaxConfig) return null;
                var bytes = reader.ReadBytes((int)size);
                return bytes.Length == size ? Utf8.GetString(bytes).TrimStart('\uFEFF') : null;
            }
        }

        static T Json<T>(string text) where T : class
        {
            if (String.IsNullOrWhiteSpace(text)) return null;
            using (var reader = JsonReaderWriterFactory.CreateJsonReader(Utf8.GetBytes(text),
                new System.Xml.XmlDictionaryReaderQuotas()))
                return (T)new DataContractJsonSerializer(typeof(T)).ReadObject(reader);
        }

        static bool Portable(string root)
        {
            return Exists(Path.Combine(root, Config)) || Exists(Path.Combine(root, "vodka-portable.txt"));
        }

        // Match the release launcher's portable / legacy / roaming order.
        static Paths VodkaSettings(string portable)
        {
            string root = portable;
            if (root == null)
            {
                root = LocalFolder(@"F:\UserData\larp-launcher");
                if (root == null || !Exists(Path.Combine(root, Config)))
                {
                    string roaming = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData,
                        Environment.SpecialFolderOption.DoNotVerify);
                    root = LocalFolder(Path.Combine(roaming, "app.skuza.vodka"));
                }
            }
            if (root == null) return null;
            var settings = Json<Settings>(Read(Path.Combine(root, Config)));
            return settings == null ? null : settings.Paths;
        }

        static string CoreFolder(Paths paths)
        {
            if (paths == null || String.IsNullOrEmpty(paths.Core)) return null;
            int split = paths.Core.LastIndexOfAny(new[] { '\\', '/' });
            if (split < 2) return null;
            string exe = paths.Core.Substring(split + 1);
            if (!exe.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ||
                exe.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0) return null;
            string root = LocalFolder(paths.Core.Substring(0, split + 1));
            return root != null && Exists(Path.Combine(root, exe)) ? root : null;
        }

        internal static string VodkaRoot()
        {
            return Hint(() => {
                string root = CoreFolder(VodkaSettings(null));
                return root != null && !Portable(root) && Installer.LooksLike(root, true) ? root : null;
            });
        }

        // The LMB launcher writes a single basic TOML string. Literal strings
        // are also common in hand-edited Windows paths. Keep '#' inside quotes.
        static string TomlPath(string value)
        {
            if (value.Length < 2 || value[0] != '"' && value[0] != '\'') return null;
            char quote = value[0];
            for (int i = 1; i < value.Length; i++)
            {
                if (quote == '"' && value[i] == '\\') { ++i; continue; }
                if (value[i] != quote) continue;
                string tail = value.Substring(i + 1).TrimStart();
                if (tail.Length != 0 && tail[0] != '#') return null;
                return quote == '\'' ? value.Substring(1, i - 1) : Json<string>(value.Substring(0, i + 1));
            }
            return null;
        }

        static string LmbGame(string root)
        {
            if (String.Equals(Path.GetFileName(root), "bin", StringComparison.OrdinalIgnoreCase))
                root = Path.GetDirectoryName(root);
            string text = Read(Path.Combine(root, "lmb.toml"));
            if (text == null) return null;
            bool meta = false;
            string game = null;
            foreach (var line in text.Split('\n'))
            {
                string s = line.Trim();
                if (s.StartsWith("[", StringComparison.Ordinal))
                    meta = s.Split('#')[0].TrimEnd() == "[meta]";
                if (!meta) continue;
                int split = s.IndexOf('=');
                if (split < 0 || s.Substring(0, split).TrimEnd() != "game_dir") continue;
                if (game != null) return null;
                game = TomlPath(s.Substring(split + 1).Trim());
                if (game == null) return null;
            }
            return game;
        }

        internal static string Lookup(string launcherRoot, bool vodka)
        {
            return Hint(() => {
                string root = LocalFolder(launcherRoot);
                if (root == null) return null;
                if (!vodka) return Check(LmbGame(root));
                bool portable = Portable(root);
                Paths paths = VodkaSettings(portable ? root : null);
                if (paths == null) return null;
                if (!(portable && String.IsNullOrEmpty(paths.Core)) &&
                    !String.Equals(root, CoreFolder(paths), StringComparison.OrdinalIgnoreCase)) return null;
                return Check(paths.Game);
            });
        }
    }
}
