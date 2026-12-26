# Measures what a running app and all of its child processes use.
#
#   .\benchmark.ps1 -Process Spotify    -Label "idle"
#   .\benchmark.ps1 -Process spotify-rs -Label "playing"
#
# The hidden Edge processes that spotify-rs starts for audio are its children, so they are counted.
#   CPU     processor time / (elapsed time x logical processors), the scale Task Manager uses
#   Memory  private working set, the "Memory" column of Task Manager
#   GPU     busy time of the busiest engine type
#   I/O     bytes read and written through files and pipes (Windows does not count the two apart)
param(
    [Parameter(Mandatory)] [string] $Process,
    [string] $Label = "",
    [int] $Seconds = 60,
    [string] $Csv = ""
)
$ErrorActionPreference = "Stop"
[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture
Add-Type -Path "$PSScriptRoot\probe.cs"

$rows = [Probe]::Measure("$Process.exe", $Seconds)
$total = ($rows | Measure-Object Interval -Sum).Sum
function Get-Mean($name) { $sum = 0.0; foreach ($r in $rows) { $sum += $r.$name * $r.Interval }; $sum / $total }
if ($Csv) {
    $rows | ForEach-Object { [pscustomobject]@{
        seconds = $_.Seconds.ToString("F2"); cpu_percent = $_.Cpu.ToString("F3"); memory_mb = $_.MemoryMb.ToString("F1")
        gpu_percent = $_.Gpu.ToString("F3"); gpu_memory_mb = $_.GpuMemoryMb.ToString("F1"); io_kb_s = $_.IoKb.ToString("F1")
        processes = $_.Processes; threads = $_.Threads
    } } | ConvertTo-Csv -NoTypeInformation | Set-Content $Csv -Encoding ascii
}
"{0}  |  {1}  |  {2:N0} s, {3} samples" -f $Process, $Label, $total, $rows.Count
"  CPU         {0,8:N2} %"    -f (Get-Mean Cpu)
"  Memory      {0,8:N0} MB"   -f (Get-Mean MemoryMb)
"  GPU         {0,8:N2} %"    -f (Get-Mean Gpu)
"  GPU memory  {0,8:N0} MB"   -f (Get-Mean GpuMemoryMb)
"  I/O         {0,8:N0} KB/s" -f (Get-Mean IoKb)
"  Processes   {0,8:N0}   threads {1:N0}" -f (Get-Mean Processes), (Get-Mean Threads)
""
