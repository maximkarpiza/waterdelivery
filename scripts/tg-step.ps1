param([string]$Step = "open", [string]$File = "")
Add-Type @'
using System; using System.Runtime.InteropServices;
public class Gui {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  public struct RECT { public int L, T, R, B; }
  public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(120); mouse_event(2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static void Key(byte vk) { keybd_event(vk, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(40); keybd_event(vk, 0, 2, UIntPtr.Zero); }
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
}
'@
[Gui]::SetProcessDPIAware() | Out-Null
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

function Get-TgWindow {
  $p = Get-Process -Name Telegram -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
  if (-not $p) { throw "Telegram window not found" }
  return $p
}
function Show-Top($h) {
  [Gui]::ShowWindow($h, 9) | Out-Null
  [Gui]::SetWindowPos($h, [IntPtr](-1), 0, 0, 0, 0, 0x43) | Out-Null
  [Gui]::SetForegroundWindow($h) | Out-Null
  Start-Sleep -Milliseconds 600
}
function Shot-Tg([string]$name, $h) {
  $r = New-Object Gui+RECT
  [Gui]::GetWindowRect($h, [ref]$r) | Out-Null
  $w = $r.R - $r.L; $hh = $r.B - $r.T
  $bmp = New-Object Drawing.Bitmap $w, $hh
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($r.L, $r.T, 0, 0, $bmp.Size)
  $path = Join-Path (Split-Path $PSScriptRoot -Parent) "docs\screenshots\$name.png"
  $bmp.Save($path, [Drawing.Imaging.ImageFormat]::Png)
  $g.Dispose(); $bmp.Dispose()
  Write-Output "shot $name ($($r.L),$($r.T) ${w}x${hh})"
}

$p = Get-TgWindow
$h = $p.MainWindowHandle
Show-Top $h
$r = New-Object Gui+RECT
[Gui]::GetWindowRect($h, [ref]$r) | Out-Null
Write-Output "window at $($r.L),$($r.T) - $($r.R),$($r.B)"

switch ($Step) {
  "open" {
    # «Избранное» — третий чат в списке (см. docs/screenshots/telegram.png): относительные (168, 236)
    [Gui]::Click($r.L + 168, $r.T + 236)
    Start-Sleep -Milliseconds 1200
    Shot-Tg "tg-1-saved" $h
  }
  "paste" {
    if (-not $File) { throw "File required" }
    $files = New-Object System.Collections.Specialized.StringCollection
    [void]$files.Add($File)
    [System.Windows.Forms.Clipboard]::SetFileDropList($files)
    # поле ввода сообщения внизу справа
    [Gui]::Click($r.L + [int](($r.R - $r.L) * 0.55), $r.B - 42)
    Start-Sleep -Milliseconds 400
    [System.Windows.Forms.SendKeys]::SendWait("^v")
    Start-Sleep -Milliseconds 2500
    Shot-Tg "tg-2-pasted" $h
  }
  "enter" {
    Show-Top $h
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
    Start-Sleep -Milliseconds 3000
    Shot-Tg "tg-3-sent" $h
  }
  "send-dialog" {
    # диалог «Отправить как файл»: очистить подпись и нажать «Отправить»
    Show-Top $h
    [System.Windows.Forms.SendKeys]::SendWait("^a")
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait("{BACKSPACE}")
    Start-Sleep -Milliseconds 300
    [Gui]::Click($r.L + 1034, $r.T + 605)
    Start-Sleep -Milliseconds 8000
    Shot-Tg "tg-3-sent" $h
  }
  "shot" {
    Shot-Tg "tg-now" $h
  }
}
