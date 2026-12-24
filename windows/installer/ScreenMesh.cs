// SPDX-License-Identifier: GPL-3.0-only
// Offline counterpart of windows/screen_mesh.py for .NET Framework 4.8.
// All artwork, geometry and material bytes come from the local drawable.
using System;
using System.IO;
using System.Security.Cryptography;

namespace GameDeviceSetup
{
    internal static class ScreenMesh
    {
        internal const string FileName = "le_screen_b_smartphone_01a.zdr";
        internal const string SourceHash = "8F53158F839907F54E5DA4AA7113352AB84FEAAD7F07EF40361FDFF4FC19A017";
        internal const string DecodedHash = "554560A93D5B7C202AE267EE9D5F97DF82050B0556D25B0D1F50FF03108E2DD7";
        internal const string ExpandedHash = "C26DBA4BE305648B6F1108F01B54528A153846746AFBB16C34674A678B95BD51";

        private const int VertexCount = 1024, Groups = 10, PerGroup = 120;
        private const int Total = Groups * PerGroup, MeshHeader = 12 + 16 * Groups;
        private const int VertexBytes = 128 + 28 * VertexCount;
        private const int IndexOffset = (VertexBytes + 255) & ~255;
        private const int IndexBytes = (MeshHeader + 6 * Total + 15) & ~15;

        // File offsets include the 16-byte header. Only the verified standard
        // screen has this layout. The alternate play model has a different one.
        private const int Format = 16 + 0x4e0, Index = 16 + 0x690;
        private const int Geometry = 16 + 0x880, Vertex = 16 + 0x8d0;
        private const int Descriptor = 16 + 0xa50;
        private const ulong GraphicsBase = 0x60000000UL;

        private static string Digest(byte[] data)
        {
            using (SHA256 hash = SHA256.Create())
                return BitConverter.ToString(hash.ComputeHash(data)).Replace("-", "");
        }

        private static void Put32(byte[] data, int at, uint value)
        {
            Buffer.BlockCopy(BitConverter.GetBytes(value), 0, data, at, 4);
        }

        private static void Put64(byte[] data, int at, ulong value)
        {
            Buffer.BlockCopy(BitConverter.GetBytes(value), 0, data, at, 8);
        }

        // Preserve the four stock corners and their UVs, colours and normals.
        // Each extra vertex is a complete copy of corner zero across all streams.
        private static void ExpandVertices(byte[] src, byte[] dst, int vb)
        {
            int[] slots = { 0, 4, 24, 25, 28, 29 };
            int[] attributes = { 0, 2, 1, 12, 3, 4 };
            int cursor = 128;
            Buffer.BlockCopy(src, vb, dst, vb, cursor);
            for (int i = 0; i < slots.Length; ++i)
            {
                int width = i == 0 ? 8 : 4;
                int field = Format + 4 * slots[i];
                int header = vb + 4 * attributes[i];
                int old = BitConverter.ToInt32(src, field);
                int kind = BitConverter.ToInt32(src, header) & 127;
                Put32(dst, field, (uint)cursor);
                Put32(dst, header, (uint)((cursor << 7) | kind));
                for (int v = 0; v < VertexCount; ++v)
                {
                    int from = vb + old + (v < 4 ? v * width : 0);
                    Buffer.BlockCopy(src, from, dst, vb + cursor, width);
                    cursor += width;
                }
            }
            uint flags = BitConverter.ToUInt32(src, Format + 0x138);
            Put32(dst, Format + 0x138, (VertexCount << 10) | (flags & 1023U));
        }

        // Retain the original 1/16 m cell. Round up the bounding radius to
        // binary16 with an extra half-cell diagonal for the curved surface.
        private static uint Radius(byte[] src, int vb, int ib, uint xy, uint z)
        {
            uint[] cell = { xy & 4095, xy >> 12, z };
            double farthest = 0;
            for (int i = 0; i < 4; ++i)
            {
                uint a = BitConverter.ToUInt32(src, vb + 128 + i * 8);
                uint b = BitConverter.ToUInt32(src, vb + 132 + i * 8);
                uint[] q = { a >> 8, ((b & 65535) << 8) | (a & 255), b >> 16 };
                double squared = 0;
                for (int k = 0; k < 3; ++k)
                {
                    double low = BitConverter.ToSingle(src, vb + 96 + k * 4);
                    double step = BitConverter.ToSingle(src, vb + 112 + k * 4);
                    double delta = low + q[k] * step - (cell[k] - 2047.5) / 16;
                    squared += delta * delta;
                }
                farthest = Math.Max(farthest, Math.Sqrt(squared));
            }
            double needed = farthest + Math.Sqrt(3) / 32;
            // The verified source stores a positive normal half. For positive
            // values the bit pattern increases monotonically with the value.
            for (int bits = BitConverter.ToUInt16(src, ib + 14); bits < 0x7c00; ++bits)
            {
                double value = (1024 + (bits & 1023)) * Math.Pow(2, (bits >> 10) - 25);
                if (value >= needed) return (uint)bits;
            }
            throw new InvalidDataException("The screen bounds are out of range.");
        }

        private static void ExpandIndices(byte[] src, byte[] dst, int vb, int old)
        {
            int ib = vb + IndexOffset;
            // As in VISE's mesh writer, omit the flat screen's directional
            // cone so the sides and curved back can be shown from any angle.
            uint xy = BitConverter.ToUInt32(src, old + 20) & 0xffffff;
            uint z = BitConverter.ToUInt32(src, old + 24) & 4095;
            uint counts = (Radius(src, vb, old, xy, z) << 16)
                        | ((PerGroup - 1) << 7) | (PerGroup - 1);
            Put32(dst, ib, 0x80000000U | Groups);
            Put32(dst, ib + 4, Total);
            Put32(dst, ib + 8, Total);
            for (int i = 0; i < Groups; ++i)
            {
                int record = ib + 12 + 16 * i;
                uint first = (uint)(i * PerGroup);
                Put32(dst, record, counts);
                Put32(dst, record + 4, first | (first << 16));
                Put32(dst, record + 8, xy);
                Put32(dst, record + 12, z);
                for (int t = 0; t < PerGroup; ++t)
                    Put32(dst, ib + MeshHeader + 4 * (i * PerGroup + t), (uint)i << 21);
            }
            // Only the first two triangles have area until the mod is active.
            Buffer.BlockCopy(src, old + 28, dst, ib + MeshHeader, 8);
            Buffer.BlockCopy(src, old + 36, dst, ib + MeshHeader + Total * 4, 8);
        }

        private static ulong GeometryId(byte[] data, int vb)
        {
            // VISE hashes the two buffers without the alignment gap between them.
            ulong id = 0xcbf29ce484222325UL;
            for (int i = vb; i < data.Length; ++i)
            {
                if (i >= vb + VertexBytes && i < vb + IndexOffset) continue;
                id = unchecked((id ^ data[i]) * 0x100000001b3UL);
            }
            return id & ~255UL;
        }

        internal static byte[] Expand(byte[] original)
        {
            // A decoded .#dr has the same system and graphics sections but
            // lacks the loose RSC8 wrapper. Accept only this exact resource.
            if (original != null && original.Length == 3312 && Digest(original) == DecodedHash)
            {
                const uint systemBytes = 3024, graphicsBytes = 288;
                const uint sysVersion = 11, gfxVersion = 1;
                byte[] loose = new byte[16 + original.Length];
                Put32(loose, 0, 0x38435352);
                Put32(loose, 4, 0x1f00 | (sysVersion << 4) | gfxVersion);
                Put32(loose, 8, systemBytes | sysVersion);
                Put32(loose, 12, graphicsBytes | gfxVersion);
                Buffer.BlockCopy(original, 0, loose, 16, original.Length);
                original = loose;
            }
            if (original == null || original.Length != 3328 || Digest(original) != SourceHash)
                throw new InvalidDataException("Expected the original uncompressed " + FileName
                    + " or its decoded .#dr from game version 1.0.2.1.");
            int vb = 16 + (BitConverter.ToInt32(original, 8) & 0x7ffffff0);
            int oldIndex = vb + (int)(BitConverter.ToUInt64(original, Index + 24) - GraphicsBase);
            byte[] result = new byte[vb + IndexOffset + IndexBytes];
            Buffer.BlockCopy(original, 0, result, 0, vb);
            ExpandVertices(original, result, vb);
            ExpandIndices(original, result, vb, oldIndex);
            Put32(result, 12, (IndexOffset + IndexBytes) | (BitConverter.ToUInt32(original, 12) & 15U));
            Put32(result, Vertex + 8, VertexBytes / 4);
            Put32(result, Index + 8, IndexBytes / 4);
            Put64(result, Index + 24, GraphicsBase + IndexOffset);
            Put64(result, Descriptor + 8, Groups | ((ulong)Total << 16) | ((ulong)Total << 40));
            Put64(result, Geometry + 48, GeometryId(result, vb));
            if (Digest(result) != ExpandedHash)
                throw new InvalidDataException("The expanded phone screen failed verification.");
            return result;
        }
    }
}
