# Presses, types, and clicks at the probe window on a real Windows desktop,
# and checks what the probe says it heard. Pictures and output go to a folder.
#
#     drive_windows.ps1 PROBE FOLDER

param([string]$ProbePath, [string]$Folder)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;

public static class Desk {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Pt { public int X, Y; }
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Pt at);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr window, uint which);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr GetWindowLongPtrW(IntPtr window, int which);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, int x, int y, int data, UIntPtr extra);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte place, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint key, uint kind);
    [DllImport("user32.dll")] static extern short VkKeyScan(char c);

    public static IntPtr[] Windows(uint pid) {
        var found = new List<IntPtr>();
        EnumWindows((window, _) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            Rect rect;
            GetWindowRect(window, out rect);
            if (owner == pid && IsWindowVisible(window) && rect.Right > rect.Left) found.Add(window);
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }

    // Whether the window's style, or its extended one, has the bit.
    public static bool HasStyle(IntPtr window, bool extended, long bit) {
        return (GetWindowLongPtrW(window, extended ? -20 : -16).ToInt64() & bit) != 0;
    }

    public static void Move(int x, int y) { SetCursorPos(x, y); mouse_event(1, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(60); }
    public static void Button(uint flags) { mouse_event(flags, 0, 0, 0, UIntPtr.Zero); Thread.Sleep(80); }
    public static void Wheel(int by) { mouse_event(0x800, 0, 0, by, UIntPtr.Zero); Thread.Sleep(80); }

    static void Key(byte key, bool down) {
        // The keys beside the number pad say so, or they are the pad's.
        uint extended = (key >= 0x21 && key <= 0x2e) ? 1u : 0u;
        keybd_event(key, (byte)MapVirtualKey(key, 0), extended | (down ? 0u : 2u), UIntPtr.Zero);
        Thread.Sleep(30);
    }

    public static void Press(byte key, params byte[] held) {
        foreach (var other in held) Key(other, true);
        Key(key, true);
        Key(key, false);
        foreach (var other in held) Key(other, false);
    }

    public static void Type(string text) {
        foreach (var c in text) {
            var scan = VkKeyScan(c);
            if ((scan & 0x100) != 0) Press((byte)scan, 0x10); else Press((byte)scan);
        }
    }
}
"@
[Desk]::SetProcessDPIAware() | Out-Null

$Shift, $Ctrl, $Alt = 0x10, 0x11, 0x12
$PageUp, $PageDown, $End = 0x21, 0x22, 0x23
$F1, $F2, $F3, $F4, $F5, $F6 = 0x70, 0x71, 0x72, 0x73, 0x74, 0x75
$F7, $F8, $F9, $F10, $F11, $F12 = 0x76, 0x77, 0x78, 0x79, 0x7a, 0x7b
# The frame a window is sized by, and that it stays above others.
$SizingFrame, $OnTop = 0x40000, 0x8
# Asks for the window another belongs to.
$Owner = 4
$script:Failures = 0

function Start-Probe([string]$Name, [string[]]$Arguments) {
    $script:Name = $Name
    $script:Log = Join-Path $Folder "$Name.log"
    $options = @{
        FilePath = $ProbePath; PassThru = $true
        RedirectStandardOutput = $script:Log
        RedirectStandardError = (Join-Path $Folder "$Name.errors.log")
    }
    if ($Arguments) { $options.ArgumentList = $Arguments }
    $script:Probe = Start-Process @options
    # Without this its exit code is not kept.
    $null = $script:Probe.Handle
}

function Read-Output {
    $stream = [IO.File]::Open($script:Log, "Open", "Read", "ReadWrite")
    try { return ([IO.StreamReader]::new($stream)).ReadToEnd() } finally { $stream.Dispose() }
}

function Test-That([string]$What, [bool]$Holds) {
    if ($Holds) { Write-Host "ok   $($script:Name): $What"; return }
    Write-Host "FAIL $($script:Name): $What"
    $script:Failures += 1
}

# Waits for the probe to say a line, after what it had said when it was that
# long.
function Wait-Line([string]$Line, [double]$Within = 5, [int]$Since = 0) {
    $end = (Get-Date).AddSeconds($Within)
    while ((Get-Date) -lt $end) {
        if ((Read-Output).Substring($Since).Contains($Line)) { Test-That $Line $true; return }
        Start-Sleep -Milliseconds 100
    }
    Test-That "said `"$Line`"" $false
}

function Save-Picture([string]$Of) {
    $area = [Windows.Forms.SystemInformation]::VirtualScreen
    $picture = [Drawing.Bitmap]::new($area.Width, $area.Height)
    $graphics = [Drawing.Graphics]::FromImage($picture)
    $graphics.CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $picture.Save((Join-Path $Folder "$($script:Name)-$Of.png"))
    $graphics.Dispose()
    $picture.Dispose()
}

function Get-Windows { , [Desk]::Windows($script:Probe.Id) }

function Get-Frame {
    $rect = [Desk+Rect]::new()
    [Desk]::GetWindowRect($script:Window, [ref]$rect) | Out-Null
    [pscustomobject]@{
        X = $rect.Left; Y = $rect.Top; Right = $rect.Right; Bottom = $rect.Bottom
        Width = $rect.Right - $rect.Left; Height = $rect.Bottom - $rect.Top
    }
}

function Get-ClientSize {
    $rect = [Desk+Rect]::new()
    [Desk]::GetClientRect($script:Window, [ref]$rect) | Out-Null
    "$($rect.Right)x$($rect.Bottom)"
}

function Move-To([int]$X, [int]$Y) {
    $at = [Desk+Pt]::new()
    $at.X = $X; $at.Y = $Y
    [Desk]::ClientToScreen($script:Window, [ref]$at) | Out-Null
    [Desk]::Move($at.X, $at.Y)
}

function Invoke-Click([switch]$Right) {
    if ($Right) { [Desk]::Button(8); [Desk]::Button(16) } else { [Desk]::Button(2); [Desk]::Button(4) }
    Start-Sleep -Milliseconds 500
}

function Invoke-Drag([int]$X, [int]$Y) {
    $from = [Windows.Forms.Cursor]::Position
    [Desk]::Button(2)
    foreach ($step in 1..10) { [Desk]::Move($from.X + $X * $step / 10, $from.Y + $Y * $step / 10) }
    [Desk]::Button(4)
    Start-Sleep 1
}

function Stop-Probe {
    [Desk]::Press($F4, @($Alt))
    Wait-Line "asked to close"
    Wait-Line "ended"
    if (-not $script:Probe.WaitForExit(3000)) {
        Test-That "ended" $false
        $script:Probe.Kill()
        return
    }
    Test-That "ended well ($($script:Probe.ExitCode))" ($script:Probe.ExitCode -eq 0)
}

# Waits for something to come to hold.
function Wait-That([string]$What, [scriptblock]$Holds) {
    $end = (Get-Date).AddSeconds(5)
    while (-not (& $Holds) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 100 }
    Test-That $What ([bool](& $Holds))
}

# Windows that belong to one, sizes, and what is asked of the desktop.
function Test-Family {
    [Desk]::Press($F10)
    Wait-Line "display $($screen.Bounds.Width)x$($screen.Bounds.Height) at 0,0"
    [Desk]::Press($F5)
    Wait-That "sized by the app" { (Get-ClientSize) -eq "420x260" }
    [Desk]::Press($F6)
    Wait-That "not sized by the user" { -not [Desk]::HasStyle($script:Window, $false, $SizingFrame) }
    Test-That "keeps its size $(Get-ClientSize)" ((Get-ClientSize) -eq "420x260")
    [Desk]::Press($F6)
    Wait-That "sized by the user again" { [Desk]::HasStyle($script:Window, $false, $SizingFrame) }
    [Desk]::Press($F9)
    Wait-That "above others" { [Desk]::HasStyle($script:Window, $true, $OnTop) }
    [Desk]::Press($F9)
    Wait-That "no longer above" { -not [Desk]::HasStyle($script:Window, $true, $OnTop) }

    [Desk]::Press($F8)
    Wait-That "keeps the screen awake" { (powercfg /requests | Out-String) -match "window_probe" }
    [Desk]::Press($F8)
    Wait-That "lets it sleep" { (powercfg /requests | Out-String) -notmatch "window_probe" }

    [Desk]::Press($F4)
    Wait-That "opens a modal window" { (Get-Windows).Count -eq 2 }
    Start-Sleep 1
    Save-Picture "1-modal"
    $modal = (Get-Windows) | Where-Object { $_ -ne $script:Window } | Select-Object -First 1
    Test-That "belongs to the probe" ([Desk]::GetWindow($modal, $Owner) -eq $script:Window)
    $told = (Read-Output).Length
    Move-To 20 80
    Invoke-Click
    Test-That "a modal window holds back a press" `
        (-not (Read-Output).Substring($told).Contains("pressed: true"))
    [Desk]::SetForegroundWindow($modal) | Out-Null
    Start-Sleep -Milliseconds 300
    [Desk]::Press($F4, @($Alt))
    Wait-Line "closed another"
    Wait-That "the modal window is gone" { (Get-Windows).Count -eq 1 }
    $told = (Read-Output).Length
    Move-To 20 80
    Invoke-Click
    Wait-Line "pressed: true" -Since $told

    # What flashes cannot be asked, but asking for it must do no harm.
    [Desk]::Press($F7)
    [Desk]::Press($F3)
    Wait-That "opens a second window" { (Get-Windows).Count -eq 2 }
    $told = (Read-Output).Length
    Move-To 20 80
    Invoke-Click
    Wait-Line "pressed: true" -Since $told
}

# Images and cut files, to other apps and from them.
function Test-Exchange {
    $clipboard = [Windows.Forms.Clipboard]
    [Desk]::Press($F11)
    Wait-Line "copied an image: Ok"
    $image = $clipboard::GetImage()
    Test-That "another app pastes the image" ($image -and $image.Width -eq 300)
    [Desk]::Press($F12)
    Wait-Line "cut a file: Ok"
    $effect = $clipboard::GetData("Preferred DropEffect")
    Test-That "another app is told of the cut" ($effect -and $effect.ReadByte() -eq 2)
    $files = $clipboard::GetFileDropList()
    Test-That "with the file $files" ($files.Count -eq 1 -and $files[0].EndsWith("cut me"))
    $told = (Read-Output).Length
    [Desk]::Press($PageDown)
    Wait-Line "cut me`"] Cut" -Since $told
    $clipboard::SetFileDropList($files)
    $told = (Read-Output).Length
    [Desk]::Press($PageDown)
    Wait-Line "cut me`"] Copy" -Since $told
    $clipboard::SetImage([Drawing.Bitmap]::new(5, 4))
    [Desk]::Press($PageDown)
    Wait-Line "clipboard image 5x4"

    $told = (Read-Output).Length
    [Desk]::Press($PageUp)
    Move-To 100 150
    Invoke-Drag 60 20
    Wait-Line "drags an image: true" -Since $told
    Wait-Line "input ImageDropped(ImageInput { image: Image { height: 300" -Since $told
}

New-Item -ItemType Directory -Force $Folder | Out-Null
$screen = [Windows.Forms.Screen]::PrimaryScreen

Start-Probe "framed"
Wait-Line "drawn 360x200" 30
Start-Sleep 2
$script:Window = (Get-Windows)[0]
Save-Picture "1-open"
Write-Host "at $(Get-Frame) on $($screen.Bounds)"
Test-That "is in front" ([Desk]::GetForegroundWindow() -eq $script:Window)
Wait-Line "input FocusGained"
Move-To 100 34
Invoke-Click
[Desk]::Type("Hello 1")
Wait-Line "text Hello 1"
[Desk]::Press(0x41, @($Ctrl))
[Desk]::Press(0x43, @($Ctrl))
[Desk]::Press($End)
[Desk]::Press(0x56, @($Ctrl))
Wait-Line "text Hello 1Hello 1"
Save-Picture "2-typed"
[Desk]::Wheel(-120)
Wait-Line "input Wheel"

Move-To 200 60
Invoke-Click -Right
Save-Picture "3-menu"
Test-That "the menu has a window" ((Get-Windows).Count -eq 2)
Move-To 220 260
Start-Sleep -Milliseconds 300
Save-Picture "4-menu-below"
Invoke-Click
Wait-Line "chose "
Move-To 200 60
Invoke-Click -Right
Move-To 180 -15
Invoke-Click
Wait-Line "menu closed"

$before = Get-Frame
Move-To 100 150
Invoke-Drag 80 50
$after = Get-Frame
Test-That "moved from $($before.X),$($before.Y) to $($after.X),$($after.Y)" `
    ([Math]::Abs($after.X - $before.X - 80) -lt 12 -and [Math]::Abs($after.Y - $before.Y - 50) -lt 12)
$small = Get-Frame
# Its edges reach past what shows of it.
[Desk]::Move($small.Right - 4, $small.Bottom - 4)
Invoke-Drag 90 60
Save-Picture "5-resized"
$large = Get-Frame
Test-That "sized from $($small.Width)x$($small.Height) to $($large.Width)x$($large.Height)" `
    ($large.Width -gt $small.Width + 60 -and $large.Height -gt $small.Height + 30)
Wait-Line "drawn $(Get-ClientSize)"

[Desk]::Press($F1)
Start-Sleep 2
Save-Picture "6-maximized"
Test-That "fills the desktop $(Get-Frame)" ((Get-Frame).Width -ge $screen.WorkingArea.Width)
[Desk]::Press($F1)
Start-Sleep 2
Test-That "back from it $(Get-Frame)" ((Get-Frame).Width -eq $large.Width)
[Desk]::Press($F2)
Start-Sleep 2
Save-Picture "7-fullscreen"
Test-That "fills the screen $(Get-Frame)" ((Get-Frame).Height -eq $screen.Bounds.Height)
[Desk]::Press($F2)
Start-Sleep 2
Test-That "back from full screen $(Get-Frame)" ((Get-Frame).Width -eq $large.Width)
[Desk]::Press($F3)
Start-Sleep 2
Save-Picture "8-second"
Test-That "has two windows" ((Get-Windows).Count -eq 2)
# The keys that close a window go to the one in front.
Move-To 20 80
Invoke-Click
Stop-Probe

Start-Probe "frameless" @("frameless")
Wait-Line "drawn 360x200" 30
Start-Sleep 2
$script:Window = (Get-Windows)[0]
Save-Picture "1-open"
Test-That "has no frame $(Get-ClientSize)" ((Get-ClientSize) -eq "360x200")
[Desk]::Type("Hello")
Wait-Line "text Hello"
$before = Get-Frame
Move-To 100 150
Invoke-Drag 80 50
Test-That "moved by its content" ([Math]::Abs((Get-Frame).X - $before.X - 80) -lt 12)
Save-Picture "2-moved"
Stop-Probe

Start-Probe "family"
Wait-Line "drawn 360x200" 30
Start-Sleep 2
$script:Window = (Get-Windows)[0]
Test-Family
Test-Exchange
Save-Picture "2-end"
Stop-Probe

if ($script:Failures) { Write-Host "$($script:Failures) failed"; exit 1 }
Write-Host "all well"
