// Reads what processes use straight from Windows. Shared by benchmark.ps1 and startup.ps1.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;

public class Proc { public int Id, Parent, Threads; public string Name; public long Created, Cpu, PrivateWorkingSet, Io; }

public class Usage {
    public double Seconds, Interval, Cpu, MemoryMb, Gpu, GpuMemoryMb, IoKb;
    public int Processes, Threads;
}

public static class Probe {
    [DllImport("ntdll.dll")] static extern int NtQuerySystemInformation(int cls, IntPtr buffer, int size, out int needed);
    [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhOpenQueryW(string source, IntPtr user, out IntPtr query);
    [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhAddEnglishCounterW(IntPtr query, string path, IntPtr user, out IntPtr counter);
    [DllImport("pdh.dll")] static extern uint PdhCollectQueryData(IntPtr query);
    [DllImport("pdh.dll", CharSet = CharSet.Unicode)] static extern uint PdhGetRawCounterArrayW(IntPtr counter, ref int size, out int count, IntPtr items);

    static IntPtr query, engine, video;

    // Every process in one call: SYSTEM_PROCESS_INFORMATION, 64-bit layout.
    public static List<Proc> All() {
        int size = 4 << 20, needed;
        IntPtr b = Marshal.AllocHGlobal(size);
        try {
            while (NtQuerySystemInformation(5, b, size, out needed) != 0) { size *= 2; b = Marshal.ReAllocHGlobal(b, (IntPtr)size); }
            var list = new List<Proc>();
            long at = b.ToInt64();
            while (true) {
                IntPtr p = (IntPtr)at;
                int len = Marshal.ReadInt16(p, 0x38);
                IntPtr text = Marshal.ReadIntPtr(p, 0x40);
                list.Add(new Proc {
                    Threads = Marshal.ReadInt32(p, 0x04),
                    PrivateWorkingSet = Marshal.ReadInt64(p, 0x08),
                    Created = Marshal.ReadInt64(p, 0x20),
                    Cpu = Marshal.ReadInt64(p, 0x28) + Marshal.ReadInt64(p, 0x30),
                    Name = text == IntPtr.Zero ? "" : Marshal.PtrToStringUni(text, len / 2),
                    Id = Marshal.ReadIntPtr(p, 0x50).ToInt32(),
                    Parent = Marshal.ReadIntPtr(p, 0x58).ToInt32(),
                    Io = Marshal.ReadInt64(p, 0xE8) + Marshal.ReadInt64(p, 0xF0)
                });
                int next = Marshal.ReadInt32(p, 0);
                if (next == 0) return list;
                at += next;
            }
        } finally { Marshal.FreeHGlobal(b); }
    }

    // The named processes and everything they started.
    public static Dictionary<int, Proc> Tree(string exe) {
        var all = All();
        var tree = new Dictionary<int, Proc>();
        foreach (var p in all) if (p.Name.Equals(exe, StringComparison.OrdinalIgnoreCase)) tree[p.Id] = p;
        for (bool grew = tree.Count > 0; grew; ) {
            grew = false;
            foreach (var p in all) {
                Proc parent;
                // Process ids are used again: a real child is never older than its parent.
                if (!tree.ContainsKey(p.Id) && tree.TryGetValue(p.Parent, out parent) && p.Created >= parent.Created) { tree[p.Id] = p; grew = true; }
            }
        }
        return tree;
    }

    static Dictionary<string, long> Raw(IntPtr counter) {
        var d = new Dictionary<string, long>();
        int size = 0, count;
        PdhGetRawCounterArrayW(counter, ref size, out count, IntPtr.Zero);
        if (size == 0) return d;
        IntPtr b = Marshal.AllocHGlobal(size);
        try {
            if (PdhGetRawCounterArrayW(counter, ref size, out count, b) != 0) return d;
            for (int i = 0; i < count; i++) {          // name, then PDH_RAW_COUNTER
                IntPtr p = (IntPtr)(b.ToInt64() + i * 48L);
                string name = Marshal.PtrToStringUni(Marshal.ReadIntPtr(p));
                long had; d.TryGetValue(name, out had);
                d[name] = had + Marshal.ReadInt64(p, 24);
            }
        } finally { Marshal.FreeHGlobal(b); }
        return d;
    }

    static int Pid(string name) {
        int end = name.IndexOf('_', 4), pid;
        return name.StartsWith("pid_") && end > 0 && int.TryParse(name.Substring(4, end - 4), out pid) ? pid : -1;
    }

    static void Collect() {
        if (query == IntPtr.Zero) {
            PdhOpenQueryW(null, IntPtr.Zero, out query);
            uint a = PdhAddEnglishCounterW(query, @"\GPU Engine(*)\Utilization Percentage", IntPtr.Zero, out engine);
            uint c = PdhAddEnglishCounterW(query, @"\GPU Process Memory(*)\Dedicated Usage", IntPtr.Zero, out video);
            if (a != 0 || c != 0) throw new Exception("GPU counters are not available: " + a.ToString("X") + " " + c.ToString("X"));
        }
        PdhCollectQueryData(query);
    }

    // One row per second. CPU, GPU and I/O are the growth of running totals, so nothing between two rows is missed.
    public static List<Usage> Measure(string exe, int seconds) {
        var rows = new List<Usage>();
        var clock = Stopwatch.StartNew();
        Collect();
        var before = Tree(exe); var gpu = Raw(engine); double last = clock.Elapsed.TotalSeconds, begin = last;
        while (last - begin < seconds) {
            System.Threading.Thread.Sleep(1000);
            Collect();
            var now = Tree(exe); var gpuNow = Raw(engine); double t = clock.Elapsed.TotalSeconds, dt = t - last;
            if (now.Count == 0) throw new Exception(exe + " is not running");
            var u = new Usage { Seconds = t - begin, Interval = dt, Processes = now.Count };
            foreach (var p in now.Values) {
                Proc old; before.TryGetValue(p.Id, out old);
                u.Cpu += (p.Cpu - (old == null ? 0 : old.Cpu)) / 1e7 / dt / Environment.ProcessorCount * 100;
                u.IoKb += (p.Io - (old == null ? 0 : old.Io)) / 1024.0 / dt;
                u.MemoryMb += p.PrivateWorkingSet / 1048576.0;
                u.Threads += p.Threads;
            }
            var types = new Dictionary<string, double>();
            foreach (var e in gpuNow) if (now.ContainsKey(Pid(e.Key))) {
                long old; gpu.TryGetValue(e.Key, out old);
                string type = e.Key.Substring(e.Key.IndexOf("engtype_") + 8);
                double sum; types.TryGetValue(type, out sum);
                types[type] = sum + Math.Max(0, e.Value - old) / 1e7 / dt * 100;
            }
            foreach (var v in types.Values) u.Gpu = Math.Max(u.Gpu, v);
            foreach (var e in Raw(video)) if (now.ContainsKey(Pid(e.Key))) u.GpuMemoryMb += e.Value / 1048576.0;
            rows.Add(u);
            before = now; gpu = gpuNow; last = t;
        }
        return rows;
    }

    // Startup: windows and what they show
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
    [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);
    [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
    [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr dc, int[] info, uint use, out IntPtr bits, IntPtr sec, uint off);
    [DllImport("gdi32.dll")] static extern int SetStretchBltMode(IntPtr dc, int mode);
    [DllImport("gdi32.dll")] static extern bool StretchBlt(IntPtr d, int x, int y, int w, int h, IntPtr s, int sx, int sy, int sw, int sh, uint op);

    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h, EnumProc p, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint flags);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);

    const int W = 160, H = 90;

    // What the error dialogs of the last start said, and where they are on screen.
    public static List<string> DialogTexts = new List<string>();
    public static IntPtr LastDialog;

    static string Text(IntPtr h) { var s = new StringBuilder(512); GetWindowTextW(h, s, 512); return s.ToString().Trim(); }

    static void Note(IntPtr dialog) {
        var parts = new List<string> { Text(dialog) };
        EnumChildWindows(dialog, (h, l) => { var t = Text(h); if (t != "") parts.Add(t); return true; }, IntPtr.Zero);
        DialogTexts.Add(string.Join(" | ", parts.ToArray()));
        LastDialog = dialog;
    }

    // Asks the app's own window to close, as its close button does. Its helpers' windows are left to the app.
    public static void Close(string exe) {
        var tree = Tree(exe);
        EnumWindows((h, l) => {
            int pid; GetWindowThreadProcessId(h, out pid);
            Proc p;
            // Only the titled window: apps also have untitled helper windows that must not be closed from outside.
            if (tree.TryGetValue(pid, out p) && p.Name.Equals(exe, StringComparison.OrdinalIgnoreCase) && IsWindowVisible(h) && Text(h) != "") PostMessageW(h, 0x10, IntPtr.Zero, IntPtr.Zero);
            return true;
        }, IntPtr.Zero);
    }

    static byte[] Look(Rect r) {
        IntPtr screen = GetDC(IntPtr.Zero), dc = CreateCompatibleDC(screen), bits;
        IntPtr bmp = CreateDIBSection(dc, new[] { 40, W, -H, 1 | 32 << 16, 0, 0, 0, 0, 0, 0 }, 0, out bits, IntPtr.Zero, 0);
        IntPtr old = SelectObject(dc, bmp);
        SetStretchBltMode(dc, 3);
        StretchBlt(dc, 0, 0, W, H, screen, r.L, r.T, r.R - r.L, r.B - r.T, 0x00CC0020);
        var px = new byte[W * H * 4];
        Marshal.Copy(bits, px, 0, px.Length);
        SelectObject(dc, old); DeleteObject(bmp); DeleteDC(dc); ReleaseDC(IntPtr.Zero, screen);
        return px;
    }

    static double Same(byte[] a, byte[] b) {
        int same = 0;
        for (int i = 0; i < a.Length; i += 4)
            if (Math.Abs(a[i] - b[i]) + Math.Abs(a[i + 1] - b[i + 1]) + Math.Abs(a[i + 2] - b[i + 2]) < 48) same++;
        return same / (double)(W * H);
    }

    // Returns: first window, page drawn (95 % of the window looks as it does at the end and stays so),
    // processor seconds used until then, error dialogs seen. Pictures stay in memory and are thrown away.
    public static double[] Startup(string exe, Stopwatch clock, int seconds) {
        DialogTexts.Clear(); double window = -1; var dialogs = new HashSet<IntPtr>();
        var times = new List<double>(); var looks = new List<byte[]>(); var cpu = new List<double>();
        Rect rect = new Rect();
        while (clock.Elapsed.TotalSeconds < seconds) {
            var tree = Tree(exe);
            bool found = false;
            EnumWindows((h, l) => {
                int pid; GetWindowThreadProcessId(h, out pid);
                if (!tree.ContainsKey(pid) || !IsWindowVisible(h)) return true;
                var c = new StringBuilder(64); GetClassNameW(h, c, 64);
                if (c.ToString() == "#32770") { if (dialogs.Add(h)) Note(h); return true; }
                Rect r; GetWindowRect(h, out r);
                if (r.R - r.L > 500 && r.B - r.T > 400 && r.L > -9999) {
                    if (!found && window < 0) SetWindowPos(h, (IntPtr)(-1), 0, 0, 0, 0, 0x13); // on top of other windows, so that its own picture is read
                    rect = r; found = true;
                }
                return true;
            }, IntPtr.Zero);
            if (found) {
                double t = clock.Elapsed.TotalSeconds;
                if (window < 0) window = t;
                double used = 0; foreach (var p in tree.Values) used += p.Cpu / 1e7;
                times.Add(t); looks.Add(Look(rect)); cpu.Add(used);
            }
            System.Threading.Thread.Sleep(50);
        }
        int done = looks.Count - 1;
        while (done > 0 && Same(looks[done - 1], looks[looks.Count - 1]) >= 0.95) done--;
        return new[] { window, done < 0 ? -1 : times[done], done < 0 ? -1 : cpu[done], dialogs.Count };
    }
}
