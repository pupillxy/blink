using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;
using System.Diagnostics;

public class W {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll", SetLastError = true)] static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lProcessId);
    [DllImport("user32.dll", CharSet = CharSet.Auto)] static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hWnd);

    public static void ListBlink() {
        var list = new List<string>();
        EnumWindows((hWnd, _) => {
            uint wpid = 0;
            GetWindowThreadProcessId(hWnd, out wpid);
            try {
                var p = Process.GetProcessById((int)wpid);
                if (p.ProcessName == "blink") {
                    var sb = new StringBuilder(256);
                    GetWindowText(hWnd, sb, 256);
                    string title = sb.ToString();
                    list.Add(string.Format("{0}|{1}|visible={2}|handle={3}", wpid, title, IsWindowVisible(hWnd), hWnd));
                }
            } catch {}
            return true;
        }, IntPtr.Zero);
        foreach (var s in list) Console.WriteLine(s);
    }
}
