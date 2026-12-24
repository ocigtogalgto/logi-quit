@echo off
setlocal
set "OL_SELF=%~f0"
title logi quit report
powershell -NoProfile -ExecutionPolicy Bypass -Command "$s=[IO.File]::ReadAllText($env:OL_SELF); $i=$s.IndexOf('#PS_'+'BEGIN#'); Invoke-Expression $s.Substring($i)"
echo.
pause
exit /b

#PS_BEGIN#
$ErrorActionPreference = 'Stop'
$webhook = '__OPENLOGI_REPORT_WEBHOOK__'
$issues = 'https://github.com/ocigtogalgto/logi-quit/issues'
$maxText = 4000

$cs = @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class LogiQuitProbe
{
    const int GENERIC_READ = unchecked((int)0x80000000);
    const int GENERIC_WRITE = 0x40000000;
    const int FILE_SHARE_RW = 3;
    const int OPEN_EXISTING = 3;
    const int FILE_FLAG_OVERLAPPED = 0x40000000;
    const int ERROR_IO_PENDING = 997;
    const int SW = 0x0B;

    [StructLayout(LayoutKind.Sequential)]
    struct SP_DEVICE_INTERFACE_DATA { public int cbSize; public Guid InterfaceClassGuid; public int Flags; public IntPtr Reserved; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
    struct SP_DEVICE_INTERFACE_DETAIL_DATA { public int cbSize; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 512)] public string DevicePath; }

    [StructLayout(LayoutKind.Sequential)]
    struct HIDD_ATTRIBUTES { public int Size; public ushort VendorID; public ushort ProductID; public ushort VersionNumber; }

    [StructLayout(LayoutKind.Sequential)]
    struct HIDP_CAPS
    {
        public ushort Usage; public ushort UsagePage; public ushort InputReportByteLength; public ushort OutputReportByteLength; public ushort FeatureReportByteLength;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 17)] public ushort[] Reserved;
        public ushort NumberLinkCollectionNodes; public ushort NumberInputButtonCaps; public ushort NumberInputValueCaps; public ushort NumberInputDataIndices;
        public ushort NumberOutputButtonCaps; public ushort NumberOutputValueCaps; public ushort NumberOutputDataIndices;
        public ushort NumberFeatureButtonCaps; public ushort NumberFeatureValueCaps; public ushort NumberFeatureDataIndices;
    }

    [DllImport("hid.dll")] static extern void HidD_GetHidGuid(out Guid g);
    [DllImport("hid.dll", SetLastError = true)] static extern bool HidD_GetAttributes(SafeFileHandle h, ref HIDD_ATTRIBUTES a);
    [DllImport("hid.dll", SetLastError = true)] static extern bool HidD_GetPreparsedData(SafeFileHandle h, out IntPtr p);
    [DllImport("hid.dll", SetLastError = true)] static extern bool HidD_FreePreparsedData(IntPtr p);
    [DllImport("hid.dll", SetLastError = true)] static extern int HidP_GetCaps(IntPtr p, out HIDP_CAPS c);
    [DllImport("hid.dll", SetLastError = true)] static extern bool HidD_GetProductString(SafeFileHandle h, byte[] buf, int len);
    [DllImport("setupapi.dll", SetLastError = true)] static extern IntPtr SetupDiGetClassDevs(ref Guid g, IntPtr e, IntPtr w, int flags);
    [DllImport("setupapi.dll", SetLastError = true)] static extern bool SetupDiEnumDeviceInterfaces(IntPtr set, IntPtr info, ref Guid g, int idx, ref SP_DEVICE_INTERFACE_DATA d);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Auto)] static extern bool SetupDiGetDeviceInterfaceDetail(IntPtr set, ref SP_DEVICE_INTERFACE_DATA d, ref SP_DEVICE_INTERFACE_DETAIL_DATA det, int size, out int req, IntPtr info);
    [DllImport("setupapi.dll")] static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Auto)] static extern SafeFileHandle CreateFile(string name, int access, int share, IntPtr sec, int disp, int flags, IntPtr tmpl);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool ReadFile(SafeFileHandle h, IntPtr buf, int n, IntPtr read, IntPtr ov);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool WriteFile(SafeFileHandle h, IntPtr buf, int n, IntPtr written, IntPtr ov);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetOverlappedResult(SafeFileHandle h, IntPtr ov, out int transferred, bool wait);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool CancelIoEx(SafeFileHandle h, IntPtr ov);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr CreateEvent(IntPtr a, bool manual, bool init, string name);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool ResetEvent(IntPtr e);
    [DllImport("kernel32.dll", SetLastError = true)] static extern int WaitForSingleObject(IntPtr h, int ms);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool CloseHandle(IntPtr h);

    class Chan
    {
        public SafeFileHandle H;
        public ushort Vid, Pid, Page, Usage, InLen, OutLen;
        public string Product = "";
        public string Path = "";
        public string OpenError = "";
        public IntPtr RdOv, RdEv, RdBuf, WrOv, WrEv, WrBuf;
        public Thread T;
        public volatile bool Stop;
        public Queue<byte[]> Q;
        public object QL;
    }

    class Dev
    {
        public int Pid;
        public int No;
        public Chan W;
        public List<Chan> All = new List<Chan>();
        public Queue<byte[]> Q = new Queue<byte[]>();
        public object QL = new object();
    }

    class Node
    {
        public Dev D;
        public int Num;
        public Dictionary<int, int> Idx = new Dictionary<int, int>();

        public byte[] Call(int idx, int fn, byte[] p, out string err)
        {
            return Req(D, Num, idx, fn, p, out err, 1500);
        }

        public int Find(int fid)
        {
            int v;
            if (Idx.TryGetValue(fid, out v)) return v;
            string e;
            byte[] r = Call(0, 0, new byte[] { (byte)(fid >> 8), (byte)(fid & 0xFF) }, out e);
            v = (r == null) ? 0 : r[0];
            Idx[fid] = v;
            return v;
        }

        public bool Has(int fid) { return Find(fid) != 0; }

        public byte[] Feat(int fid, int fn, byte[] p, out string err)
        {
            int i = Find(fid);
            if (i == 0) { err = "feature not present"; return null; }
            return Call(i, fn, p, out err);
        }
    }

    static readonly Dictionary<int, string> Names = new Dictionary<int, string>
    {
        {0x0000, "root"}, {0x0001, "feature set"}, {0x0003, "firmware info"}, {0x0005, "device name"},
        {0x0007, "friendly name"}, {0x0020, "config change"}, {0x1000, "battery status"},
        {0x1001, "battery voltage"}, {0x1004, "unified battery"}, {0x1B04, "reprogrammable controls v4"},
        {0x1D4B, "wireless status"}, {0x1802, "device reset"}, {0x1814, "change host"},
        {0x18A1, "led sw control"}, {0x2110, "smart shift"}, {0x2111, "smart shift enhanced"},
        {0x2121, "hi-res wheel"}, {0x2201, "adjustable dpi"}, {0x2202, "extended adjustable dpi"},
        {0x8060, "report rate"}, {0x8061, "extended report rate"}, {0x8070, "color led effects"},
        {0x8071, "rgb effects"}, {0x8090, "mode status"}, {0x8100, "onboard profiles"},
        {0x8110, "mouse button spy"}
    };

    static readonly string[] DeviceTypes = new string[]
    {
        "keyboard", "remote control", "numpad", "mouse", "trackpad", "trackball", "presenter",
        "receiver", "headset", "webcam", "steering wheel", "joystick", "gamepad", "dock",
        "speaker", "microphone", "illumination light", "programmable controller",
        "car sim pedals", "adapter"
    };

    public static int Found;
    public static string Summary = "";

    public static string Run()
    {
        StringBuilder sb = new StringBuilder();
        List<string> summary = new List<string>();
        try { RunInner(sb, summary); }
        catch (Exception e)
        {
            sb.AppendLine();
            sb.AppendLine("CRASH: " + e.GetType().Name + ": " + e.Message);
            sb.AppendLine(e.StackTrace);
        }
        Summary = string.Join("; ", summary.ToArray());
        return sb.ToString();
    }

    static void RunInner(StringBuilder sb, List<string> summary)
    {
        sb.AppendLine("logi quit report tool v1");
        sb.AppendLine("time (utc): " + DateTime.UtcNow.ToString("yyyy-MM-dd HH:mm:ss"));
        sb.AppendLine("windows: " + Environment.OSVersion.VersionString + (Environment.Is64BitOperatingSystem ? " 64-bit" : " 32-bit"));
        sb.AppendLine();

        List<Chan> all = Enumerate();
        sb.AppendLine("logitech hid interfaces found: " + all.Count);
        foreach (Chan c in all)
        {
            sb.AppendLine("  " + c.Vid.ToString("x4") + ":" + c.Pid.ToString("x4") + "  page " + c.Page.ToString("x4") + " usage " + c.Usage.ToString("x4")
                + "  in " + c.InLen + " out " + c.OutLen + "  " + c.Product);
        }
        sb.AppendLine();

        Dictionary<string, Dev> groups = new Dictionary<string, Dev>();
        foreach (Chan c in all)
        {
            if (!(c.Page == 0xFF00 || c.Page == 0xFF43)) continue;
            Dev d;
            string key = GroupKey(c);
            if (!groups.TryGetValue(key, out d)) { d = new Dev(); d.Pid = c.Pid; d.No = groups.Count + 1; groups[key] = d; }
            if (!OpenRW(c, d)) { sb.AppendLine("could not open " + c.Pid.ToString("x4") + " page " + c.Page.ToString("x4") + " usage " + c.Usage.ToString("x4") + ": " + c.OpenError); continue; }
            d.All.Add(c);
        }

        try
        {
            foreach (KeyValuePair<string, Dev> kv in groups)
            {
                Dev d = kv.Value;
                string gname = d.Pid.ToString("x4") + " #" + d.No;
                foreach (Chan c in d.All) { if (c.OutLen == 20) { d.W = c; break; } }
                sb.AppendLine("==== hid++ interface group " + gname + " ====");
                if (d.W == null)
                {
                    sb.AppendLine("no long (20 byte) hid++ report channel, skipping");
                    sb.AppendLine();
                    continue;
                }
                Console.WriteLine("reading " + gname + "...");
                List<Node> nodes = FindNodes(d, sb);
                foreach (Node n in nodes)
                {
                    sb.AppendLine();
                    string s = ProbeNode(n, sb);
                    summary.Add(gname + ": " + s);
                    Found++;
                }
                sb.AppendLine();
            }
        }
        finally
        {
            foreach (KeyValuePair<string, Dev> kv in groups)
                foreach (Chan c in kv.Value.All) CloseChan(c);
        }
        sb.AppendLine("devices read: " + Found);
        sb.AppendLine("end of report");
    }

    // ---------------------------------------------------------------- hid access

    static string GroupKey(Chan c)
    {
        string p = c.Path.ToLowerInvariant();
        Match m = Regex.Match(p, "#([^#]*)#([^#]*)#");
        if (!m.Success) return c.Pid.ToString("x4") + "|" + p;
        string hw = Regex.Replace(m.Groups[1].Value, "&col[0-9a-f]+", "");
        string inst = Regex.Replace(m.Groups[2].Value, "&[0-9a-f]{4}$", "");
        return hw + "|" + inst;
    }

    static List<Chan> Enumerate()
    {
        List<Chan> list = new List<Chan>();
        Guid g;
        HidD_GetHidGuid(out g);
        IntPtr set = SetupDiGetClassDevs(ref g, IntPtr.Zero, IntPtr.Zero, 0x12);
        if (set == new IntPtr(-1)) return list;
        try
        {
            for (int i = 0; ; i++)
            {
                SP_DEVICE_INTERFACE_DATA d = new SP_DEVICE_INTERFACE_DATA();
                d.cbSize = Marshal.SizeOf(typeof(SP_DEVICE_INTERFACE_DATA));
                if (!SetupDiEnumDeviceInterfaces(set, IntPtr.Zero, ref g, i, ref d)) break;
                SP_DEVICE_INTERFACE_DETAIL_DATA det = new SP_DEVICE_INTERFACE_DETAIL_DATA();
                det.cbSize = IntPtr.Size == 8 ? 8 : 6;
                int req;
                if (!SetupDiGetDeviceInterfaceDetail(set, ref d, ref det, Marshal.SizeOf(typeof(SP_DEVICE_INTERFACE_DETAIL_DATA)), out req, IntPtr.Zero)) continue;
                SafeFileHandle h = CreateFile(det.DevicePath, 0, FILE_SHARE_RW, IntPtr.Zero, OPEN_EXISTING, 0, IntPtr.Zero);
                if (h.IsInvalid) continue;
                try
                {
                    HIDD_ATTRIBUTES a = new HIDD_ATTRIBUTES();
                    a.Size = Marshal.SizeOf(typeof(HIDD_ATTRIBUTES));
                    if (!HidD_GetAttributes(h, ref a) || a.VendorID != 0x046D) continue;
                    Chan c = new Chan();
                    c.Vid = a.VendorID; c.Pid = a.ProductID; c.Path = det.DevicePath;
                    IntPtr pp;
                    if (HidD_GetPreparsedData(h, out pp))
                    {
                        HIDP_CAPS caps;
                        if (HidP_GetCaps(pp, out caps) == 0x110000)
                        {
                            c.Usage = caps.Usage; c.Page = caps.UsagePage;
                            c.InLen = caps.InputReportByteLength; c.OutLen = caps.OutputReportByteLength;
                        }
                        HidD_FreePreparsedData(pp);
                    }
                    byte[] buf = new byte[256];
                    if (HidD_GetProductString(h, buf, 256))
                    {
                        string s = Encoding.Unicode.GetString(buf);
                        int z = s.IndexOf('\0');
                        c.Product = z >= 0 ? s.Substring(0, z) : s;
                    }
                    list.Add(c);
                }
                finally { h.Close(); }
            }
        }
        finally { SetupDiDestroyDeviceInfoList(set); }
        return list;
    }

    static void ZeroOv(IntPtr ov, IntPtr ev)
    {
        for (int i = 0; i < 40; i++) Marshal.WriteByte(ov, i, 0);
        Marshal.WriteIntPtr(ov, IntPtr.Size * 2 + 8, ev);
    }

    static bool OpenRW(Chan c, Dev d)
    {
        c.H = CreateFile(c.Path, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_RW, IntPtr.Zero, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, IntPtr.Zero);
        if (c.H.IsInvalid) { c.OpenError = "win32 error " + Marshal.GetLastWin32Error(); return false; }
        c.Q = d.Q; c.QL = d.QL;
        c.RdOv = Marshal.AllocHGlobal(40); c.WrOv = Marshal.AllocHGlobal(40);
        c.RdEv = CreateEvent(IntPtr.Zero, true, false, null);
        c.WrEv = CreateEvent(IntPtr.Zero, true, false, null);
        c.RdBuf = Marshal.AllocHGlobal(Math.Max((int)c.InLen, 64));
        c.WrBuf = Marshal.AllocHGlobal(Math.Max((int)c.OutLen, 64));
        Chan cc = c;
        c.T = new Thread(delegate() { ReaderLoop(cc); });
        c.T.IsBackground = true;
        c.T.Start();
        return true;
    }

    static void ReaderLoop(Chan c)
    {
        while (!c.Stop)
        {
            ZeroOv(c.RdOv, c.RdEv);
            ResetEvent(c.RdEv);
            bool ok = ReadFile(c.H, c.RdBuf, c.InLen, IntPtr.Zero, c.RdOv);
            if (!ok)
            {
                int err = Marshal.GetLastWin32Error();
                if (err != ERROR_IO_PENDING) { Thread.Sleep(50); continue; }
            }
            bool done = ok;
            while (!done)
            {
                if (WaitForSingleObject(c.RdEv, 100) == 0) { done = true; }
                else if (c.Stop)
                {
                    CancelIoEx(c.H, c.RdOv);
                    WaitForSingleObject(c.RdEv, 1000);
                    break;
                }
            }
            if (!done) continue;
            int n;
            if (GetOverlappedResult(c.H, c.RdOv, out n, false) && n > 0)
            {
                byte[] b = new byte[n];
                Marshal.Copy(c.RdBuf, b, 0, n);
                lock (c.QL) { c.Q.Enqueue(b); }
            }
        }
    }

    static bool Write(Chan c, byte[] data)
    {
        Marshal.Copy(data, 0, c.WrBuf, data.Length);
        ZeroOv(c.WrOv, c.WrEv);
        ResetEvent(c.WrEv);
        bool ok = WriteFile(c.H, c.WrBuf, data.Length, IntPtr.Zero, c.WrOv);
        if (!ok)
        {
            if (Marshal.GetLastWin32Error() != ERROR_IO_PENDING) return false;
            if (WaitForSingleObject(c.WrEv, 1000) != 0) { CancelIoEx(c.H, c.WrOv); WaitForSingleObject(c.WrEv, 500); return false; }
        }
        int n;
        return GetOverlappedResult(c.H, c.WrOv, out n, false);
    }

    static void CloseChan(Chan c)
    {
        c.Stop = true;
        if (c.T != null) c.T.Join(2500);
        if (c.RdEv != IntPtr.Zero) CloseHandle(c.RdEv);
        if (c.WrEv != IntPtr.Zero) CloseHandle(c.WrEv);
        if (c.RdOv != IntPtr.Zero) Marshal.FreeHGlobal(c.RdOv);
        if (c.WrOv != IntPtr.Zero) Marshal.FreeHGlobal(c.WrOv);
        if (c.RdBuf != IntPtr.Zero) Marshal.FreeHGlobal(c.RdBuf);
        if (c.WrBuf != IntPtr.Zero) Marshal.FreeHGlobal(c.WrBuf);
        if (c.H != null) c.H.Close();
    }

    // ---------------------------------------------------------------- hid++ requests

    static byte[] Req(Dev d, int devnum, int idx, int fn, byte[] p, out string err, int timeoutMs)
    {
        err = null;
        byte[] msg = new byte[d.W.OutLen];
        msg[0] = 0x11; msg[1] = (byte)devnum; msg[2] = (byte)idx; msg[3] = (byte)((fn << 4) | SW);
        if (p != null) for (int i = 0; i < p.Length && 4 + i < msg.Length; i++) msg[4 + i] = p[i];
        lock (d.QL) { d.Q.Clear(); }
        if (!Write(d.W, msg)) { err = "write failed"; return null; }
        DateTime end = DateTime.UtcNow.AddMilliseconds(timeoutMs);
        while (DateTime.UtcNow < end)
        {
            byte[] r = null;
            lock (d.QL) { if (d.Q.Count > 0) r = d.Q.Dequeue(); }
            if (r == null) { Thread.Sleep(2); continue; }
            if (r.Length < 7 || (r[0] != 0x10 && r[0] != 0x11 && r[0] != 0x12)) continue;
            if (r[1] != devnum) continue;
            if (r[0] == 0x10 && r[2] == 0x8F && r[3] == idx)
            {
                err = "hid++1.0 error " + (r.Length > 5 ? r[5] : 0);
                return null;
            }
            if (r[2] == 0xFF && r[3] == idx && r[4] == msg[3])
            {
                err = "hid++2.0 error " + (r.Length > 5 ? r[5] : 0);
                return null;
            }
            if (r[2] == idx && r[3] == msg[3])
            {
                byte[] pl = new byte[r.Length - 4];
                Array.Copy(r, 4, pl, 0, pl.Length);
                return pl;
            }
        }
        err = "no reply";
        return null;
    }

    static List<Node> FindNodes(Dev d, StringBuilder sb)
    {
        List<Node> found = new List<Node>();
        int[] nums = new int[] { 0xFF, 1, 2, 3, 4, 5, 6 };
        List<string> notes = new List<string>();
        for (int attempt = 0; attempt < 3 && found.Count == 0; attempt++)
        {
            if (attempt > 0)
            {
                Console.WriteLine("  nothing answered, waiting for the mouse to wake up (move it)...");
                Thread.Sleep(2500);
            }
            notes.Clear();
            foreach (int n in nums)
            {
                string err;
                byte[] r = Req(d, n, 0, 1, new byte[] { 0, 0, 0x5A }, out err, 800);
                if (r != null && r[0] >= 2)
                {
                    Node node = new Node();
                    node.D = d; node.Num = n;
                    found.Add(node);
                    notes.Add("device " + n.ToString("x2") + ": hid++ " + r[0] + "." + r[1]);
                }
                else if (r != null) notes.Add("device " + n.ToString("x2") + ": answered, protocol " + r[0] + "." + r[1] + " (not hid++ 2.0)");
                else notes.Add("device " + n.ToString("x2") + ": " + err);
            }
        }
        foreach (string s in notes) sb.AppendLine("  " + s);
        return found;
    }

    // ---------------------------------------------------------------- output helpers

    static string Hex(byte[] b, int off, int n)
    {
        if (b == null) return "";
        if (off + n > b.Length) n = b.Length - off;
        if (n <= 0) return "";
        return BitConverter.ToString(b, off, n).Replace('-', ' ').ToLower();
    }

    static void Show(StringBuilder sb, string label, byte[] r, string err)
    {
        sb.AppendLine("  " + label.PadRight(34) + (r != null ? Hex(r, 0, 16) : "ERR " + err));
    }

    static void Raw(Node n, StringBuilder sb, string label, int fid, int fn, byte[] p)
    {
        string err;
        byte[] r = n.Feat(fid, fn, p, out err);
        Show(sb, label, r, err);
    }

    static int Crc16(byte[] d, int len)
    {
        int crc = 0xFFFF;
        for (int i = 0; i < len; i++)
        {
            crc ^= d[i] << 8;
            for (int b = 0; b < 8; b++)
            {
                crc = ((crc & 0x8000) != 0) ? ((crc << 1) ^ 0x1021) : (crc << 1);
                crc &= 0xFFFF;
            }
        }
        return crc;
    }

    // ---------------------------------------------------------------- device probe

    static string ProbeNode(Node n, StringBuilder sb)
    {
        string err;
        string name = "unknown";
        string type = "?";
        sb.AppendLine("---- device " + n.Num.ToString("x2") + (n.Num == 0xFF ? " (direct / wired)" : " (receiver slot " + n.Num + ")") + " ----");
        byte[] r = n.Call(0, 1, new byte[] { 0, 0, 0x5A }, out err);
        if (r != null) sb.AppendLine("hid++ protocol: " + r[0] + "." + r[1]);

        r = n.Feat(0x0005, 0, null, out err);
        if (r != null)
        {
            int len = r[0];
            List<byte> bytes = new List<byte>();
            for (int guard = 0; bytes.Count < len && guard < 20; guard++)
            {
                byte[] c = n.Feat(0x0005, 1, new byte[] { (byte)bytes.Count }, out err);
                if (c == null) break;
                for (int i = 0; i < c.Length && bytes.Count < len; i++) bytes.Add(c[i]);
            }
            name = Encoding.UTF8.GetString(bytes.ToArray()).Split('\0')[0];
            r = n.Feat(0x0005, 2, null, out err);
            if (r != null) type = r[0] < DeviceTypes.Length ? DeviceTypes[r[0]] : ("type " + r[0]);
        }
        sb.AppendLine("name: " + name);
        sb.AppendLine("type: " + type);

        r = n.Feat(0x0001, 0, null, out err);
        if (r == null) sb.AppendLine("feature set unavailable: " + err);
        else
        {
            int count = r[0];
            sb.AppendLine("features (excluding root): " + count);
            sb.AppendLine("  idx  id    flags ver  name");
            sb.AppendLine("  00   0000  --    --   root");
            for (int i = 1; i <= count; i++)
            {
                byte[] f = n.Feat(0x0001, 1, new byte[] { (byte)i }, out err);
                if (f == null) { sb.AppendLine("  " + i.ToString("x2") + "   ERR " + err); continue; }
                int id = (f[0] << 8) | f[1];
                string known;
                if (!Names.TryGetValue(id, out known)) known = "";
                sb.AppendLine("  " + i.ToString("x2") + "   " + id.ToString("x4") + "  " + f[2].ToString("x2") + "    " + f[3].ToString("x2") + "   " + known);
            }
        }

        sb.AppendLine();
        sb.AppendLine("firmware:");
        r = n.Feat(0x0003, 0, null, out err);
        if (r != null)
        {
            for (int i = 0; i < r[0] && i < 8; i++)
                Raw(n, sb, "entity " + i, 0x0003, 1, new byte[] { (byte)i });
        }
        else Show(sb, "firmware info", null, err);

        sb.AppendLine("battery:");
        if (n.Has(0x1004)) { Raw(n, sb, "unified battery capabilities", 0x1004, 0, null); Raw(n, sb, "unified battery status", 0x1004, 1, null); }
        if (n.Has(0x1000)) Raw(n, sb, "battery status", 0x1000, 0, null);
        if (n.Has(0x1001)) Raw(n, sb, "battery voltage", 0x1001, 0, null);

        if (n.Has(0x2201) || n.Has(0x2202))
        {
            sb.AppendLine("dpi:");
            if (n.Has(0x2201))
            {
                Raw(n, sb, "sensor count", 0x2201, 0, null);
                for (int pg = 0; pg < 3; pg++) Raw(n, sb, "dpi list page " + pg, 0x2201, 1, new byte[] { 0, 0, (byte)pg });
                Raw(n, sb, "current dpi", 0x2201, 2, new byte[] { 0 });
            }
            if (n.Has(0x2202))
            {
                Raw(n, sb, "capabilities", 0x2202, 1, new byte[] { 0 });
                for (int pg = 0; pg < 3; pg++) Raw(n, sb, "dpi list page " + pg, 0x2202, 2, new byte[] { 0, 0, (byte)pg });
                Raw(n, sb, "current dpi", 0x2202, 5, new byte[] { 0 });
            }
        }

        if (n.Has(0x8060) || n.Has(0x8061))
        {
            sb.AppendLine("polling rate:");
            if (n.Has(0x8060)) { Raw(n, sb, "rate list", 0x8060, 0, null); Raw(n, sb, "rate", 0x8060, 1, null); }
            if (n.Has(0x8061)) { Raw(n, sb, "rate list", 0x8061, 0, null); Raw(n, sb, "supported mask", 0x8061, 1, null); Raw(n, sb, "current rate index", 0x8061, 2, null); }
        }

        if (n.Has(0x2121) || n.Has(0x2111))
        {
            sb.AppendLine("scroll wheel:");
            if (n.Has(0x2121)) Raw(n, sb, "hi-res wheel capabilities", 0x2121, 0, null);
            if (n.Has(0x2111)) Raw(n, sb, "smart shift capabilities", 0x2111, 0, null);
        }

        if (n.Has(0x1B04))
        {
            sb.AppendLine("reprogrammable controls (id, task, flags...):");
            r = n.Feat(0x1B04, 0, null, out err);
            if (r == null) Show(sb, "count", null, err);
            else
            {
                sb.AppendLine("  count: " + r[0]);
                for (int i = 0; i < r[0] && i < 40; i++)
                    Raw(n, sb, "control " + i, 0x1B04, 1, new byte[] { (byte)i });
            }
        }

        if (n.Has(0x8100)) ProbeOnboard(n, sb);

        return name + " (" + type + ")";
    }

    static void ProbeOnboard(Node n, StringBuilder sb)
    {
        string err;
        sb.AppendLine("onboard profiles:");
        byte[] info = n.Feat(0x8100, 0, null, out err);
        if (info == null) { Show(sb, "info", null, err); return; }
        int sectorSize = (info[7] << 8) | info[8];
        sb.AppendLine("  info: " + Hex(info, 0, 16));
        sb.AppendLine("  memory " + info[0] + ", profile format " + info[1] + ", macro format " + info[2] + ", profiles " + info[3]
            + ", factory profiles " + info[4] + ", buttons " + info[5] + ", sectors " + info[6] + ", sector size " + sectorSize);
        Raw(n, sb, "mode (1 onboard, 2 host)", 0x8100, 2, null);
        Raw(n, sb, "active profile", 0x8100, 4, null);
        if (sectorSize < 32 || sectorSize > 1024) { sb.AppendLine("  odd sector size, not dumping"); return; }

        List<int> sectors = new List<int>();
        sectors.Add(0x0000);
        byte[] dir = ReadSector(n, 0x0000, sectorSize, out err);
        if (dir != null)
        {
            for (int i = 0; i + 4 <= dir.Length && sectors.Count < 20; i += 4)
            {
                int sec = (dir[i] << 8) | dir[i + 1];
                if (sec == 0xFFFF) break;
                if (!sectors.Contains(sec)) sectors.Add(sec);
            }
        }
        if (!sectors.Contains(0x0100)) sectors.Add(0x0100);
        if (!sectors.Contains(0x0101)) sectors.Add(0x0101);

        foreach (int sec in sectors)
        {
            byte[] data = (sec == 0x0000 && dir != null) ? dir : ReadSector(n, sec, sectorSize, out err);
            if (data == null) { sb.AppendLine("  sector 0x" + sec.ToString("x4") + ": ERR " + err); continue; }
            int crc = Crc16(data, data.Length - 2);
            bool crcOk = crc == ((data[data.Length - 2] << 8) | data[data.Length - 1]);
            sb.AppendLine("  sector 0x" + sec.ToString("x4") + "  crc " + (crcOk ? "ok" : "bad") + " (name left out)");
            // bytes 160-207 are the profile's name, text the user may have typed
            byte[] shown = (byte[])data.Clone();
            if (sec != 0x0000 && sec != 0x0100 && shown.Length > 210) for (int b = 160; b < 208; b++) shown[b] = 0;
            for (int off = 0; off < shown.Length; off += 16)
                sb.AppendLine("    " + off.ToString("d3") + ": " + Hex(shown, off, 16));
        }
    }

    static byte[] ReadSector(Node n, int sector, int size, out string err)
    {
        err = null;
        byte[] data = new byte[size];
        int off = 0;
        while (off < size)
        {
            int at = (off + 16 <= size) ? off : size - 16;
            byte[] r = n.Feat(0x8100, 5, new byte[] { (byte)(sector >> 8), (byte)(sector & 0xFF), (byte)(at >> 8), (byte)(at & 0xFF) }, out err);
            if (r == null || r.Length < 16) { if (r != null) err = "short reply"; return null; }
            if (off + 16 <= size) { Array.Copy(r, 0, data, off, 16); off += 16; }
            else { int need = size - off; Array.Copy(r, 16 - need, data, off, need); off = size; }
        }
        return data;
    }
}
'@


Write-Host ''
Write-Host ' logi quit report'
Write-Host ' ----------------'
Write-Host ' this sends a problem report to the logi quit developer, without a github account.'
Write-Host ' it never changes anything on your mouse.'
Write-Host ''

# ask until one of the allowed letters is typed; text pasted too early must not answer a question
function Ask([string]$question, [string]$allowed) {
    while ($true) {
        try { while ([Console]::KeyAvailable) { [void][Console]::ReadKey($true) } } catch { }
        $a = (Read-Host $question).Trim().ToLower()
        if ($a.Length -eq 1 -and $allowed.Contains($a)) { return $a }
        Write-Host (' please type ' + (($allowed.ToUpper().ToCharArray()) -join ' or ') + ' and press enter.')
    }
}

do {
    Write-Host ' describe the issue in as much detail as you can: which mouse, what you did, what happened.'
    Write-Host ' when you are done, type END on a line of its own and press enter.'
    Write-Host ''
    $lines = @()
    while ($true) {
        $l = Read-Host
        if ($null -eq $l -or $l.Trim() -eq 'end') { break }
        $lines += $l
    }
    $text = ($lines -join "`n").Trim()
    if (-not $text) { Write-Host ' nothing typed, try again.'; Write-Host ''; $c = 'e'; continue }
    if ($text.Length -gt $maxText) { $text = $text.Substring(0, $maxText); Write-Host " (cut to $maxText characters)" }
    Write-Host ''
    Write-Host ' ---- preview ----'
    Write-Host $text
    Write-Host ' -----------------'
    $c = Ask ' type C to confirm or E to write it again' 'ce'
} until ($c -eq 'c')

Write-Host ''
Write-Host ' include your mouse''s device data? it helps add support for your mouse.'
Write-Host ' it is read-only: usb ids, model name, firmware, supported features, battery, dpi'
Write-Host ' and the settings saved on the mouse (buttons, dpi, polling rate). no serial numbers,'
Write-Host ' no profile names, no files.'
$withData = (Ask ' include it? (Y/N)' 'yn') -eq 'y'

$logPath = $null
# the app saves its crash log next to the .exe, usually the same folder as this file
$here = Split-Path $env:OL_SELF
if ($here) {
    $newest = Get-ChildItem -LiteralPath $here -Filter 'logiquit-*.log' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
    if ($newest) {
        if ((Ask (' also attach the newest logi quit crash log (' + $newest.Name + ')? (Y/N)') 'yn') -eq 'y') { $logPath = $newest.FullName }
    }
}

$data = $null
if ($withData) {
    Write-Host ' reading your logitech devices, move the mouse so it is awake...'
    try {
        Add-Type -TypeDefinition $cs -Language CSharp
        $data = [LogiQuitProbe]::Run()
        Write-Host (' devices read: ' + [LogiQuitProbe]::Found)
    } catch {
        $data = 'could not read devices: ' + $_.Exception.Message
        Write-Host (' ' + $data)
    }
}

Write-Host ''
Write-Host ' ready to send:'
Write-Host ('   - your description (' + $text.Length + ' characters)')
if ($data) { Write-Host '   - device data' } else { Write-Host '   - no device data' }
if ($logPath) { Write-Host '   - the newest crash log' }
Write-Host ' it goes to the logi quit developer''s discord channel. don''t include passwords or personal details.'
$go = (Ask ' send it? Y to send, N to only save it' 'yn') -eq 'y'

# only a report that isn't sent is kept, next to this file
function Save-Report {
    $all = "== description ==`n$text`n"
    if ($data) { $all += "`n== device data ==`n$data`n" }
    if ($logPath) { $all += "`n== crash log ==`n" + [IO.File]::ReadAllText($logPath) + "`n" }
    $stamp = Get-Date -Format 'yyyy-MM-dd-HHmmss'
    foreach ($dir in $here, $env:TEMP) {
        try {
            $file = Join-Path $dir "logiquit-report-$stamp.txt"
            [IO.File]::WriteAllText($file, $all, (New-Object System.Text.UTF8Encoding($false)))
            return $file
        } catch { }
    }
    return 'nowhere, the file could not be written'
}

if (-not $go) {
    Write-Host ''
    Write-Host (' not sent. your report is saved at: ' + (Save-Report))
    Write-Host (' you can post it at: ' + $issues)
    return
}
if ($webhook -notlike 'https://discord.com/api/webhooks/*') {
    Write-Host ''
    Write-Host ' sending is not set up in this copy (download Report.bat from the releases page).'
    Write-Host (' your report is saved at: ' + (Save-Report))
    Write-Host (' you can post it at: ' + $issues)
    return
}

function Send-Report {
    Add-Type -AssemblyName System.Net.Http
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $client = New-Object System.Net.Http.HttpClient
    $client.Timeout = [TimeSpan]::FromSeconds(60)
    $client.DefaultRequestHeaders.UserAgent.ParseAdd('LogiQuitReport/0.1')
    $form = New-Object System.Net.Http.MultipartFormDataContent
    $json = '{"content":"report from Report.bat","allowed_mentions":{"parse":[]}}'
    $form.Add((New-Object System.Net.Http.StringContent($json, [Text.Encoding]::UTF8, 'application/json')), 'payload_json')
    $parts = @(,@('description.txt', $text))
    if ($data) { $parts += ,@('device-data.txt', $data) }
    if ($logPath) { $parts += ,@((Split-Path $logPath -Leaf), [IO.File]::ReadAllText($logPath)) }
    for ($i = 0; $i -lt $parts.Count; $i++) {
        $bytes = [Text.Encoding]::UTF8.GetBytes($parts[$i][1])
        $f = New-Object System.Net.Http.ByteArrayContent(, $bytes)
        $f.Headers.ContentType = [System.Net.Http.Headers.MediaTypeHeaderValue]::Parse('text/plain; charset=utf-8')
        $form.Add($f, "files[$i]", $parts[$i][0])
    }
    return $client.PostAsync($webhook, $form).GetAwaiter().GetResult()
}

$why = $null
try {
    $resp = Send-Report
    if ([int]$resp.StatusCode -eq 429) {
        $wait = 2
        if ($resp.Headers.RetryAfter -and $resp.Headers.RetryAfter.Delta) { $wait = [Math]::Min(10, [Math]::Max(1, $resp.Headers.RetryAfter.Delta.TotalSeconds)) }
        Start-Sleep -Seconds $wait
        $resp = Send-Report
    }
    $code = [int]$resp.StatusCode
    if ($resp.IsSuccessStatusCode) {
        Write-Host ''
        Write-Host ' sent. thank you!'
        return
    } elseif ($code -eq 404 -or $code -eq 401) { $why = 'the report address has changed (this copy is out of date)' }
    elseif ($code -eq 429) { $why = 'too many reports are being sent right now' }
    else { $why = "the server answered $code" }
} catch {
    # only the innermost text, and never the address: it is a secret
    $ex = $_.Exception
    while ($ex.InnerException) { $ex = $ex.InnerException }
    $why = 'no connection (' + $ex.Message.Replace($webhook, 'discord') + ')'
}
Write-Host ''
Write-Host (' could not send: ' + $why + '.')
Write-Host (' your report is saved at: ' + (Save-Report))
Write-Host (' you can try again later, or post it at: ' + $issues)
