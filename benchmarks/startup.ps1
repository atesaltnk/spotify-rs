# Measures how long an app takes to open. Close the app first; the script starts and closes it itself.
#
#   .\startup.ps1 -Process Spotify    -Open "shell:AppsFolder\SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"
#   .\startup.ps1 -Process spotify-rs -Open "$env:LOCALAPPDATA\Programs\spotify-rs\spotify-rs.exe"
#
#   window  from the click to the first window on screen
#   page    until 95 % of the window looks the way it does at the end, and stays so
#   cpu     processor time used until the page is drawn
#   errors  error dialogs, and crashes and hangs written to the Windows event log
# The window is kept on top while it is measured. Every run starts with no process of the app left.
param(
    [Parameter(Mandatory)] [string] $Process,
    [Parameter(Mandatory)] [string] $Open,
    [int] $Runs = 3,
    [int] $Seconds = 15,
    [string] $Csv = ""
)
$ErrorActionPreference = "Stop"
[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture
Add-Type -Path "$PSScriptRoot\probe.cs"
if (Get-Process $Process -ErrorAction SilentlyContinue) { throw "Close $Process first" }

"{0}  |  start-up  |  {1} runs" -f $Process, $Runs
$rows = foreach ($n in 1..$Runs) {
    $from = Get-Date
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Process explorer.exe "`"$Open`""
    $r = [Probe]::Startup("$Process.exe", $clock, $Seconds)
    $log = @(Get-WinEvent -FilterHashtable @{ LogName = "Application"; Id = 1000, 1001, 1002; StartTime = $from } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match [regex]::Escape($Process) }).Count
    foreach ($text in [Probe]::DialogTexts) { Write-Host "          dialog: $text" }
    [Probe]::Close("$Process.exe")
    for ($i = 0; $i -lt 20 -and [Probe]::Tree("$Process.exe").Count; $i++) { Start-Sleep -Milliseconds 500 }
    # Only what is still there after ten seconds is stopped by force.
    foreach ($id in [Probe]::Tree("$Process.exe").Keys) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep 3
    if ([Probe]::Tree("$Process.exe").Count) { throw "$Process is still running" }
    $row = [pscustomobject]@{ run = $n; window_s = $r[0].ToString("F2"); page_s = $r[1].ToString("F2"); cpu_s = $r[2].ToString("F2"); errors = $r[3] + $log }
    Write-Host ("  run {0}   window {1,5} s   page {2,5} s   cpu {3,5} s   errors {4}" -f $n, $row.window_s, $row.page_s, $row.cpu_s, $row.errors)
    $row
}
if ($Csv) { $rows | ConvertTo-Csv -NoTypeInformation | Set-Content $Csv -Encoding ascii }
function Get-Median($name) { $v = @($rows | ForEach-Object { [double]$_.$name } | Sort-Object); $v[[math]::Floor($v.Count / 2)] }
"  median  window {0,5:N2} s   page {1,5:N2} s   cpu {2,5:N2} s" -f (Get-Median window_s), (Get-Median page_s), (Get-Median cpu_s)
""
