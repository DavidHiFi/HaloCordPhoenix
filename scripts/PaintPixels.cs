using System;
using System.Runtime.InteropServices;

namespace HaloCord.Smoke
{
    public static class PaintPixels
    {
        private const int Columns = 160;
        private const int Rows = 100;
        private const int TileColumns = 8;
        private const int TileRows = 5;
        private const int RgbMask = 0xffffff;
        private const int EdgeThreshold = 22;

        public sealed class Stats
        {
            public string State = "Read";
            public int Untouched, Contrast, OutsideCenter, ActiveTiles, OuterTiles;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct Rect { public int Left, Top, Right, Bottom; }

        [StructLayout(LayoutKind.Sequential)]
        private struct BitmapInfo
        {
            public uint Size;
            public int Width, Height;
            public ushort Planes, BitCount;
            public uint Compression, SizeImage;
            public int XPelsPerMeter, YPelsPerMeter;
            public uint ColorCount, ImportantColors;
            public uint Color;
        }

        [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
        [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr window, uint flags);
        [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll")] private static extern bool IsHungAppWindow(IntPtr window);
        [DllImport("user32.dll")] private static extern IntPtr MonitorFromWindow(IntPtr window, uint flags);
        [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr window, out Rect rectangle);
        [DllImport("user32.dll")] private static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
        [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(IntPtr window, uint attribute, out uint value, uint size);
        [DllImport("gdi32.dll")] private static extern IntPtr CreateCompatibleDC(IntPtr dc);
        [DllImport("gdi32.dll")] private static extern bool DeleteDC(IntPtr dc);
        [DllImport("gdi32.dll")] private static extern IntPtr CreateDIBSection(IntPtr dc, ref BitmapInfo info, uint use, out IntPtr bytes, IntPtr section, uint offset);
        [DllImport("gdi32.dll")] private static extern IntPtr SelectObject(IntPtr dc, IntPtr bitmap);
        [DllImport("gdi32.dll")] private static extern bool DeleteObject(IntPtr bitmap);
        [DllImport("gdi32.dll")] private static extern bool GdiFlush();

        private static bool OwnedBy(IntPtr window, int processId)
        {
            uint owner;
            return GetWindowThreadProcessId(window, out owner) != 0 &&
                owner == (uint)processId && GetAncestor(window, 2) == window;
        }

        private static bool TryGetClient(IntPtr window, out Rect rectangle)
        {
            rectangle = new Rect();
            uint cloaked;
            const uint DwmCloaked = 14;
            return !IsIconic(window) && IsWindowVisible(window) && !IsHungAppWindow(window) &&
                MonitorFromWindow(window, 0) != IntPtr.Zero &&
                DwmGetWindowAttribute(window, DwmCloaked, out cloaked, sizeof(uint)) == 0 && cloaked == 0 &&
                GetClientRect(window, out rectangle);
        }

        private static int ViewportOffset(int x, int y, int width, int height)
        {
            // Leave out the client rim and top strip that can paint independently of the content.
            int clientX = 3 * width / 100 + (2 * x + 1) * 94 * width / (200 * Columns);
            int clientY = 12 * height / 100 + (2 * y + 1) * 80 * height / (200 * Rows);
            return (clientY * width + clientX) * sizeof(int);
        }

        public static int Sentinel(int x, int y)
        {
            return ((x ^ y) & 1) == 0 ? 0xfa0ff1 : 0x25dc0b;
        }

        private static bool Differs(int first, int second)
        {
            return Math.Abs((first & 255) - (second & 255)) >= EdgeThreshold ||
                Math.Abs(((first >> 8) & 255) - ((second >> 8) & 255)) >= EdgeThreshold ||
                Math.Abs((first >> 16) - (second >> 16)) >= EdgeThreshold;
        }

        public static Stats Measure(Func<int, int, int> readPixel)
        {
            Stats stats = new Stats();
            int[] histogram = new int[4096];
            for (int y = 0; y < Rows; y++)
            {
                for (int x = 0; x < Columns; x++)
                {
                    int rgb = readPixel(x, y) & RgbMask;
                    if (rgb == Sentinel(x, y))
                    {
                        stats.Untouched++;
                        continue;
                    }

                    int bin = ((rgb >> 12) & 0xf00) | ((rgb >> 8) & 0x0f0) | ((rgb >> 4) & 0x00f);
                    histogram[bin]++;
                }
            }

            int mostFrequent = 0;
            for (int bin = 1; bin < histogram.Length; bin++)
            {
                if (histogram[bin] > histogram[mostFrequent]) mostFrequent = bin;
            }

            int centreOfBin = ((mostFrequent & 0xf00) << 12) | ((mostFrequent & 0x0f0) << 8) |
                ((mostFrequent & 0x00f) << 4) | 0x080808;
            int[] edges = new int[TileColumns * TileRows];
            int[] outerEdges = new int[edges.Length];
            for (int y = 0; y < Rows; y++)
            {
                for (int x = 0; x < Columns; x++)
                {
                    int rgb = readPixel(x, y) & RgbMask;
                    if (rgb == Sentinel(x, y)) continue;
                    bool outer = x < 40 || x >= 120 || y < 25 || y >= 75;
                    if (Differs(rgb, centreOfBin))
                    {
                        stats.Contrast++;
                        if (outer) stats.OutsideCenter++;
                    }

                    int left = x > 0 ? readPixel(x - 1, y) & RgbMask : rgb;
                    int above = y > 0 ? readPixel(x, y - 1) & RgbMask : rgb;
                    bool edge = (left != Sentinel(x - 1, y) && Differs(rgb, left)) ||
                        (above != Sentinel(x, y - 1) && Differs(rgb, above));
                    if (!edge) continue;
                    int tile = (y * TileRows / Rows) * TileColumns + (x * TileColumns / Columns);
                    edges[tile]++;
                    if (outer) outerEdges[tile]++;
                }
            }

            for (int tile = 0; tile < edges.Length; tile++)
            {
                if (edges[tile] >= 3) stats.ActiveTiles++;
                if (outerEdges[tile] >= 3) stats.OuterTiles++;
            }
            return stats;
        }

        public static Stats Capture(IntPtr window, int processId)
        {
            if (!OwnedBy(window, processId)) return new Stats { State = "TargetChanged" };
            Rect client;
            if (!TryGetClient(window, out client)) return new Stats { State = "WindowUnavailable" };
            int width = client.Right - client.Left;
            int height = client.Bottom - client.Top;
            if (width < 420 || height < 300 || width > 4096 || height > 4096 || width * height > 6000000)
                return new Stats { State = "WindowUnavailable" };

            IntPtr dc = CreateCompatibleDC(IntPtr.Zero);
            if (dc == IntPtr.Zero) return new Stats { State = "CaptureUnavailable" };
            IntPtr bitmap = IntPtr.Zero;
            IntPtr previous = IntPtr.Zero;
            try
            {
                BitmapInfo info = new BitmapInfo
                {
                    Size = 40, Width = width, Height = -height, Planes = 1, BitCount = 32
                };
                IntPtr bytes;
                bitmap = CreateDIBSection(dc, ref info, 0, out bytes, IntPtr.Zero, 0);
                if (bitmap == IntPtr.Zero || bytes == IntPtr.Zero) return new Stats { State = "CaptureUnavailable" };

                previous = SelectObject(dc, bitmap);
                if (previous == IntPtr.Zero || previous == new IntPtr(-1)) return new Stats { State = "CaptureUnavailable" };

                for (int y = 0; y < Rows; y++)
                {
                    for (int x = 0; x < Columns; x++)
                        Marshal.WriteInt32(bytes, ViewportOffset(x, y, width, height), Sentinel(x, y));
                }

                const uint ClientOnly = 1;
                const uint RenderFullContent = 2;
                if (!OwnedBy(window, processId)) return new Stats { State = "TargetChanged" };
                if (!PrintWindow(window, dc, ClientOnly | RenderFullContent) || !GdiFlush())
                    return new Stats { State = "CaptureUnavailable" };

                if (!OwnedBy(window, processId)) return new Stats { State = "TargetChanged" };
                Rect after;
                if (!TryGetClient(window, out after) || after.Right - after.Left != width || after.Bottom - after.Top != height)
                    return new Stats { State = "WindowUnavailable" };

                // The bitmap lives only in this worker. Return aggregate counts.
                return Measure((x, y) => Marshal.ReadInt32(bytes, ViewportOffset(x, y, width, height)));
            }
            finally
            {
                if (previous != IntPtr.Zero && previous != new IntPtr(-1)) SelectObject(dc, previous);
                DeleteDC(dc);
                if (bitmap != IntPtr.Zero) DeleteObject(bitmap);
            }
        }
    }
}
