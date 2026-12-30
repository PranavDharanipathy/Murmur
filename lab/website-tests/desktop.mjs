// Pictures of the whole screen, and a window that comes to the front. Only for machines that are thrown away.
import { spawnSync } from "node:child_process";

const run = (program, all, env) => { const r = spawnSync(program, all, { encoding: "utf8", timeout: 60_000, env: { ...process.env, ...env } }); return ((r.stdout || "") + (r.stderr || "")).trim(); };
const shell = (script, env) => run("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], env);

export function picture(file) {
  if (!process.env.CI) return "";
  if (process.platform === "darwin") return run("screencapture", ["-x", file]);
  if (process.platform === "win32") return shell(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $r = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $b = New-Object Drawing.Bitmap $r.Width, $r.Height
    [Drawing.Graphics]::FromImage($b).CopyFromScreen($r.Location, [Drawing.Point]::Empty, $r.Size); $b.Save($env:PICTURE)`, { PICTURE: file });
  return "";
}
// Windows gives a program the front only if it has just had a key: a tap on Alt is enough. Gives the title of the window in front.
export const front = (program, title) => shell(`Add-Type -Name W -Namespace U -MemberDefinition '
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);'
  Get-Process | Where-Object { $_.MainWindowTitle } | ForEach-Object { 'window: ' + $_.ProcessName + ', ' + $_.MainWindowTitle }
  Get-Process ShellExperienceHost -ErrorAction SilentlyContinue | Stop-Process -Force   # its messages lie over every window
  $w = Get-Process $env:PROGRAM | Where-Object { $_.MainWindowTitle.StartsWith($env:TITLE) } | Select-Object -First 1
  [U.W]::keybd_event(18, 0, 0, [UIntPtr]::Zero); [U.W]::keybd_event(18, 0, 2, [UIntPtr]::Zero)
  [void][U.W]::ShowWindow($w.MainWindowHandle, 3); [void][U.W]::SetForegroundWindow($w.MainWindowHandle); Start-Sleep -Milliseconds 500
  $s = New-Object System.Text.StringBuilder 300; [void][U.W]::GetWindowText([U.W]::GetForegroundWindow(), $s, 300); 'front: ' + $s`, { PROGRAM: program, TITLE: title });
