// SPDX-License-Identifier: GPL-3.0-only
using System;
using System.IO;
using System.IO.Compression;

namespace GameDeviceSetup
{
    // Only the two stock zlib streams for the standard phone display in 1.0.2.1.
    // Never walk the archive, extract a temporary file or write to the game.
    internal static class GameArchive
    {
        const string Unsupported = "The phone screen in levels.rpf does not match game 1.0.2.1. Choose another game folder or a verified screen file.";

        static void ReadExact(Stream input, byte[] buffer, int start, int size)
        {
            while (size > 0)
            {
                int n = input.Read(buffer, start, size);
                if (n == 0) throw new InvalidDataException(Unsupported);
                start += n;
                size -= n;
            }
        }

        static void ReadSection(Stream archive, long offset, int packedSize, string digest,
                                byte[] output, int start, int size)
        {
            archive.Position = offset;
            var packed = new byte[packedSize];
            ReadExact(archive, packed, 0, packed.Length);
            if (Package.Hash(packed) != digest) throw new InvalidDataException(Unsupported);
            // Framework DeflateStream takes raw DEFLATE, excluding the verified
            // two-byte zlib header and four-byte checksum.
            using (var raw = new MemoryStream(packed, 2, packed.Length - 6, false))
            using (var decoder = new DeflateStream(raw, CompressionMode.Decompress))
            {
                ReadExact(decoder, output, start, size);
                if (decoder.ReadByte() != -1) throw new InvalidDataException(Unsupported);
            }
        }

        internal static byte[] ReadMesh(string gameDir)
        {
            string root = GamePaths.Check(gameDir);
            if (root == null) throw new InvalidDataException(
                "Choose the game folder containing game_scarlett_master.exe and levels.rpf.");
            var decoded = new byte[3024 + 288];
            using (var archive = new FileStream(Path.Combine(root, "levels.rpf"), FileMode.Open,
                FileAccess.Read, FileShare.ReadWrite | FileShare.Delete, 1, FileOptions.RandomAccess))
            {
                ReadSection(archive, 69813407760L, 1129,
                    "D047B9838D41151120987FCCB0EA201C9E57D39152053616763C83BAB06AD865",
                    decoded, 0, 3024);
                ReadSection(archive, 69813408896L, 122,
                    "44BF5C46889CD28BEB72BE05BFA2FA321C324D3FDE28C300F31068B2DB5F2578",
                    decoded, 3024, 288);
            }
            if (Package.Hash(decoded) != ScreenMesh.DecodedHash) throw new InvalidDataException(Unsupported);
            return ScreenMesh.Expand(decoded);
        }
    }
}
