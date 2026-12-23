# Runs the recording helper on a real Windows machine: sends one game-style handshake and some
# unrelated traffic, then checks that only the handshake's connection was kept.
$ErrorActionPreference = 'Stop'
$raw = Join-Path $env:RUNNER_TEMP 'raw file.pcap'      # a space, on purpose
$signal = Join-Path $env:RUNNER_TEMP 'signal'
New-Item -ItemType File -Force $raw, $signal | Out-Null
$program = Resolve-Path 'target/release/dcuo-recorder.exe'
$helper = Start-Process $program -ArgumentList "--capture `"$raw`" `"$signal`"" -PassThru
Start-Sleep 8
$udp = [Net.Sockets.UdpClient]::new()
$hello = [byte[]](0,1, 0,0,0,3, 1,2,3,4, 0,0,2,0, 120,0)
$other = [Text.Encoding]::ASCII.GetBytes('an unrelated private packet')
foreach ($i in 1..20) {
    (Get-Item $signal).LastWriteTime = Get-Date
    [void]$udp.Send($hello, $hello.Length, '198.51.100.7', 9000)
    [void]$udp.Send($other, $other.Length, '198.51.100.8', 9001)
    Start-Sleep -Milliseconds 100
}
Start-Sleep 2
Remove-Item $signal
if (-not $helper.WaitForExit(60000)) { throw 'the helper did not stop' }
$bytes = [IO.File]::ReadAllBytes($raw)
$text = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
"raw file: $($bytes.Length) bytes, helper exit code $($helper.ExitCode)"
if (-not $text.Contains([Text.Encoding]::GetEncoding(28591).GetString($hello))) { throw 'the game handshake was not recorded' }
if ($text.Contains('unrelated private packet')) { throw 'unrelated traffic was kept' }
if (Get-ChildItem $env:RUNNER_TEMP -Include *.etl, *.all -Recurse) { throw 'temporary traces were left behind' }
'OK: only the game connection was kept'
